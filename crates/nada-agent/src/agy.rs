//! Persistent stream-json connection to the locally installed AGY CLI.
use crate::masters::{NO_MASTERS_PROMPT, PROMPT_HEADING};
use crate::messages::Turn;
use crate::{Event, Result, Update, Usage, check_cancel};
use serde_json::{Value, json};
use std::{
    env,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, TryLockError,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

pub(crate) const DEFAULT_MODEL: &str = "gemini-4-neon";
const POLL_INTERVAL: Duration = Duration::from_millis(15);
const TOOL_START: &str = "<nada-tool>";
const TOOL_END: &str = "</nada-tool>";
static WARM: Mutex<Option<WarmAgy>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);
static WARMING: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicBool = AtomicBool::new(false);

pub(crate) fn find() -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let name = if cfg!(windows) { "agy.exe" } else { "agy" };
    find_in(
        env::split_paths(&path)
            .map(|dir| dir.join(name))
            .chain([PathBuf::from("/home/piet/.local/bin/agy")]),
    )
}

fn find_in(paths: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    paths.into_iter().find_map(|path| {
        let info = path.metadata().ok()?;
        if !info.is_file() {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if info.permissions().mode() & 0o111 == 0 {
                return None;
            }
        }
        std::path::absolute(path).ok()
    })
}

#[derive(Clone, PartialEq, Eq)]
struct Launch {
    binary: PathBuf,
    model: Option<String>,
    effort: Option<String>,
}

impl Launch {
    fn new(binary: &Path, model: &str, effort: &str) -> Self {
        Self {
            binary: binary.to_owned(),
            model: explicit(model).map(str::to_owned),
            effort: explicit(effort).map(str::to_owned),
        }
    }
}

fn explicit(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()
        && !value.eq_ignore_ascii_case("auto")
        && !value.eq_ignore_ascii_case("default"))
    .then_some(value)
}

/// Start the local assistant in the background and wait for its init event.
pub fn warm_agy(model: Option<&str>, effort: Option<&str>) {
    if let Some(binary) = find() {
        prewarm(Launch::new(
            &binary,
            model.unwrap_or(""),
            effort.unwrap_or(""),
        ));
    }
}

#[cfg(all(test, unix))]
pub(crate) fn warm_binary(binary: &Path) {
    prewarm(Launch::new(binary, "", "")).join().unwrap();
}

/// Whether the background launch is still waiting for AGY's init event.
pub fn agy_is_warming() -> bool {
    WARMING.load(Relaxed) != 0
}

pub fn agy_is_warm() -> bool {
    if !READY.load(Relaxed) {
        return false;
    }
    if let Ok(mut warm) = WARM.try_lock()
        && warm
            .as_mut()
            .is_some_and(|agy| agy.child.try_wait().is_ok_and(|status| status.is_some()))
    {
        *warm = None;
    }
    READY.load(Relaxed)
}

/// Invalidate both idle processes and any exchange currently holding the lock.
pub fn reset_agy() {
    GENERATION.fetch_add(1, Relaxed);
    READY.store(false, Relaxed);
    let clear = |mut warm: MutexGuard<'_, Option<WarmAgy>>| {
        if warm
            .as_ref()
            .is_some_and(|agy| agy.generation != GENERATION.load(Relaxed))
        {
            *warm = None;
        }
    };
    match WARM.try_lock() {
        Ok(warm) => clear(warm),
        Err(TryLockError::Poisoned(error)) => clear(error.into_inner()),
        Err(TryLockError::WouldBlock) => {
            thread::spawn(move || clear(WARM.lock().unwrap_or_else(|error| error.into_inner())));
        }
    }
}

fn prewarm(launch: Launch) -> thread::JoinHandle<()> {
    let generation = GENERATION.load(Relaxed);
    WARMING.fetch_add(1, Relaxed);
    thread::spawn(move || {
        if let Ok(mut warm) = lock(generation, None)
            && warm.is_none()
        {
            *warm = WarmAgy::start(launch, generation, None).ok();
        }
        WARMING.fetch_sub(1, Relaxed);
    })
}

fn lock(
    generation: u64,
    cancel: Option<&AtomicBool>,
) -> Result<MutexGuard<'static, Option<WarmAgy>>> {
    loop {
        check_live(generation, cancel)?;
        match WARM.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::Poisoned(error)) => return Ok(error.into_inner()),
            Err(TryLockError::WouldBlock) => thread::sleep(POLL_INTERVAL),
        }
    }
}

