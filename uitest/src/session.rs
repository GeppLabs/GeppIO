//! One running instance of the automation build, with a disposable profile, and the calls a
//! case makes. Every call addresses elements by automation id; waits follow the
//! application's frames and state, never a sleep.
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Child, ChildStdin},
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{
    Failure,
    launch::{self, Fixture, Language, Launch},
    snapshot,
};

/// The channel's protocol name, which the application announces first.
pub const PROTOCOL: &str = "geppio-automation-v1";
/// How long the application may take to open its window and serve the channel.
const STARTUP: Duration = Duration::from_secs(60);
/// How long a request may take, beyond its own wait.
const REPLY: Duration = Duration::from_secs(30);
/// How long a step waits for the window to be idle, `wait_for` for its condition, a click or a
/// hover for its target, and [`crate::cases::id_with`] for an element. It is the limit of a
/// failure only: on a busy machine Git's answer can take longer than ten seconds.
pub(crate) const CONDITION: Duration = Duration::from_secs(40);
/// How long the application may take to quit.
const QUIT: Duration = Duration::from_secs(10);

/// Where a session's snapshots go and whether they are compared or recorded.
#[derive(Clone, Debug)]
pub struct Recording {
    /// `bless`: write the baselines instead of comparing.
    pub bless: bool,
    /// The case's baseline folder, `tests/ui/baselines/<case>[@en]`.
    pub baselines: PathBuf,
    /// The case's capture folder, `.local/ui/<run>/<case>[@en]`; `None` when the run takes no
    /// captures.
    pub captures: Option<PathBuf>,
    /// The snapshot names the case declares; a snapshot outside them is a failure.
    pub declared: &'static [&'static str],
}

impl Recording {
    /// No snapshots at all: a session that only measures (`geppio-uitest perf`).
    pub fn none() -> Self {
        Self {
            bless: false,
            baselines: PathBuf::new(),
            captures: None,
            declared: &[],
        }
    }
}

/// A running application driven by a case.
pub struct Session {
    child: Child,
    input: ChildStdin,
    replies: Receiver<String>,
    next_id: u64,
    executable: PathBuf,
    launch: Launch,
    recording: Recording,
    /// The state fields a snapshot keeps.
    fields: Vec<&'static str>,
    /// The steps so far and how long each took, for failure messages and the report.
    pub(crate) steps: Vec<(String, Duration)>,
    /// Snapshots that differ from their baseline, with their differences.
    pub mismatches: Vec<(String, Vec<String>)>,
    /// The declared snapshots this launch took, in order.
    pub taken: Vec<&'static str>,
    captured: usize,
    /// From the start of the last launch's process to its channel's first line.
    ready_after: Duration,
    // Declared last: removed after the application is gone.
    fixture: Fixture,
}

impl Session {
    /// Starts `executable` with a new profile (and project, when `launch` has one) and waits
    /// for its channel.
    pub fn open(executable: &Path, launch: Launch, recording: Recording) -> Result<Self, Failure> {
        let fixture = Fixture::create(&launch)?;
        let running = launch::start(executable, &launch, &fixture)?;
        let started = running.started;
        let mut session = Self {
            child: running.child,
            input: running.input,
            replies: running.replies,
            next_id: 1,
            executable: executable.to_path_buf(),
            launch,
            recording,
            fields: vec!["experience", "codeActivity", "editing", "open"],
            steps: Vec::new(),
            mismatches: Vec::new(),
            taken: Vec::new(),
            captured: 0,
            ready_after: Duration::ZERO,
            fixture,
        };
        session.ready(started)?;
        Ok(session)
    }

    /// The time from the start of the last launch's process (just before the runner
    /// created it) to its channel's first line: an outer bound of its start.
    pub fn ready_after(&self) -> Duration {
        self.ready_after
    }

    /// Quits the application and starts it again on the same profile and project, as a
    /// user closing and reopening it would.
    pub fn restart(&mut self) -> Result<(), Failure> {
        self.restart_after(|_| Ok(()))
    }

