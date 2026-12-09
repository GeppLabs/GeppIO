//! The system's own tools a timed run reads facts with: the system's PowerShell and `git`,
//! each run with no input, its output read, and a time limit. A failure has a fixed reason,
//! which a result may keep, and the tool's own words, which only the console shows.
use std::{
    ffi::OsString,
    io::Read,
    path::PathBuf,
    process::{Command, ExitStatus, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

/// How long a tool may take; past it, it is ended and the run goes on without its answer.
const TOOL_LIMIT: Duration = Duration::from_secs(30);
/// How long its output is still read after it ended (a tool's own children may outlive it
/// and keep its output open; the run never waits for them).
const DRAIN_LIMIT: Duration = Duration::from_secs(2);
/// How often a running tool is asked whether it ended.
const POLL: Duration = Duration::from_millis(50);

/// What a tool answered.
pub struct Answer {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

/// Why a tool gave no answer: `reason`, fixed words a result may keep; `detail`, the tool's
/// own words (which may name places of the machine), for the console only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolError {
    pub reason: String,
    pub detail: String,
}

impl ToolError {
    fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            detail: String::new(),
        }
    }
}

/// Reads a pipe to its end on a thread of its own; the bytes come through the receiver.
fn reader<R: Read + Send + 'static>(pipe: Option<R>) -> Option<Receiver<Vec<u8>>> {
    pipe.map(|mut pipe| {
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            let _ = sender.send(bytes);
        });
        receiver
    })
}

/// What a reader read by `deadline`; whatever it has not finished is left behind.
fn drained(read: Option<Receiver<Vec<u8>>>, deadline: Instant) -> String {
    read.and_then(|read| {
        read.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()
    })
    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    .unwrap_or_default()
}

/// The first line of `text` that says something, at most 200 characters.
fn clipped(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
        .chars()
        .take(200)
        .collect()
}

/// Runs `command` (`what` names it): no input, its output read, ended when it takes longer
/// than [`TOOL_LIMIT`] or cannot be waited for.
pub fn run(mut command: Command, what: &str) -> Result<Answer, ToolError> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            ToolError::new(match e.raw_os_error() {
                Some(code) => format!("{what} did not start (system error {code})"),
                None => format!("{what} did not start"),
            })
        })?;
    let (stdout, stderr) = (reader(child.stdout.take()), reader(child.stderr.take()));
    let deadline = Instant::now() + TOOL_LIMIT;
    let status = loop {
        let ended = child.try_wait();
        match ended {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(POLL),
            Ok(None) | Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ToolError::new(if ended.is_err() {
                    format!("{what} could not be waited for")
                } else {
                    format!("{what} did not end within {} s", TOOL_LIMIT.as_secs())
                }));
            }
        }
    };
    let drain = Instant::now() + DRAIN_LIMIT;
    Ok(Answer {
        status,
        stdout: drained(stdout, drain),
        stderr: drained(stderr, drain),
    })
}

/// The system's own PowerShell and its module folder, by their full paths under the
/// system's folder (`SystemRoot`): a program of the same name elsewhere is never taken for
/// it. `None` without `SystemRoot`.
fn powershell_program() -> Option<(PathBuf, OsString)> {
    let root = PathBuf::from(std::env::var_os("SystemRoot")?);
    let home = root.join("System32").join("WindowsPowerShell").join("v1.0");
    Some((
        home.join("powershell.exe"),
        home.join("Modules").into_os_string(),
    ))
}

/// Runs one PowerShell command line with only the system's modules, and reads its JSON
/// object.
pub fn powershell(script: &str) -> Result<Value, ToolError> {
    if !cfg!(windows) {
        return Err(ToolError::new("read only on Windows"));
    }
    let (program, modules) = powershell_program().ok_or_else(|| {
        ToolError::new("`SystemRoot` is not set, so the system's PowerShell was not looked for")
    })?;
    let mut command = Command::new(program);
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("PSModulePath", modules);
    let answer = run(command, "PowerShell")?;
    if !answer.status.success() {
        return Err(ToolError {
            reason: format!("PowerShell exited with {}", answer.status),
            detail: clipped(&answer.stderr),
        });
    }
    serde_json::from_str::<Value>(answer.stdout.trim()).map_err(|_| ToolError {
        reason: "PowerShell answered no JSON object".to_owned(),
        detail: clipped(&answer.stderr),
    })
}

/// Runs a reading Git command in `root` with none of the `GIT_*` variables the runner was
/// started with (they could point it at another repository, index or configuration): it
/// takes no lock, so it never writes the index, and runs no file-system monitor. `git` is
/// found by name, as the standard library looks for a program: the runner's own folder,
/// then the system's folders, then `PATH`.
pub fn git(root: &std::path::Path, args: &[&str]) -> Result<String, ToolError> {
    let mut command = Command::new("git");
    command
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false"])
        .args(args)
        .current_dir(root);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    let answer = run(command, "git")?;
    if answer.status.success() {
        Ok(answer.stdout)
    } else {
        Err(ToolError {
            reason: format!("git exited with {}", answer.status),
            detail: clipped(&answer.stderr),
        })
    }
}