fn check_live(generation: u64, cancel: Option<&AtomicBool>) -> Result<()> {
    if generation != GENERATION.load(Relaxed) {
        return Err("Stopped assistant request.".into());
    }
    check_cancel(cancel)
}

pub(crate) fn turn(
    api: &crate::messages::Messages,
    session_id: u64,
    system: &Value,
    messages: &[Value],
    usage: &mut Usage,
    emit: &mut impl FnMut(Update),
    cancel: Option<&AtomicBool>,
) -> Result<Turn> {
    let binary = api.agy.as_deref().ok_or("AGY executable is unavailable.")?;
    let launch = Launch::new(binary, &api.model, &api.effort);
    let generation = GENERATION.load(Relaxed);
    let mut warm = lock(generation, cancel)?;
    if warm.as_mut().is_some_and(|agy| {
        agy.generation != generation
            || agy.launch != launch
            || agy.session.is_some_and(|(id, history_len)| {
                id != session_id || history_len + 1 != messages.len()
            })
            || agy.child.try_wait().is_ok_and(|status| status.is_some())
    }) {
        *warm = None;
    }
    let result = (|| {
        if warm.is_none() {
            *warm = Some(WarmAgy::start(launch, generation, cancel)?);
        }
        let agy = warm.as_mut().unwrap();
        let prompt = prompt(system, messages, agy.session.is_none());
        let answer = match agy.exchange(&prompt, usage, emit, cancel) {
            Err(error) if agy.explicit_model && rejected_model(&error) => {
                let launch = warm.take().unwrap().launch.clone();
                let mut agy = WarmAgy::spawn(launch, false, generation)?;
                agy.init(cancel)?;
                let answer =
                    agy.exchange(&self::prompt(system, messages, true), usage, emit, cancel)?;
                *warm = Some(agy);
                answer
            }
            result => result?,
        };
        check_live(generation, cancel)?;
        let tool = host_tool(&answer, messages)?;
        // The DAW may decline the turn after AGY finishes (for example on a
        // concurrent project edit). Reuse only when the host accepted the turn.
        warm.as_mut().unwrap().session = Some((session_id, messages.len() + 1));
        let (block, reason) = if let Some((name, input)) = tool {
            (
                json!({"type":"tool_use","id":format!("agy_{}", messages.len()),"name":name,"input":input}),
                "tool_use",
            )
        } else {
            (json!({"type":"text","text":answer}), "end_turn")
        };
        Ok(Turn {
            content: vec![block],
            input_errors: vec![None],
            reason: reason.into(),
        })
    })();
    if result.is_err() {
        *warm = None;
    }
    result
}

fn master_brief(messages: &[Value]) -> Option<&str> {
    messages.iter().rev().find_map(|message| {
        if message["role"] != "user" {
            return None;
        }
        let blocks = message["content"].as_array()?;
        if let Some((_, brief)) = blocks
            .iter()
            .rev()
            .find_map(crate::masters::tool_master_brief)
        {
            return Some(brief);
        }
        // The last text of the request is the musician's prompt.
        blocks.iter().rev().skip(1).find_map(|block| {
            let text = block["text"].as_str()?;
            text.starts_with(PROMPT_HEADING).then_some(text)
        })
    })
}

fn host_tool(answer: &str, messages: &[Value]) -> Result<Option<(String, Value)>> {
    let Some(body) = answer.strip_prefix(TOOL_START) else {
        return Ok(None);
    };
    let body = body
        .strip_suffix(TOOL_END)
        .ok_or("Onvolledige Nada-tool van AGY.")?;
    let call: Value = serde_json::from_str(body).map_err(|e| format!("Nada-tool van AGY: {e}"))?;
    let name = call["name"].as_str().unwrap_or_default();
    let input = &call["input"];
    let allowed = match name {
        "control_studio" => input
            .as_object()
            .is_some_and(|fields| fields.len() == 1 && fields.contains_key("masters")),
        "edit_project" | "write_project" => {
            master_brief(messages).is_some_and(|brief| brief != NO_MASTERS_PROMPT)
        }
        "read_project" | "drape_songkit" => true,
        _ => false,
    };
    if !allowed {
        return Err(format!("Nada-tool {name:?} is hier niet beschikbaar."));
    }
    Ok(Some((name.to_owned(), input.clone())))
}

