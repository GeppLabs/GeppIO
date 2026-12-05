//! Crash report: when the application panics it writes a local diagnostic file and tells the
//! user once, instead of vanishing.
//!
//! The report holds the version, the time, the thread, the panic message, its source location
//! and a backtrace. It holds no file contents. It is written to the data folder's
//! diagnostics folder ([`geppio_fs::ProfileFolder::Diagnostics`]), which keeps at most [`KEEP`]
//! reports.
use std::{
    backtrace::Backtrace,
    fmt::Write as _,
    sync::atomic::{AtomicBool, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use geppio_fs::{AbsPath, Diagnostics, Disk, FileName, Kind, ListedName, Profile};

use crate::i18n::{self, Msg};

/// Reports kept; older ones are removed when a new one is written.
const KEEP: usize = 10;

const TITLE: &str = "GeppIO";

/// Only the first panic of a run shows a message; every panic writes its report.
static SHOWN: AtomicBool = AtomicBool::new(false);

/// Installs the panic hook. `profile` is the data folder in use, when there is one, and
/// `writer` the writer of its files.
///
/// Before the report is written, what the writer has queued is flushed, waiting at most
/// [`crate::writes::CRASH_BOUND`]; when the failure is on the writer's own thread, the writer's
/// queue is locked at the moment (the failing thread may hold it) or the wait runs out, the
/// flush is skipped and the report says so. The report itself is written from the failing
/// thread, through the diagnostics folder's handle ([`Profile::diagnostics`]), the one write
/// allowed off the writer's thread: the writer may be the thread that failed.
pub fn install(profile: Option<Profile>, writer: Option<geppio_fs::Writer>) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        let writes = writer.as_ref().map(|writer| {
            if writer.on_writer_thread() {
                return Writes::OnWriter;
            }
            match writer.try_flush(crate::writes::CRASH_BOUND) {
                None => Writes::Busy,
                Some(flushed) if flushed.complete => Writes::Flushed,
                Some(_) => Writes::TimedOut,
            }
        });
        let report = Report {
            version: env!("CARGO_PKG_VERSION"),
            seconds: now_seconds(),
            thread: std::thread::current().name().map(str::to_owned),
            message: payload_text(info.payload()),
            location,
            writes,
            backtrace: Backtrace::force_capture().to_string(),
        };
        let saved = profile
            .as_ref()
            .and_then(|profile| write(&profile.diagnostics(), &report));
        if !SHOWN.swap(true, Ordering::SeqCst) {
            let tr = i18n::current();
            let content = match &saved {
                Some(path) => tr.f(Msg::CrashReportSaved, &[path.as_str()]),
                None => tr.t(Msg::CrashReportNotSaved),
            };
            notify(&tr.t(Msg::CrashUnexpectedError), &content);
        }
        previous(info);
    }));
}

/// Tells the user that the main window could not be opened.
pub fn window_failed(detail: &str) {
    let tr = i18n::current();
    notify(
        &tr.t(Msg::CrashWindowFailed),
        &tr.f(Msg::CrashWindowFailedHelp, &[detail]),
    );
}

/// The `GEPPIO_TEST_CRASH` hook: a background thread panics shortly after the window opens.
pub fn test_panic() {
    let spawned = std::thread::Builder::new()
        .name("crash-test".to_owned())
        .spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            #[expect(clippy::panic, reason = "the test hook exists to panic")]
            {
                panic!("crash requested by the test hook");
            }
        });
    drop(spawned);
}

/// A blocking message on a thread of its own, so the caller's thread dispatches no window
/// message while the application is in an unknown state.
fn notify(instruction: &str, content: &str) {
    let (instruction, content) = (instruction.to_owned(), content.to_owned());
    let ok = i18n::current().t(Msg::CommonOk).to_string();
    let shown = std::thread::Builder::new()
        .name("crash-message".to_owned())
        .spawn(move || {
            geppio_platform::choose(None, TITLE, &instruction, &content, &[&ok], 0, true);
        });
    if let Ok(handle) = shown {
        let _ = handle.join();
    }
}

struct Report {
    version: &'static str,
    seconds: u64,
    thread: Option<String>,
    message: String,
    location: Option<String>,
    /// What became of the writes queued when it failed (`None`: no data folder).
    writes: Option<Writes>,
    backtrace: String,
}

/// What became of the queued writes before the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Writes {
    Flushed,
    /// The failure is on the writer's thread, which cannot wait for itself.
    OnWriter,
    /// The writer's queue was locked at the moment, maybe by the failing thread.
    Busy,
    /// They were not all done within the bound.
    TimedOut,
}

impl Writes {
    fn text(self) -> String {
        match self {
            Writes::Flushed => "flushed".to_owned(),
            Writes::OnWriter => "not flushed (the failure is on the writer's thread)".to_owned(),
            Writes::Busy => "not flushed (the writer was busy)".to_owned(),
            Writes::TimedOut => format!(
                "not flushed (not done within {} s)",
                crate::writes::CRASH_BOUND.as_secs()
            ),
        }
    }
}

impl Report {
    fn text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "GeppIO {}", self.version);
        let _ = writeln!(out, "Time (UTC): {}", timestamp(self.seconds, true));
        let _ = writeln!(
            out,
            "Thread: {}",
            self.thread.as_deref().unwrap_or("unnamed")
        );
        let _ = writeln!(out, "Message: {}", self.message);
        let _ = writeln!(
            out,
            "Location: {}",
            self.location.as_deref().unwrap_or("unknown")
        );
        if let Some(writes) = self.writes {
            let _ = writeln!(out, "Queued writes: {}", writes.text());
        }
        let _ = writeln!(out, "\nBacktrace:\n{}", self.backtrace);
        out
    }
}

