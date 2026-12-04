//! One running instance of the automation build, with a disposable profile, and the calls a
//! case makes. Every call addresses elements by automation id; waits follow the
//! application's frames and state, never a sleep.
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{Failure, profile::Disposable, snapshot};

/// The channel's protocol name, which the application announces first.
pub const PROTOCOL: &str = "geppio-automation-v1";
/// How long the application may take to open its window and serve the channel.
const STARTUP: Duration = Duration::from_secs(60);
/// How long a request may take, beyond its own wait.
const REPLY: Duration = Duration::from_secs(30);
/// How long `wait_for` waits for its condition.
const CONDITION: Duration = Duration::from_secs(15);
/// The window's content size in logical pixels.
pub const SIZE: &str = "1280x800";
/// The fixture project's folder, directly under the system temp folder.
const PROJECT_FOLDER: &str = "geppio-test-ui-project";
/// The interface language every case pins, so names are stable.
pub const LANGUAGE: &str = "pt-BR";

/// What a case's application starts with.
#[derive(Clone, Copy, Debug)]
pub struct Launch {
    /// Added to snapshot names when a case runs under several launches (`light-100`).
    pub tag: Option<&'static str>,
    /// `light` or `dark`.
    pub theme: &'static str,
    /// The interface scale: 1.0 or 1.25.
    pub zoom: f32,
    /// Files of a project folder created for the case (`GEPPIO_TEST_PROJECT`), if any.
    pub project: &'static [(&'static str, &'static str)],
}

impl Launch {
    /// The light theme at 100%, no project.
    pub const PLAIN: Launch = Launch {
        tag: None,
        theme: "light",
        zoom: 1.0,
        project: &[],
    };
}

/// Where a session's snapshots go and whether they are compared or recorded.
#[derive(Clone, Debug)]
pub struct Recording {
    /// `bless`: write the baselines instead of comparing.
    pub bless: bool,
    /// The case's baseline folder, `tests/ui/baselines/<case>`.
    pub baselines: PathBuf,
    /// The case's capture folder, `.local/ui/<run>/<case>`.
    pub captures: PathBuf,
}

/// A running application driven by a case.
pub struct Session {
    child: Child,
    input: ChildStdin,
    replies: Receiver<String>,
    next_id: u64,
    launch: Launch,
    recording: Recording,
    /// The state fields a snapshot keeps.
    fields: Vec<&'static str>,
    /// The steps so far, for failure messages.
    steps: Vec<String>,
    /// Snapshots that differ from their baseline, with their differences.
    pub mismatches: Vec<(String, Vec<String>)>,
    captured: usize,
    project: Option<Disposable>,
    // Declared last: removed after the application is gone.
    profile: Disposable,
}