fn prompt(system: &Value, messages: &[Value], full: bool) -> String {
    use std::fmt::Write as _;
    let mut prompt = if full {
        format!(
            "{}\n\nYou are Agent Nada inside the DAW. Use the supplied project and conversation. \
             Answer in text and offer live controls through nada-actie tags. Do not use CLI tools, \
             read files, run commands or make changes outside this conversation.\n\n\
             For an explicit Master Lens selection or a whole-piece drape, send exactly one host call \
             as the entire reply: <nada-tool>{{\"name\":\"control_studio\",\"input\":{{\"masters\":[\"js_bach\"]}}}}</nada-tool> \
             or <nada-tool>{{\"name\":\"drape_songkit\",\"input\":{{\"soul\":\"king_crimson_discipline\"}}}}</nada-tool>. \
             While a lens is active and the musician asks for edits, use the same host call with edit_project \
             and input.replacements (an array of {{\"old\":\"exact TOML\",\"new\":\"replacement TOML\"}} objects), \
             or write_project and input.text (complete project TOML). These tools validate a draft in Nada. \
             After a structural change, use read_project with input {{}} to work from the latest draft. \
             Wait for the host result before saying that anything changed. Use plain text when you are done.\n",
            crate::providers::system_text(system)
        )
    } else {
        String::new()
    };
    let start = if full {
        0
    } else {
        messages.len().saturating_sub(1)
    };
    for message in &messages[start..] {
        let role = message["role"].as_str().unwrap_or("user");
        for block in message["content"].as_array().into_iter().flatten() {
            if block["type"] == "text"
                && let Some(text) = block["text"].as_str()
                && text != crate::SNAPSHOT_OMITTED
            {
                let _ = write!(prompt, "\n[{role}]\n{text}\n");
            } else if matches!(block["type"].as_str(), Some("tool_use" | "tool_result")) {
                let _ = write!(prompt, "\n[{role}]\n{block}\n");
            }
        }
    }
    prompt
}

struct WarmAgy {
    launch: Launch,
    generation: u64,
    session: Option<(u64, usize)>,
    explicit_model: bool,
    child: Child,
    stdin: Option<PipeWorker<ChildStdin>>,
    stdout: Receiver<Vec<u8>>,
    stderr: Arc<Mutex<String>>,
    stopped: Arc<AtomicBool>,
}

impl WarmAgy {
    fn start(launch: Launch, generation: u64, cancel: Option<&AtomicBool>) -> Result<Self> {
        let mut agy = Self::spawn(launch, true, generation)?;
        if let Err(error) = agy.init(cancel) {
            if !agy.explicit_model || !rejected_model(&error) {
                return Err(error);
            }
            let launch = agy.launch.clone();
            drop(agy);
            agy = Self::spawn(launch, false, generation)?;
            agy.init(cancel)?;
        }
        Ok(agy)
    }

    fn spawn(launch: Launch, use_model: bool, generation: u64) -> Result<Self> {
        let mut command = Command::new(&launch.binary);
        command
            .args([
                "--print=",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--disable-slash-commands",
            ])
            .current_dir(env::temp_dir())
            .env("NO_COLOR", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let model = launch.model.as_deref().filter(|_| use_model);
        if let Some(model) = model {
            command.args(["--model", model]);
        }
        if let Some(effort) = &launch.effort {
            command.args(["--effort", effort]);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let child = command
            .spawn()
            .map_err(|error| format!("Could not start AGY CLI: {error}"))?;
        let (send, stdout) = mpsc::channel();
        let mut agy = Self {
            explicit_model: model.is_some(),
            launch,
            generation,
            session: None,
            child,
            stdin: None,
            stdout,
            stderr: Arc::new(Mutex::new(String::new())),
            stopped: Arc::new(AtomicBool::new(false)),
        };
        let stdin = agy.child.stdin.take().expect("piped stdin");
        let stdout = agy.child.stdout.take().expect("piped stdout");
        let stderr = agy.child.stderr.take().expect("piped stderr");
        #[cfg(unix)]
        {
            nonblocking(&stdin)?;
            nonblocking(&stdout)?;
            nonblocking(&stderr)?;
        }
        agy.stdin = Some(PipeWorker::new(stdin, &agy.stopped));
        let mut stdout = BufReader::new(PipeWorker::new(stdout, &agy.stopped));
        thread::spawn(move || {
            loop {
                let mut line = Vec::new();
                match stdout.read_until(b'\n', &mut line) {
                    Ok(n) if n != 0 => {
                        if send.send(line).is_err() {
                            break;
                        }
                    }
                    _ => break,
                }
            }
        });
        let mut stderr = PipeWorker::new(stderr, &agy.stopped);
        let diagnostic = agy.stderr.clone();
        thread::spawn(move || {
            let mut bytes = [0; 4096];
            while let Ok(n @ 1..) = stderr.read(&mut bytes) {
                push_diagnostic(
                    &mut diagnostic.lock().unwrap(),
                    &String::from_utf8_lossy(&bytes[..n]),
                );
            }
        });
        Ok(agy)
    }

    fn init(&mut self, cancel: Option<&AtomicBool>) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if Instant::now() >= deadline {
                return Err(self.failure("AGY CLI did not send an init event."));
            }
            if self
                .next(cancel)?
                .is_some_and(|event| event["event"] == "init")
            {
                check_live(self.generation, cancel)?;
                READY.store(true, Relaxed);
                return Ok(());
            }
        }
    }

