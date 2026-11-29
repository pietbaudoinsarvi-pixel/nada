//! A plan-mode text turn through the locally installed AGY CLI.
use crate::messages::Turn;
use crate::{Event, Result, Update, check_cancel};
use serde_json::{Value, json};
use std::{
    env,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

pub(crate) const DEFAULT_MODEL: &str = "gemini-4-neon";
const POLL_INTERVAL: Duration = Duration::from_millis(15);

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

pub(crate) fn turn(
    binary: &Path,
    model: &str,
    system: &Value,
    messages: &[Value],
    emit: &mut impl FnMut(Update),
    cancel: Option<&AtomicBool>,
) -> Result<Turn> {
    use std::fmt::Write as _;
    let mut prompt = crate::providers::system_text(system);
    prompt.push_str(
        "\n\nThis is a text-only turn in Nada. Use the project and conversation supplied here. \
         Answer as Agent Nada. For requested changes, describe an exact project proposal \
         in the reply. Leave the actual project and interface alone.\n",
    );
    for message in messages {
        let role = message["role"].as_str().unwrap_or("user");
        for block in message["content"].as_array().into_iter().flatten() {
            if block["type"] == "text"
                && let Some(text) = block["text"].as_str()
            {
                let _ = write!(prompt, "\n[{role}]\n{text}\n");
            }
        }
    }
    let model = model.trim();
    let model = (!model.is_empty()
        && !model.eq_ignore_ascii_case("default")
        && !model.eq_ignore_ascii_case("auto"))
    .then_some(model);
    let mut output = run(binary, model, &prompt, cancel)?;
    if model.is_some() && !output.status.success() && output.rejected_model() {
        output = run(binary, None, &prompt, cancel)?;
    }
    check_cancel(cancel)?;
    let answer = output.stdout.trim();
    if !output.status.success() {
        let problem = output.stderr.trim();
        let problem = if problem.is_empty() { answer } else { problem };
        return Err(format!(
            "AGY CLI exited with {}. {}",
            output.status, problem
        ));
    }
    if answer.is_empty() {
        return Err("AGY CLI returned an empty response.".into());
    }
    emit(Event::Text(answer.to_owned()).into());
    Ok(Turn {
        content: vec![json!({"type": "text", "text": answer})],
        input_errors: vec![None],
        reason: "end_turn".into(),
    })
}

struct Output {
    status: ExitStatus,
    stdout: String,
    stderr: String,
}

impl Output {
    fn rejected_model(&self) -> bool {
        let diagnostic = format!("{}\n{}", self.stderr, self.stdout).to_ascii_lowercase();
        diagnostic.lines().any(|line| {
            line.contains("model")
                && [
                    "unknown",
                    "not found",
                    "not defined",
                    "invalid",
                    "unsupported",
                    "not supported",
                    "unrecognized",
                    "not available",
                    "no matching",
                    "failed to resolve",
                ]
                .iter()
                .any(|reason| line.contains(reason))
        })
    }
}

fn run(
    binary: &Path,
    model: Option<&str>,
    prompt: &str,
    cancel: Option<&AtomicBool>,
) -> Result<Output> {
    check_cancel(cancel)?;
    let mut command = Command::new(binary);
    command
        .args([
            "--print",
            "--output-format",
            "text",
            "--mode",
            "plan",
            "--disable-slash-commands",
        ])
        .current_dir(env::temp_dir())
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(model) = model {
        command.args(["--model", model]);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start AGY CLI: {error}"))?;

    let stopped = Arc::new(AtomicBool::new(false));
    let result: Result<_> = (|| {
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        #[cfg(unix)]
        {
            nonblocking(&stdin)?;
            nonblocking(&stdout)?;
            nonblocking(&stderr)?;
        }
        // Drive all three pipes concurrently. Unix workers can close their end
        // promptly even if a descendant outside the process group holds the other end.
        let mut stdin = PipeWorker::new(stdin, &stopped);
        let prompt = prompt.as_bytes().to_owned();
        let stdin = thread::spawn(move || stdin.write_all(&prompt));
        let stdout = read_pipe(PipeWorker::new(stdout, &stopped));
        let stderr = read_pipe(PipeWorker::new(stderr, &stopped));
        let mut status = None;
        let status = loop {
            check_cancel(cancel)?;
            if status.is_none() {
                status = child.try_wait().map_err(|error| error.to_string())?;
            }
            if let Some(status) = status
                && stdin.is_finished()
                && stdout.is_finished()
                && stderr.is_finished()
            {
                break status;
            }
            thread::sleep(POLL_INTERVAL);
        };
        Ok((status, stdin, stdout, stderr))
    })();
    let (status, stdin, stdout, stderr) = result.inspect_err(|_| {
        stopped.store(true, Relaxed);
        #[cfg(unix)]
        {
            // SAFETY: process_group(0) made the child's PID its process group.
            // The group can still hold the pipes after its leader has exited.
            unsafe { libc::killpg(child.id() as libc::pid_t, libc::SIGKILL) };
        }
        let _ = child.kill();
        let _ = child.wait();
    })?;
    let written = join_pipe(stdin);
    let stdout = join_pipe(stdout)?;
    let stderr = join_pipe(stderr)?;
    // An early failure (such as an unknown model) may close stdin before the
    // write completes. Preserve its CLI diagnostic for the model retry.
    if status.success() {
        written?;
    }
    Ok(Output {
        status,
        stdout,
        stderr,
    })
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

fn read_pipe(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<io::Result<String>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    })
}

fn join_pipe<T>(pipe: thread::JoinHandle<io::Result<T>>) -> Result<T> {
    pipe.join()
        .map_err(|_| "AGY pipe worker stopped unexpectedly.".to_owned())?
        .map_err(|error| format!("AGY pipe I/O failed: {error}"))
}