    /// The same, `between` changing the files of the profile while no application runs.
    pub fn restart_after(
        &mut self,
        between: impl FnOnce(&Path) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        self.step("restart".into(), |s| {
            s.quit()?;
            between(s.fixture.profile.path())?;
            let running = launch::start(&s.executable, &s.launch, &s.fixture)?;
            let started = running.started;
            s.child = running.child;
            s.input = running.input;
            s.replies = running.replies;
            s.next_id = 1;
            s.ready(started)
        })
    }

    fn ready(&mut self, started: Instant) -> Result<(), Failure> {
        let deadline = Instant::now() + STARTUP;
        loop {
            let line = self.line(deadline, STARTUP, "the channel's first line")?;
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if value["ready"] == json!(true) {
                self.ready_after = started.elapsed();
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

    /// The next line of the application's output, before `deadline`, which ends a wait of
    /// `waited` in all (named when it runs out).
    fn line(&mut self, deadline: Instant, waited: Duration, what: &str) -> Result<String, Failure> {
        let wait = deadline.saturating_duration_since(Instant::now());
        match self.replies.recv_timeout(wait) {
            Ok(line) => Ok(line),
            Err(RecvTimeoutError::Timeout) => Err(Failure::new(format!(
                "no answer within {} s while waiting for {what}",
                waited.as_secs()
            ))),
            Err(RecvTimeoutError::Disconnected) => Err(Failure::new(format!(
                "the application exited while waiting for {what}"
            ))),
        }
    }

    /// Sends `request` (an object without `id`) and returns its `ok` result, waiting for it
    /// `extra` longer than a request usually may take.
    pub(crate) fn request(
        &mut self,
        mut request: Value,
        extra: Duration,
    ) -> Result<Value, Failure> {
        let id = self.next_id;
        self.next_id += 1;
        request["id"] = json!(id);
        writeln!(self.input, "{request}")
            .and_then(|()| self.input.flush())
            .map_err(|e| Failure::new(format!("the application's input closed: {e}")))?;
        let waited = REPLY + extra;
        let deadline = Instant::now() + waited;
        let what = format!("the reply to {}", request["cmd"]);
        loop {
            let line = self.line(deadline, waited, &what)?;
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
    pub(crate) fn step<T>(
        &mut self,
        name: String,
        f: impl FnOnce(&mut Self) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let (at, started) = (self.steps.len(), Instant::now());
        self.steps.push((name.clone(), Duration::ZERO));
        let done = f(self);
        if let Some((_, took)) = self.steps.get_mut(at) {
            *took = started.elapsed();
        }
        done.map_err(|failure| self.explain(&name, failure))
    }

    fn explain(&mut self, step: &str, failure: Failure) -> Failure {
        let state = self
            .request(json!({"cmd": "state"}), Duration::ZERO)
            .map(|s| {
                let fields: serde_json::Map<String, Value> = self
                    .fields
                    .iter()
                    .map(|f| ((*f).to_owned(), snapshot::field(&s, f).clone()))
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

    /// Waits, as a person would, until element `id` is on screen and, for a click, enabled,
    /// for at most [`CONDITION`]. The elements are those of the last frame drawn, which can be one
    /// frame behind the state a step has just waited for; and a click on a disabled element
    /// does nothing, and would only show as a later step that never comes. An element that
    /// never comes is left to the command, which names the ids that are on screen.
    fn on_screen(&mut self, id: &str, click: bool) -> Result<(), Failure> {
        let deadline = Instant::now() + CONDITION;
        loop {
            let tree = self.request(json!({"cmd": "tree"}), Duration::ZERO)?;
            let disabled = tree["elements"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|element| element["id"] == id)
                .map(|element| {
                    element["states"]
                        .as_array()
                        .is_some_and(|states| states.iter().any(|state| state == "disabled"))
                });
            match disabled {
                Some(false) => return Ok(()),
                Some(true) if !click => return Ok(()),
                Some(true) if Instant::now() >= deadline => {
                    return Err(Failure::new(format!(
                        "`{id}` stayed disabled for {} s",
                        CONDITION.as_secs()
                    )));
                }
                None if Instant::now() >= deadline => return Ok(()),
                Some(true) | None => self.idle()?,
            }
        }
    }

    /// Clicks the centre of element `id`, once it is on screen and enabled.
    pub fn click(&mut self, id: &str) -> Result<(), Failure> {
        self.step(format!("click {id}"), |s| {
            s.on_screen(id, true)?;
            s.request(json!({"cmd": "click", "target": id}), Duration::ZERO)
                .map(drop)
        })
    }

    /// Clicks the centre of element `id`, once it is on screen and enabled, with modifier
    /// keys held (`ctrl`, `shift`, `alt`, joined by `-`).
    pub fn click_with(&mut self, id: &str, modifiers: &str) -> Result<(), Failure> {
        self.step(format!("click {id} with {modifiers}"), |s| {
            s.on_screen(id, true)?;
            s.request(
                json!({"cmd": "click", "target": id, "modifiers": modifiers}),
                Duration::ZERO,
            )
            .map(drop)
        })
    }

    /// Moves the pointer over the centre of element `id`, once it is on screen.
    pub fn hover(&mut self, id: &str) -> Result<(), Failure> {
        self.step(format!("hover {id}"), |s| {
            s.on_screen(id, false)?;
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

    /// Waits until nothing moves and nothing is pending, for at most [`CONDITION`].
    pub fn wait_idle(&mut self) -> Result<(), Failure> {
        self.step("wait idle".into(), |s| s.idle())
    }

    fn idle(&mut self) -> Result<(), Failure> {
        self.idle_frames().map(drop)
    }

    /// Waits until nothing moves and nothing is pending; returns the frames it waited for.
    pub(crate) fn idle_frames(&mut self) -> Result<u64, Failure> {
        let reply = self.request(
            json!({"cmd": "wait_idle", "timeout_ms": CONDITION.as_secs() * 1000}),
            CONDITION,
        )?;
        reply["frames"]
            .as_u64()
            .ok_or_else(|| Failure::new(format!("the reply has no frames: {reply}")))
    }

    /// Waits until `until` holds for the application state, re-reading it after each idle
    /// frame, for at most [`CONDITION`]; returns that state.
    pub fn wait_for(
        &mut self,
        description: &str,
        until: impl Fn(&Value) -> bool,
    ) -> Result<Value, Failure> {
        self.wait_within(CONDITION, description, until)
    }

    /// [`Self::wait_for`], for at most `limit`: what the application does by itself a while after
    /// its cause may take longer.
    pub fn wait_within(
        &mut self,
        limit: Duration,
        description: &str,
        until: impl Fn(&Value) -> bool,
    ) -> Result<Value, Failure> {
        self.step(format!("wait for {description}"), |s| {
            let deadline = Instant::now() + limit;
            loop {
                let state = s.request(json!({"cmd": "state"}), Duration::ZERO)?;
                if until(&state) {
                    return Ok(state);
                }
                if Instant::now() >= deadline {
                    return Err(Failure::new(format!(
                        "not reached within {} s",
                        limit.as_secs()
                    )));
                }
                s.idle()?;
            }
        })
    }

    /// Waits until `finds` has something in the elements on screen (`tree`) and the application state,
    /// read one after the other, for at most `limit`: what a plugin drew is in no state. `None` once
    /// that time is over.
    pub fn look_for<T>(
        &mut self,
        limit: Duration,
        description: &str,
        finds: impl Fn(&Value, &Value) -> Option<T>,
    ) -> Result<Option<T>, Failure> {
        self.step(format!("look for {description}"), |s| {
            let deadline = Instant::now() + limit;
            loop {
                let tree = s.request(json!({"cmd": "tree"}), Duration::ZERO)?;
                let state = s.request(json!({"cmd": "state"}), Duration::ZERO)?;
                let found = finds(&tree, &state);
                if found.is_some() || Instant::now() >= deadline {
                    return Ok(found);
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
        self.project_folder().map(|p| {
            relative
                .split('/')
                .fold(p.to_path_buf(), |path, part| path.join(part))
        })
    }

    /// The application's process.
    pub(crate) fn process(&self) -> u32 {
        self.child.id()
    }

    /// The project folder on disk, when the launch has one.
    pub fn project_folder(&self) -> Option<&Path> {
        self.fixture.project.as_ref().map(|p| p.path())
    }

    /// Records the semantic snapshot `name` (compared with, or written as, its baseline) and
    /// a capture of the frame for visual review. `name` must be one of the case's declared
    /// snapshots; a launch that does not record it only waits for idle.
    pub fn snapshot(&mut self, name: &str) -> Result<(), Failure> {
        let Some(declared) = self
            .recording
            .declared
            .iter()
            .find(|d| **d == name)
            .copied()
        else {
            return Err(self.explain(
                &format!("snapshot {name}"),
                Failure::new("the case does not declare this snapshot"),
            ));
        };
        if !self.launch.records(name) {
            return self.wait_idle();
        }
        self.taken.push(declared);
        let name = self.launch.snapshot_name(name);
        self.step(format!("snapshot {name}"), |s| {
            s.idle()?;
            let tree = s.request(json!({"cmd": "tree"}), Duration::ZERO)?;
            let state = s.request(json!({"cmd": "state"}), Duration::ZERO)?;
            let fields = s.fields.clone();
            let mut actual = snapshot::build(&tree, &state, &fields);
            // The project folder's name changes every run, and its path is this machine's.
            let machine = machine_folders();
            snapshot::hide_machine(&mut actual, s.project_folder(), &machine).map_err(|left| {
                Failure::new(format!(
                    "a path of this machine is in the result, which goes to the repository: {}",
                    left.join("; ")
                ))
            })?;
            // An English launch shows no text left in Portuguese.
            if s.launch.language == Language::En {
                let left = snapshot::untranslated_names(&actual);
                if !left.is_empty() {
                    return Err(Failure::new(format!(
                        "names in English hold text left in Portuguese: {}",
                        left.join("; ")
                    )));
                }
            }
            s.record(&name, &actual)?;
            match s.recording.captures.clone() {
                Some(folder) => s.capture(&name, &folder),
                None => Ok(()),
            }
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

    /// Captures the frame inside the profile, then moves it to the run's capture `folder`.
    fn capture(&mut self, name: &str, folder: &Path) -> Result<(), Failure> {
        self.captured += 1;
        let relative = format!("captures/{}.png", self.captured);
        self.request(json!({"cmd": "capture", "path": relative}), Duration::ZERO)?;
        let from = self
            .fixture
            .profile
            .path()
            .join("captures")
            .join(format!("{}.png", self.captured));
        let to = folder.join(format!("{name}.png"));
        let io = |e: std::io::Error| Failure::new(format!("{}: {e}", to.display()));
        std::fs::create_dir_all(folder).map_err(io)?;
        std::fs::copy(&from, &to).map_err(io)?;
        let _ = std::fs::remove_file(&from);
        Ok(())
    }

    /// Asks the application to quit and waits until its output closes and it exits, for at
    /// most 10 s.
    fn quit(&mut self) -> Result<(), Failure> {
        let asked = self.request(json!({"cmd": "quit"}), Duration::ZERO);
        let deadline = Instant::now() + QUIT;
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            match self.replies.recv_timeout(wait) {
                Ok(_) => {}
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(Failure::new(format!(
                        "the application did not quit within {} s",
                        QUIT.as_secs()
                    )));
                }
            }
        }
        let _ = self.child.wait();
        asked.map(drop)
    }

    /// Asks the application to quit and waits until it is gone, for at most 10 s; a session
    /// dropped without closing kills the application.
    pub fn close(mut self) -> Result<(), Failure> {
        self.quit()
    }
}

/// The folders of this machine that no result may have: the person's and the temporary one, as the
/// system names them and as they are without links and short names.
fn machine_folders() -> Vec<PathBuf> {
    let named = [std::env::home_dir(), Some(std::env::temp_dir())];
    let mut folders: Vec<PathBuf> = named.into_iter().flatten().collect();
    let resolved = folders
        .iter()
        .filter_map(|folder| folder.canonicalize().ok());
    folders.extend(resolved.collect::<Vec<_>>());
    folders
}

impl Drop for Session {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