    fn exchange(
        &mut self,
        prompt: &str,
        usage: &mut Usage,
        emit: &mut impl FnMut(Update),
        cancel: Option<&AtomicBool>,
    ) -> Result<String> {
        check_live(self.generation, cancel)?;
        let mut stdin = self.stdin.take().expect("ready stdin");
        let mut line = json!({"event":"user", "message":{"content":prompt}}).to_string();
        line.push('\n');
        let (sent, received) = mpsc::channel();
        thread::spawn(move || {
            let result = stdin
                .write_all(line.as_bytes())
                .and_then(|()| stdin.flush());
            let _ = sent.send((stdin, result));
        });
        let mut streamed = String::new();
        let mut sent_text = 0;
        let mut result = None;
        loop {
            if self.stdin.is_none()
                && let Ok((stdin, sent)) = received.try_recv()
            {
                sent.map_err(|error| self.failure(&format!("Could not send AGY turn: {error}")))?;
                self.stdin = Some(stdin);
            }
            if self.stdin.is_some()
                && let Some(result) = result.take()
            {
                return Ok(result);
            }
            if result.is_some() {
                check_live(self.generation, cancel)?;
                thread::sleep(POLL_INTERVAL);
                continue;
            }
            let Some(event) = self.next(cancel)? else {
                continue;
            };
            match event["event"].as_str() {
                Some("step_update") => {
                    let step = &event["step_update"];
                    if step["step_type"] == "agent_response" {
                        if let Some(thought) = step["thinking_delta"]
                            .as_str()
                            .filter(|delta| !delta.is_empty())
                            .or_else(|| step["thought_delta"].as_str())
                            .filter(|delta| !delta.is_empty())
                        {
                            emit(Update::Thinking(thought.to_owned()));
                        }
                        if let Some(text) =
                            step["text_delta"].as_str().filter(|text| !text.is_empty())
                        {
                            streamed.push_str(text);
                            let prefix = streamed.trim_start();
                            if !prefix.starts_with(TOOL_START) && !TOOL_START.starts_with(prefix) {
                                emit(Event::Text(streamed[sent_text..].to_owned()).into());
                                sent_text = streamed.len();
                            }
                        }
                    }
                }
                Some("result") => {
                    let payload = &event["result"];
                    if payload["status"] != "SUCCESS" {
                        let error = payload["error"]
                            .as_str()
                            .filter(|text| !text.is_empty())
                            .or_else(|| payload["response"].as_str())
                            .unwrap_or("unknown provider error");
                        return Err(self.failure(&format!("AGY CLI: {error}")));
                    }
                    read_usage(usage, &payload["usage"]);
                    let answer = payload["response"]
                        .as_str()
                        .filter(|text| !text.trim().is_empty())
                        .unwrap_or(&streamed)
                        .trim();
                    if answer.is_empty() {
                        return Err("AGY CLI returned an empty response.".into());
                    }
                    if sent_text == 0 && !answer.starts_with(TOOL_START) {
                        emit(Event::Text(answer.to_owned()).into());
                    }
                    result = Some(answer.to_owned());
                }
                _ => {}
            }
        }
    }

