//! A plan-mode text turn through the locally installed AGY CLI.
use crate::messages::Turn;
use crate::{Event, Result, Update, check_cancel};
use serde_json::{Value, json};
use std::{
    env,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::{atomic::AtomicBool, mpsc},
    thread,
    time::Duration,
};

pub(crate) const DEFAULT_MODEL: &str = "gemini-4-neon";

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
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(model) = model {
        command.args(["--model", model]);
    }
    let mut child = command
        .args(["--", prompt])
        .spawn()
        .map_err(|error| format!("Could not start AGY CLI: {error}"))?;

    // Drain both streams concurrently so AGY can write a long answer or error
    // while the caller polls cancellation and retains ownership of the child.
    let stdout = read_pipe(child.stdout.take().expect("piped stdout"));
    let stderr = read_pipe(child.stderr.take().expect("piped stderr"));
    let result = (|| {
        let mut status = None;
        let mut output = None;
        let mut errors = None;
        loop {
            check_cancel(cancel)?;
            if status.is_none() {
                status = child.try_wait().map_err(|error| error.to_string())?;
            }
            collect(&stdout, &mut output)?;
            collect(&stderr, &mut errors)?;
            if let (Some(status), Some(stdout), Some(stderr)) = (status, &mut output, &mut errors) {
                return Ok(Output {
                    status,
                    stdout: std::mem::take(stdout),
                    stderr: std::mem::take(stderr),
                });
            }
            thread::sleep(Duration::from_millis(15));
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn read_pipe(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<std::io::Result<String>> {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let output = pipe
            .read_to_end(&mut bytes)
            .map(|_| String::from_utf8_lossy(&bytes).into_owned());
        let _ = send.send(output);
    });
    receive
}

fn collect(
    pipe: &mpsc::Receiver<std::io::Result<String>>,
    output: &mut Option<String>,
) -> Result<()> {
    if output.is_none() {
        match pipe.try_recv() {
            Ok(result) => *output = Some(result.map_err(|error| error.to_string())?),
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                return Err("AGY output pipe closed unexpectedly.".into());
            }
        }
    }
    Ok(())
}
