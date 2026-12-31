//! What the plugins' thread tells that went wrong, as notes in the diagnostics folder with its
//! causes: the grants that could not be read or saved, the plugins the host refused, their own data
//! that could not be read or saved, why the thread is over, and that the application ended too early
//! for some of what was left to write. What the person is to know of it while GeppIO runs is behind
//! the bell ([`crate::plugins_bell`]).
//!
//! A note says it in fixed texts of the code, with the numbers of installations: nothing that a
//! plugin or the person wrote is in it, and no path. Each thing is told once in a run, so one that
//! happens again and again writes no file each time; and each file holds everything told in the
//! run until then, so the last one is enough. What could not be written is told in the next one.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use geppio_app_core::plugins::{Over, Report};
use geppio_fs::{AbsPath, Diagnostics, Disk};
use geppio_plugin_host::broker::Saved;
use geppio_plugin_host::grants_file::FileProblem;
use geppio_plugin_host::{StoreError, StoreProblem};

use crate::crash::{keep, timestamp};

/// How the names of these files begin. The crash reports are of other families, so neither pushes
/// out the other's.
const FAMILY: &str = "plugin-notes-";

/// What was told in this run; clones share it.
#[derive(Clone, Debug, Default)]
pub struct Told(Arc<Inner>);

#[derive(Debug, Default)]
struct Inner {
    /// Each thing told, a line, in the order it was first told.
    lines: Mutex<Vec<String>>,
    /// How many of them the last file that was written holds.
    written: AtomicUsize,
    /// How many files were tried. Held as long as one is being written.
    files: Mutex<usize>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Told {
    /// Adds what `report` tells; whether something of all that was told is in no file yet.
    pub fn add(&self, report: &Report) -> bool {
        let mut told = lock(&self.0.lines);
        for line in lines(report) {
            if !told.contains(&line) {
                told.push(line);
            }
        }
        told.len() > self.0.written.load(Ordering::Acquire)
    }

    /// Writes all that was told, when some of it is in no file yet, as a new file of the
    /// diagnostics folder with the time `seconds` since the Unix epoch; where it went. Only what
    /// was written counts as told. It waits for one that is being written: never on the
    /// interface's thread.
    pub fn write<D: Disk>(&self, diagnostics: &Diagnostics<D>, seconds: u64) -> Option<AbsPath> {
        let mut files = lock(&self.0.files);
        let told = lock(&self.0.lines).clone();
        if told.len() <= self.0.written.load(Ordering::Acquire) {
            return None;
        }
        *files += 1;
        // Another process of the application may write one in the same second.
        let (time, process) = (timestamp(seconds, false), std::process::id());
        let name = format!("{FAMILY}{time}-{process}-{files}.txt");
        let text = format!(
            "GeppIO {}\nTime (UTC): {}\n\n{}\n",
            env!("CARGO_PKG_VERSION"),
            timestamp(seconds, true),
            told.join("\n")
        );
        let path = keep(diagnostics, FAMILY, &name, &text)?;
        self.0.written.store(told.len(), Ordering::Release);
        Some(path)
    }
}

/// The end of the application was late ([`Report::late`]).
const LATE: &str = "The end of GeppIO did not wait for all that was left to write, so what plugins \
                    changed last may be missing.";

/// What `report` tells that went wrong, one line each.
fn lines(report: &Report) -> Vec<String> {
    let mut lines = Vec::new();
    for reported in &report.grant_problems {
        lines.push(match &reported.problem {
            FileProblem::Unreadable(why) => format!(
                "Grants: the file could not be read, so no plugin has any in this run, and it is \
                 kept as it is ({why})."
            ),
            FileProblem::NotSaved(why) => {
                format!("Grants: a change is not on the disk and counts for this run only ({why}).")
            }
        });
    }
    if let Some(Saved::NotSaved(why)) = &report.started {
        lines.push(format!(
            "Grants: what the file holds of plugins that were uninstalled, or that no plugin may \
             have, is still there ({why})."
        ));
    }
    for (id, why) in &report.refused {
        lines.push(format!("Plugin {id}: it does not run, refused ({why})."));
    }
    lines.extend(report.data_problems.iter().map(of_data));
    if let Some(over) = report.over.as_ref().and_then(of_the_end) {
        lines.push(over);
    }
    if report.late {
        lines.push(LATE.to_owned());
    }
    lines
}

fn of_data(problem: &StoreProblem) -> String {
    let id = problem.installation;
    match problem.error {
        StoreError::Read => format!("Plugin {id}: its own data could not be read."),
        StoreError::Unreadable(why) => format!(
            "Plugin {id}: its own data is not what this version reads, and its file is kept as it \
             is ({why:?})."
        ),
        StoreError::Write => format!("Plugin {id}: a change of its own data could not be saved."),
    }
}

/// Why no plugin runs any more; nothing when the application ended them.
fn of_the_end(over: &Over) -> Option<String> {
    Some(match over {
        Over::Ended => return None,
        Over::NoRuntime(why) => format!("No plugin runs: {}.", why.0),
        Over::WritesLate => "No plugin runs: what was waiting to be written as they started was \
                             not written in time."
            .to_owned(),
        Over::Panicked => "No plugin runs: an unexpected error of GeppIO ended them.".to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use geppio_app_core::plugins::RuntimeProblem;
    use geppio_fs::FsError;
    use geppio_fs::disk::memory::Step;
    use geppio_plugin_host::grants_file::Reported;
    use geppio_plugin_host::{DataFault, HostError, InstallationId};

    use super::*;
    use crate::testkit::{MemoryDisk, memory_profile};

    const FROM: u64 = 1_796_409_005;

    fn id(n: u8) -> InstallationId {
        InstallationId::from_bytes([n; 16])
    }

    fn grants(problem: FileProblem) -> Report {
        Report {
            grant_problems: vec![Reported { problem, times: 3 }],
            ..Report::default()
        }
    }

    fn over(over: Over) -> Report {
        Report {
            over: Some(over),
            ..Report::default()
        }
    }

    /// Every way in which a permission, a plugin or its data is missing.
    fn all() -> Vec<Report> {
        let failed = HostError::Disk(FsError::Io);
        let data = |error| Report {
            data_problems: vec![StoreProblem {
                installation: id(2),
                error,
            }],
            ..Report::default()
        };
        vec![
            grants(FileProblem::Unreadable(failed.clone())),
            grants(FileProblem::NotSaved(failed.clone())),
            Report {
                started: Some(Saved::NotSaved(failed)),
                ..Report::default()
            },
            Report {
                refused: vec![(id(1), HostError::Installed)],
                ..Report::default()
            },
            data(StoreError::Read),
            data(StoreError::Unreadable(DataFault::Owner)),
            data(StoreError::Write),
            over(Over::NoRuntime(RuntimeProblem("no engine".to_owned()))),
            over(Over::WritesLate),
            over(Over::Panicked),
            Report {
                late: true,
                ..Report::default()
            },
        ]
    }

    /// The disk and the diagnostics folder of a test.
    fn folder(tag: &str) -> (MemoryDisk, Diagnostics<MemoryDisk>) {
        let (disk, profile) = memory_profile(tag);
        (disk, profile.diagnostics())
    }

    /// The names in the diagnostics folder, in their order, and the text of the last of them.
    fn kept(disk: &MemoryDisk, diagnostics: &Diagnostics<MemoryDisk>) -> (Vec<String>, String) {
        let folder = diagnostics.path().unwrap();
        let mut names = disk.names(folder.as_str());
        names.sort();
        let last = names.last().expect("a file");
        let bytes = disk.file(&format!(r"{}\{last}", folder.as_str())).unwrap();
        (names, String::from_utf8(bytes).unwrap())
    }

    /// The note of one report alone.
    fn note(report: &Report) -> Option<String> {
        let (disk, diagnostics) = folder("one-note");
        let told = Told::default();
        let new = told.add(report);
        assert_eq!(told.write(&diagnostics, FROM).is_some(), new);
        new.then(|| kept(&disk, &diagnostics).1)
    }

    #[test]
    fn nothing_that_is_missing_is_missing_in_silence() {
        let notes: BTreeSet<_> = all().iter().map(note).collect();
        assert_eq!(notes.len(), all().len(), "each in words of its own");
        assert!(!notes.contains(&None));
        // What a screen has to show, or what the application did itself, is no note.
        for quiet in [
            Report::default(),
            over(Over::Ended),
            Report {
                started: Some(Saved::Written),
                changed: BTreeSet::from([id(1)]),
                ..Report::default()
            },
        ] {
            assert_eq!(note(&quiet), None);
        }
    }

    /// A plugin that meets one problem without end writes one file of it; the next thing told is in
    /// a file with all that was told before.
    #[test]
    fn each_thing_is_told_once_and_the_last_file_holds_them_all() {
        let (disk, diagnostics) = folder("told-once");
        let told = Told::default();
        let (unread, over) = (all().remove(0), over(Over::Panicked));
        assert!(told.add(&unread));
        assert!(told.write(&diagnostics, FROM).is_some());
        let (names, text) = kept(&disk, &diagnostics);
        let process = std::process::id();
        let first = format!("plugin-notes-20261204-183005-{process}-1.txt");
        assert_eq!(names, std::slice::from_ref(&first));
        assert_eq!(
            text,
            format!(
                "GeppIO {}\nTime (UTC): 2026-12-04 18:30:05\n\nGrants: the file could not be read, \
                 so no plugin has any in this run, and it is kept as it is (the grants file: a \
                 system failure).\n",
                env!("CARGO_PKG_VERSION")
            )
        );
        for _ in 0..100 {
            assert!(!told.add(&unread));
            assert_eq!(told.write(&diagnostics, FROM), None);
        }
        assert!(told.add(&over));
        assert!(told.write(&diagnostics, FROM + 60).is_some());
        let (names, text) = kept(&disk, &diagnostics);
        let second = format!("plugin-notes-20261204-183105-{process}-2.txt");
        assert_eq!(names, [first, second]);
        assert!(text.contains("Grants: "), "{text}");
        assert!(text.contains("No plugin runs: "), "{text}");
    }

    /// Only what is in a file counts as told: what the disk refused is in the next one, also when
    /// nothing new is told until then.
    #[test]
    fn a_note_that_was_not_written_is_written_with_the_next() {
        let (disk, diagnostics) = folder("told-again");
        let told = Told::default();
        let unread = all().remove(0);
        assert!(told.add(&unread));
        disk.fail(Step::Create, 1);
        assert_eq!(told.write(&diagnostics, FROM), None);
        assert!(told.add(&Report::default()), "it is still to be told");
        assert!(told.write(&diagnostics, FROM).is_some());
        let (names, text) = kept(&disk, &diagnostics);
        assert_eq!(names.len(), 1);
        assert!(text.contains("Grants: "), "{text}");
        assert!(!told.add(&unread));
    }

    /// What a grants file says is quoted in one of the host's errors, never in a note.
    #[test]
    fn a_note_quotes_nothing_of_a_file() {
        let quoted = geppio_core::stored::FormatError::Malformed("unknown field `typed`".into());
        let report = grants(FileProblem::Unreadable(HostError::Format(quoted)));
        let note = note(&report).expect("it is told");
        assert!(!note.contains("typed"), "{note}");
    }

    #[test]
    fn the_notes_push_out_no_crash_report() {
        let (disk, diagnostics) = folder("notes");
        for family in ["crash-", "plugins-"] {
            let name = format!("{family}20200101-000000.txt");
            assert!(keep(&diagnostics, family, &name, "kept").is_some());
        }
        let run = |at| {
            let told = Told::default();
            assert!(told.add(&over(Over::Panicked)));
            told.write(&diagnostics, at).expect("written")
        };
        for at in 0..30 {
            run(FROM + at);
        }
        let of = |family: &str| {
            let names = kept(&disk, &diagnostics).0;
            names.iter().filter(|name| name.starts_with(family)).count()
        };
        assert_eq!((of("crash-"), of("plugins-"), of(FAMILY)), (1, 1, 10));
        // The clock was set back a year: the note of now is older than all by its name, and stays.
        let written = run(FROM - 31_536_000);
        assert!(disk.exists(written.as_str()));
        assert_eq!(of(FAMILY), 10);
    }
}