impl Session {
    /// Starts `executable` with a new profile (and project, when `launch` has one) and waits
    /// for its channel.
    pub fn open(executable: &Path, launch: Launch, recording: Recording) -> Result<Self, Failure> {
        let fail = |what: &str, e: std::io::Error| Failure::new(format!("{what}: {e}"));
        let profile = Disposable::create("").map_err(|e| fail("profile folder", e))?;
        let project = if launch.project.is_empty() {
            None
        } else {
            let folder =
                Disposable::fixed(PROJECT_FOLDER).map_err(|e| fail("project folder", e))?;
            crate::profile::write_files(folder.path(), launch.project)
                .map_err(|e| fail("project files", e))?;
            Some(folder)
        };
        let mut command = Command::new(executable);
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("GEPPIO_") {
                command.env_remove(key);
            }
        }
        command
            .env("GEPPIO_TEST_PROFILE", profile.path())
            .env("GEPPIO_TEST_AUTOMATION", "1")
            .env("GEPPIO_TEST_SIZE", SIZE)
            .env("GEPPIO_TEST_REDUCED_MOTION", "1")
            .env("GEPPIO_TEST_THEME", launch.theme)
            .env("GEPPIO_TEST_ZOOM", launch.zoom.to_string())
            .env("GEPPIO_TEST_LANGUAGE", LANGUAGE)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(project) = &project {
            command.env("GEPPIO_TEST_PROJECT", project.path());
        }
        let mut child = command
            .spawn()
            .map_err(|e| fail("start the application", e))?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err(Failure::new(
                "the application's standard streams are missing",
            ));
        };
        let (sender, replies) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut session = Self {
            child,
            input,
            replies,
            next_id: 1,
            launch,
            recording,
            fields: vec!["experience", "codeActivity", "editing", "open"],
            steps: Vec::new(),
            mismatches: Vec::new(),
            captured: 0,
            project,
            profile,
        };
        session.ready()?;
        Ok(session)
    }

    fn ready(&mut self) -> Result<(), Failure> {
        let deadline = Instant::now() + STARTUP;
        loop {
            let line = self.line(deadline, "the channel's first line")?;
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if value["ready"] == json!(true) {
                return if value["protocol"] == PROTOCOL {
                    Ok(())
                } else {
                    Err(Failure::new(format!(
                        "the application speaks {}, not {PROTOCOL}",
                        value["protocol"]
                    )))
                };
            }
        }
    }

    fn line(&mut self, deadline: Instant, what: &str) -> Result<String, Failure> {
        let wait = deadline.saturating_duration_since(Instant::now());
        match self.replies.recv_timeout(wait) {
            Ok(line) => Ok(line),
            Err(RecvTimeoutError::Timeout) => Err(Failure::new(format!(
                "no answer within {} s while waiting for {what}",
                REPLY.as_secs()
            ))),
            Err(RecvTimeoutError::Disconnected) => Err(Failure::new(format!(
                "the application exited while waiting for {what}"
            ))),
        }
    }

    /// Sends `request` (an object without `id`) and returns its `ok` result.
    fn request(&mut self, mut request: Value, extra: Duration) -> Result<Value, Failure> {
        let id = self.next_id;
        self.next_id += 1;
        request["id"] = json!(id);
        writeln!(self.input, "{request}")
            .and_then(|()| self.input.flush())
            .map_err(|e| Failure::new(format!("the application's input closed: {e}")))?;
        let deadline = Instant::now() + REPLY + extra;
        let what = format!("the reply to {}", request["cmd"]);
        loop {
            let line = self.line(deadline, &what)?;
            let Ok(reply) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if reply["id"] != json!(id) {
                continue;
            }
            if let Some(error) = reply.get("error") {
                let mut message = error["message"].as_str().unwrap_or("error").to_owned();
                if let Some(ids) = error.get("ids") {
                    message.push_str(&format!("; ids on screen: {ids}"));
                }
                if let Some(busy) = error.get("busy") {
                    message.push_str(&format!("; busy: {busy}"));
                }
                return Err(Failure::new(message));
            }
            return Ok(reply["ok"].clone());
        }
    }

    /// Runs one named step, adding to its failure the step, the last state and the ids on
    /// screen.
    fn step<T>(
        &mut self,
        name: String,
        f: impl FnOnce(&mut Self) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        self.steps.push(name.clone());
        f(self).map_err(|failure| self.explain(&name, failure))
    }

    fn explain(&mut self, step: &str, failure: Failure) -> Failure {
        let state = self
            .request(json!({"cmd": "state"}), Duration::ZERO)
            .map(|s| {
                let fields: serde_json::Map<String, Value> = self
                    .fields
                    .iter()
                    .map(|f| ((*f).to_owned(), s[*f].clone()))
                    .collect();
                Value::Object(fields).to_string()
            })
            .unwrap_or_else(|e| format!("unavailable ({e})"));
        let ids = self
            .request(json!({"cmd": "tree"}), Duration::ZERO)
            .map(|t| {
                let ids: Vec<&str> = t["elements"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|e| e["id"].as_str())
                    .collect();
                ids.join(", ")
            })
            .unwrap_or_else(|e| format!("unavailable ({e})"));
        Failure::new(format!(
            "step {} `{step}` failed: {failure}\n  last state: {state}\n  ids on screen: {ids}",
            self.steps.len()
        ))
    }

    /// Clicks the centre of element `id`.
    pub fn click(&mut self, id: &str) -> Result<(), Failure> {
        self.step(format!("click {id}"), |s| {
            s.request(json!({"cmd": "click", "target": id}), Duration::ZERO)
                .map(drop)
        })
    }

    /// Moves the pointer over the centre of element `id`.
    pub fn hover(&mut self, id: &str) -> Result<(), Failure> {
        self.step(format!("hover {id}"), |s| {
            s.request(json!({"cmd": "hover", "target": id}), Duration::ZERO)
                .map(drop)
        })
    }

    /// Presses and releases space-separated keystrokes (`ctrl-s`, `escape`).
    pub fn press(&mut self, keys: &str) -> Result<(), Failure> {
        self.step(format!("press {keys}"), |s| {
            s.request(json!({"cmd": "press", "keys": keys}), Duration::ZERO)
                .map(drop)
        })
    }

    /// Types `text` into the focused element.
    pub fn type_text(&mut self, text: &str) -> Result<(), Failure> {
        self.step(format!("type {text:?}"), |s| {
            s.request(json!({"cmd": "type", "text": text}), Duration::ZERO)
                .map(drop)
        })
    }

    /// The elements on screen (`tree`).
    pub fn tree(&mut self) -> Result<Value, Failure> {
        self.step("tree".into(), |s| {
            s.request(json!({"cmd": "tree"}), Duration::ZERO)
        })
    }

    /// The application state (`state`).
    pub fn state(&mut self) -> Result<Value, Failure> {
        self.step("state".into(), |s| {
            s.request(json!({"cmd": "state"}), Duration::ZERO)
        })
    }

    /// Waits until nothing moves and nothing is pending.
    pub fn wait_idle(&mut self) -> Result<(), Failure> {
        self.step("wait idle".into(), |s| s.idle())
    }

    fn idle(&mut self) -> Result<(), Failure> {
        self.request(
            json!({"cmd": "wait_idle", "timeout_ms": 10_000}),
            Duration::from_secs(10),
        )
        .map(drop)
    }

    /// Waits until `until` holds for the application state, re-reading it after each idle
    /// frame, for at most 15 s; returns that state.
    pub fn wait_for(
        &mut self,
        description: &str,
        until: impl Fn(&Value) -> bool,
    ) -> Result<Value, Failure> {
        self.step(format!("wait for {description}"), |s| {
            let deadline = Instant::now() + CONDITION;
            loop {
                let state = s.request(json!({"cmd": "state"}), Duration::ZERO)?;
                if until(&state) {
                    return Ok(state);
                }
                if Instant::now() >= deadline {
                    return Err(Failure::new(format!(
                        "not reached within {} s",
                        CONDITION.as_secs()
                    )));
                }
                s.idle()?;
            }
        })
    }

    /// The state fields every later snapshot keeps (besides the elements on screen).
    pub fn keep_state(&mut self, fields: &[&'static str]) {
        self.fields = fields.to_vec();
    }

    /// A project file's path on disk, for checks of what the application wrote.
    pub fn project_file(&self, relative: &str) -> Option<PathBuf> {
        self.project.as_ref().map(|p| {
            relative
                .split('/')
                .fold(p.path().to_path_buf(), |path, part| path.join(part))
        })
    }

    /// Records the semantic snapshot `name` (compared with, or written as, its baseline) and
    /// a capture of the frame for visual review.
    pub fn snapshot(&mut self, name: &str) -> Result<(), Failure> {
        let name = match self.launch.tag {
            Some(tag) => format!("{name}-{tag}"),
            None => name.to_owned(),
        };
        self.step(format!("snapshot {name}"), |s| {
            s.idle()?;
            let tree = s.request(json!({"cmd": "tree"}), Duration::ZERO)?;
            let state = s.request(json!({"cmd": "state"}), Duration::ZERO)?;
            let fields = s.fields.clone();
            let mut actual = snapshot::build(&tree, &state, &fields);
            // The project folder's name changes every run; snapshots name it `<project>`.
            if let Some(name) = s.project.as_ref().and_then(|p| p.path().file_name()) {
                snapshot::replace_text(&mut actual, &name.to_string_lossy(), "<project>");
            }
            s.record(&name, &actual)?;
            s.capture(&name)
        })
    }

    fn record(&mut self, name: &str, actual: &Value) -> Result<(), Failure> {
        let path = self.recording.baselines.join(format!("{name}.json"));
        let io = |e: std::io::Error| Failure::new(format!("{}: {e}", path.display()));
        if self.recording.bless {
            std::fs::create_dir_all(&self.recording.baselines).map_err(io)?;
            return std::fs::write(&path, snapshot::render(actual)).map_err(io);
        }
        let text = std::fs::read_to_string(&path).map_err(|e| {
            Failure::new(format!(
                "no baseline {} ({e}); record it with `bless`",
                path.display()
            ))
        })?;
        let expected: Value = serde_json::from_str(&text)
            .map_err(|e| Failure::new(format!("{}: {e}", path.display())))?;
        let diff = snapshot::compare(&expected, actual);
        if !diff.is_empty() {
            self.mismatches.push((name.to_owned(), diff));
        }
        Ok(())
    }

    /// Captures the frame inside the profile, then moves it to the run's capture folder.
    fn capture(&mut self, name: &str) -> Result<(), Failure> {
        self.captured += 1;
        let relative = format!("captures/{}.png", self.captured);
        self.request(json!({"cmd": "capture", "path": relative}), Duration::ZERO)?;
        let from = self
            .profile
            .path()
            .join("captures")
            .join(format!("{}.png", self.captured));
        let to = self.recording.captures.join(format!("{name}.png"));
        let io = |e: std::io::Error| Failure::new(format!("{}: {e}", to.display()));
        std::fs::create_dir_all(&self.recording.captures).map_err(io)?;
        std::fs::copy(&from, &to).map_err(io)?;
        let _ = std::fs::remove_file(&from);
        Ok(())
    }

    /// Asks the application to quit and waits until its output closes, for at most 10 s; a
    /// session dropped without closing kills the application.
    pub fn close(mut self) -> Result<(), Failure> {
        let asked = self.request(json!({"cmd": "quit"}), Duration::ZERO);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            match self.replies.recv_timeout(wait) {
                Ok(_) => {}
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(Failure::new("the application did not quit within 10 s"));
                }
            }
        }
        let _ = self.child.wait();
        asked.map(drop)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
