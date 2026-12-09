//! What a case's application starts with, and starting it: the disposable folders, the
//! test hooks' environment and the channel's streams.
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::Instant,
};

use crate::{Failure, profile::Disposable};

/// The window's content size in logical pixels.
pub const SIZE: &str = "1280x800";
/// The fixture project's folder, directly under the system temp folder.
pub const PROJECT_FOLDER: &str = "geppio-test-ui-project";

/// The interface language a launch pins, so names are stable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Language {
    PtBr,
    En,
}

impl Language {
    /// The value of `GEPPIO_TEST_LANGUAGE`.
    pub fn hook(self) -> &'static str {
        match self {
            Self::PtBr => "pt-BR",
            Self::En => "en",
        }
    }

    /// Added to the case's baseline and capture folders: nothing for pt-BR, `@en` for
    /// English.
    pub fn folder_suffix(self) -> &'static str {
        match self {
            Self::PtBr => "",
            Self::En => "@en",
        }
    }
}

/// Prepares the project folder after its files are written (a Git repository).
pub type Prepare = fn(&Path) -> Result<(), Failure>;

/// What a case's application starts with.
#[derive(Clone, Copy, Debug)]
pub struct Launch {
    /// Added to snapshot names when a case runs under several launches (`light-100`).
    pub tag: Option<&'static str>,
    /// `light` or `dark`.
    pub theme: &'static str,
    /// The interface scale: 1.0 or 1.25.
    pub zoom: f32,
    pub language: Language,
    /// Files of a project folder created for the case (`GEPPIO_TEST_PROJECT`), if any.
    pub project: &'static [(&'static str, &'static str)],
    /// Runs on the project folder once its files are written.
    pub prepare: Option<Prepare>,
    /// Further test hooks (`GEPPIO_TEST_REPLACE_HOLD`, `GEPPIO_TEST_SAMPLES`), besides those
    /// every launch sets.
    pub hooks: &'static [(&'static str, &'static str)],
    /// The snapshots this launch records; empty records all of the case's snapshots.
    pub only: &'static [&'static str],
    /// Reduced motion (`GEPPIO_TEST_REDUCED_MOTION`): on for every case, so nothing moves
    /// between two snapshots; a timed scenario may turn it off.
    pub reduced_motion: bool,
}

impl Launch {
    /// The light theme at 100% in pt-BR, reduced motion, no project.
    pub const PLAIN: Launch = Launch {
        tag: None,
        theme: "light",
        zoom: 1.0,
        language: Language::PtBr,
        project: &[],
        prepare: None,
        hooks: &[],
        only: &[],
        reduced_motion: true,
    };

    /// The case's baseline (and capture) folder under this launch: `<case>` or `<case>@en`.
    pub fn folder(&self, case: &str) -> String {
        format!("{case}{}", self.language.folder_suffix())
    }

    /// The name snapshot `name` is recorded under: `<name>` or `<name>-<tag>`.
    pub fn snapshot_name(&self, name: &str) -> String {
        match self.tag {
            Some(tag) => format!("{name}-{tag}"),
            None => name.to_owned(),
        }
    }

    /// Whether this launch records snapshot `name` of its case.
    pub fn records(&self, name: &str) -> bool {
        self.only.is_empty() || self.only.contains(&name)
    }

    /// The baseline files this launch writes for a case with `snapshots`, relative to the
    /// baselines folder, `/`-separated.
    pub fn baseline_files(&self, case: &str, snapshots: &[&str]) -> Vec<String> {
        snapshots
            .iter()
            .filter(|name| self.records(name))
            .map(|name| format!("{}/{}.json", self.folder(case), self.snapshot_name(name)))
            .collect()
    }

    fn has_project(&self) -> bool {
        !self.project.is_empty() || self.prepare.is_some()
    }
}

/// The disposable folders of one case: the profile and, when the launch has one, the
/// project. A second launch of the application in the same case reuses them.
#[derive(Debug)]
pub struct Fixture {
    pub project: Option<Disposable>,
    // Declared last: removed after the project.
    pub profile: Disposable,
}

impl Fixture {
    pub fn create(launch: &Launch) -> Result<Self, Failure> {
        let fail = |what: &str, e: std::io::Error| Failure::new(format!("{what}: {e}"));
        let profile = Disposable::create("").map_err(|e| fail("profile folder", e))?;
        let project = if launch.has_project() {
            let folder =
                Disposable::fixed(PROJECT_FOLDER).map_err(|e| fail("project folder", e))?;
            crate::profile::write_files(folder.path(), launch.project)
                .map_err(|e| fail("project files", e))?;
            if let Some(prepare) = launch.prepare {
                prepare(folder.path())?;
            }
            Some(folder)
        } else {
            None
        };
        Ok(Self { project, profile })
    }
}

/// A started application: the process and its channel's streams.
pub struct Running {
    pub child: Child,
    pub input: ChildStdin,
    pub replies: Receiver<String>,
    /// Just before the process was created.
    pub started: Instant,
}

/// Starts `executable` with the launch's hooks on `fixture`; the caller waits for the
/// channel's first line.
pub fn start(executable: &Path, launch: &Launch, fixture: &Fixture) -> Result<Running, Failure> {
    let mut command = Command::new(executable);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GEPPIO_") {
            command.env_remove(key);
        }
    }
    command
        .envs(launch.hooks.iter().copied())
        .env("GEPPIO_TEST_PROFILE", fixture.profile.path())
        .env("GEPPIO_TEST_AUTOMATION", "1")
        .env("GEPPIO_TEST_SIZE", SIZE)
        .env(
            "GEPPIO_TEST_REDUCED_MOTION",
            if launch.reduced_motion { "1" } else { "0" },
        )
        .env("GEPPIO_TEST_THEME", launch.theme)
        .env("GEPPIO_TEST_ZOOM", launch.zoom.to_string())
        .env("GEPPIO_TEST_LANGUAGE", launch.language.hook())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(project) = &fixture.project {
        command.env("GEPPIO_TEST_PROJECT", project.path());
    }
    let started = Instant::now();
    let mut child = command
        .spawn()
        .map_err(|e| Failure::new(format!("start the application: {e}")))?;
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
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
    Ok(Running {
        child,
        input,
        replies,
        started,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseline_files_follow_the_language_tag_and_selection() {
        let plain = Launch::PLAIN;
        assert_eq!(
            plain.baseline_files("settings", &["open", "closed"]),
            ["settings/open.json", "settings/closed.json"]
        );
        let english = Launch {
            tag: Some("light-100"),
            language: Language::En,
            only: &["closed"],
            ..Launch::PLAIN
        };
        assert_eq!(
            english.baseline_files("settings", &["open", "closed"]),
            ["settings@en/closed-light-100.json"]
        );
        assert!(!english.records("open"));
    }
}