fn payload_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "unknown panic payload".to_owned()
    }
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Writes the report into the diagnostics folder (created when missing) and trims it; where
/// it went. `None` when the folder or the file cannot be written.
fn write<D: Disk>(diagnostics: &Diagnostics<D>, report: &Report) -> Option<AbsPath> {
    let name = FileName::new(&format!("crash-{}.txt", timestamp(report.seconds, false))).ok()?;
    diagnostics.create(&name, report.text().as_bytes()).ok()?;
    trim(diagnostics);
    diagnostics
        .path()
        .and_then(|folder| folder.join(&name))
        .ok()
}

/// Removes the oldest reports beyond [`KEEP`], each only while it is the file listed. The
/// names sort by time.
fn trim<D: Disk>(diagnostics: &Diagnostics<D>) {
    let mut reports: Vec<FileName> = Vec::new();
    let _ = diagnostics.list(&mut |entry| {
        if let Ok(entry) = entry
            && entry.kind == Kind::File
            && let ListedName::Text(name) = entry.name
            && is_report(&name)
            && let Ok(name) = FileName::new(&name)
        {
            reports.push(name);
        }
        true
    });
    reports.sort();
    let excess = reports.len().saturating_sub(KEEP);
    for name in reports.into_iter().take(excess) {
        if let Ok(Some(entry)) = diagnostics.entry(&name) {
            let _ = diagnostics.remove(&name, &entry.witness);
        }
    }
}

fn is_report(name: &str) -> bool {
    name.starts_with("crash-") && name.ends_with(".txt")
}

/// `seconds` since the Unix epoch as UTC: `2026-12-04 18:30:05` when `readable`, else the
/// file-name form `20261204-183005`.
fn timestamp(seconds: u64, readable: bool) -> String {
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let (hour, minute, second) = (rest / 3600, rest % 3600 / 60, rest % 60);
    let (year, month, day) = civil_from_days(days);
    if readable {
        format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
    } else {
        format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}")
    }
}

/// The Gregorian date of a day count since 1970-01-01.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(seconds: u64) -> Report {
        Report {
            version: "0.0.0",
            seconds,
            thread: Some("main".to_owned()),
            message: "index out of bounds".to_owned(),
            location: Some("src/x.rs:1:2".to_owned()),
            writes: None,
            backtrace: "0: frame".to_owned(),
        }
    }

    #[test]
    fn dates_follow_the_gregorian_calendar() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(59), (1970, 3, 1));
        // 2000-02-29 and the day after: a leap day in a century year divisible by 400.
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(11_017), (2000, 3, 1));
        assert_eq!(civil_from_days(20_791), (2026, 12, 4));
        assert_eq!(timestamp(1_796_409_005, true), "2026-12-04 18:30:05");
        assert_eq!(timestamp(1_796_409_005, false), "20261204-183005");
    }

    #[test]
    fn a_report_states_what_happened_and_nothing_else() {
        let text = report(1_796_409_005).text();
        assert_eq!(
            text,
            "GeppIO 0.0.0\nTime (UTC): 2026-12-04 18:30:05\nThread: main\n\
             Message: index out of bounds\nLocation: src/x.rs:1:2\n\nBacktrace:\n0: frame\n"
        );
        // With a data folder, what became of the queued writes.
        for (writes, line) in [
            (Writes::Flushed, "flushed"),
            (
                Writes::OnWriter,
                "not flushed (the failure is on the writer's thread)",
            ),
            (Writes::Busy, "not flushed (the writer was busy)"),
            (Writes::TimedOut, "not flushed (not done within 2 s)"),
        ] {
            let text = Report {
                writes: Some(writes),
                ..report(1_796_409_005)
            }
            .text();
            assert!(
                text.contains(&format!(
                    "Location: src/x.rs:1:2\nQueued writes: {line}\n\n"
                )),
                "{text}"
            );
        }
    }

    #[test]
    fn payloads_of_either_string_kind_are_read() {
        assert_eq!(payload_text(&"static"), "static");
        assert_eq!(payload_text(&String::from("owned")), "owned");
        assert_eq!(payload_text(&42_u8), "unknown panic payload");
    }

    #[test]
    fn reports_land_in_the_diagnostics_folder_and_old_ones_are_trimmed() {
        let (disk, profile) = crate::testkit::memory_profile("crash");
        let diagnostics = profile.diagnostics();
        let folder = diagnostics.path().unwrap();
        let unrelated = format!(r"{folder}\notes.txt");
        for index in 0..(KEEP as u64 + 3) {
            let path = write(&diagnostics, &report(1_796_409_005 + index)).unwrap();
            assert_eq!(path.parent().as_ref(), Some(&folder));
            if index == 0 {
                disk.add_file(&unrelated, b"kept").unwrap();
            }
        }
        let names = disk.names(folder.as_str());
        assert_eq!(names.len(), KEEP + 1, "ten reports and the unrelated file");
        assert_eq!(
            names[0], "crash-20261204-183008.txt",
            "the three oldest left"
        );
        assert!(disk.exists(&unrelated), "only reports are trimmed");
    }

    #[test]
    fn an_unwritable_profile_gives_no_path() {
        let (disk, profile) = crate::testkit::memory_profile("crash");
        // A file where the folder should be: the folder cannot be created.
        let diagnostics = profile.diagnostics();
        let folder = diagnostics.path().unwrap();
        disk.add_file(folder.as_str(), b"x").unwrap();
        assert_eq!(write(&diagnostics, &report(1)), None);
    }
}