    fn next(&mut self, cancel: Option<&AtomicBool>) -> Result<Option<Value>> {
        check_live(self.generation, cancel)?;
        match self.stdout.recv_timeout(POLL_INTERVAL) {
            Ok(line) => match serde_json::from_slice(&line) {
                Ok(event) => Ok(Some(event)),
                Err(_) => {
                    push_diagnostic(
                        &mut self.stderr.lock().unwrap(),
                        &String::from_utf8_lossy(&line),
                    );
                    Ok(None)
                }
            },
            Err(error) => {
                let status = self
                    .child
                    .try_wait()
                    .map_err(|error| self.failure(&error.to_string()))?;
                if status.is_none() && error == RecvTimeoutError::Timeout {
                    return Ok(None);
                }
                // Give pipe readers one polling interval to publish any last output.
                if let Ok(line) = self.stdout.recv_timeout(POLL_INTERVAL) {
                    return Ok(serde_json::from_slice(&line).ok());
                }
                thread::sleep(POLL_INTERVAL);
                check_live(self.generation, cancel)?;
                Err(self.failure(&format!(
                    "AGY CLI stopped ({}).",
                    status.map_or_else(|| "closed stdout".into(), |status| status.to_string())
                )))
            }
        }
    }

    fn failure(&self, error: &str) -> String {
        let diagnostic = self.stderr.lock().unwrap();
        if diagnostic.trim().is_empty() {
            error.to_owned()
        } else {
            format!("{error} {}", diagnostic.trim())
        }
    }
}

impl Drop for WarmAgy {
    fn drop(&mut self) {
        READY.store(false, Relaxed);
        self.stopped.store(true, Relaxed);
        #[cfg(unix)]
        {
            // SAFETY: the child started as the leader of its own process group.
            unsafe { libc::killpg(self.child.id() as libc::pid_t, libc::SIGKILL) };
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn push_diagnostic(diagnostic: &mut String, text: &str) {
    diagnostic.push_str(text);
    if diagnostic.len() > 8192 {
        diagnostic.drain(..diagnostic.ceil_char_boundary(diagnostic.len() - 8192));
    }
}

fn rejected_model(diagnostic: &str) -> bool {
    diagnostic.to_ascii_lowercase().lines().any(|line| {
        line.contains("model")
            && [
                "unknown",
                "not found",
                "not defined",
                "invalid",
                "unsupported",
                "not supported",
                "not recognized",
                "unrecognized",
                "not available",
                "no matching",
                "failed to resolve",
            ]
            .iter()
            .any(|reason| line.contains(reason))
    })
}

fn read_usage(usage: &mut Usage, value: &Value) {
    let tokens = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| value[*name].as_u64())
            .unwrap_or(0)
    };
    usage.input_tokens += tokens(&[
        "input_tokens",
        "prompt_tokens",
        "inputTokens",
        "promptTokens",
    ]);
    usage.output_tokens += tokens(&[
        "output_tokens",
        "completion_tokens",
        "outputTokens",
        "completionTokens",
    ]);
    usage.cache_read_input_tokens += tokens(&[
        "cache_read_input_tokens",
        "cached_input_tokens",
        "cachedInputTokens",
    ]);
    usage.cache_creation_input_tokens +=
        tokens(&["cache_creation_input_tokens", "cacheCreationInputTokens"]);
    usage.cost_usd = None;
}

#[cfg(unix)]
fn nonblocking(pipe: &impl std::os::fd::AsFd) -> Result<()> {
    use std::os::fd::AsRawFd;
    let fd = pipe.as_fd().as_raw_fd();
    // SAFETY: the pipe owns the open descriptor for both calls.
    if unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        flags == -1 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) == -1
    } {
        return Err(format!(
            "Could not configure AGY pipe: {}",
            io::Error::last_os_error()
        ));
    }
    Ok(())
}

struct PipeWorker<T> {
    pipe: T,
    stopped: Arc<AtomicBool>,
}

impl<T> PipeWorker<T> {
    fn new(pipe: T, stopped: &Arc<AtomicBool>) -> Self {
        Self {
            pipe,
            stopped: stopped.clone(),
        }
    }

    fn io<U>(&mut self, mut operation: impl FnMut(&mut T) -> io::Result<U>) -> io::Result<U> {
        while !self.stopped.load(Relaxed) {
            match operation(&mut self.pipe) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(POLL_INTERVAL);
                }
                result => return result,
            }
        }
        Err(io::Error::other("AGY pipe stopped"))
    }
}

impl<T: Read> Read for PipeWorker<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.io(|pipe| pipe.read(buf))
    }
}

impl<T: Write> Write for PipeWorker<T> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.io(|pipe| pipe.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.io(Write::flush)
    }
}
