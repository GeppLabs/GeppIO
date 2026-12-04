//! Crash report: when the application panics it writes a local diagnostic file and tells the
//! user once, instead of vanishing.
//!
//! The report holds the version, the time, the thread, the panic message, its source location
//! and a backtrace. It holds no file contents. It is written to `diagnostics/` inside the
//! profile, which keeps at most [`KEEP`] reports.
use std::{
    backtrace::Backtrace,
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{i18n, platform};

/// The folder of the reports, inside the profile.
const FOLDER: &str = "diagnostics";
/// Reports kept; older ones are removed when a new one is written.
const KEEP: usize = 10;

const TITLE: &str = "GeppIO";
const UNEXPECTED: &str = "O GeppIO encontrou um erro inesperado.";
const SAVED: &str = "Um registro do erro foi salvo em:\n{0}\n\nSe o aplicativo parar de responder, feche e abra de novo.";
const NOT_SAVED: &str = "Não foi possível salvar um registro do erro. Se o aplicativo parar de responder, feche e abra de novo.";
const NO_WINDOW: &str = "Não foi possível abrir a janela do GeppIO.";
const NO_WINDOW_HELP: &str =
    "Feche outros programas ou reinicie o computador e tente de novo.\n\nDetalhe: {0}";
const OK: &str = "OK";

/// Only the first panic of a run shows a message; every panic writes its report.
static SHOWN: AtomicBool = AtomicBool::new(false);

/// Installs the panic hook. `profile` is the data folder in use, when there is one.
pub fn install(profile: Option<PathBuf>) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        let report = Report {
            version: env!("CARGO_PKG_VERSION"),
            seconds: now_seconds(),
            thread: std::thread::current().name().map(str::to_owned),
            message: payload_text(info.payload()),
            location,
            backtrace: Backtrace::force_capture().to_string(),
        };
        let saved = profile.as_deref().and_then(|dir| write(dir, &report));
        if !SHOWN.swap(true, Ordering::SeqCst) {
            let tr = i18n::current();
            let content = match &saved {
                Some(path) => tr.f(SAVED, &[&path.display().to_string()]),
                None => tr.t(NOT_SAVED),
            };
            notify(&tr.t(UNEXPECTED), &content);
        }
        previous(info);
    }));
}

/// Tells the user that the main window could not be opened.
pub fn window_failed(detail: &str) {
    let tr = i18n::current();
    notify(&tr.t(NO_WINDOW), &tr.f(NO_WINDOW_HELP, &[detail]));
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
    let ok = i18n::current().t(OK).to_string();
    let shown = std::thread::Builder::new()
        .name("crash-message".to_owned())
        .spawn(move || {
            platform::choose(None, TITLE, &instruction, &content, &[&ok], 0, true);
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
    backtrace: String,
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

/// Writes the report into `<profile>/diagnostics/` and trims the folder. `None` when the
/// folder or the file cannot be written.
fn write(profile: &Path, report: &Report) -> Option<PathBuf> {
    let folder = profile.join(FOLDER);
    std::fs::create_dir_all(&folder).ok()?;
    let path = folder.join(format!("crash-{}.txt", timestamp(report.seconds, false)));
    std::fs::write(&path, report.text()).ok()?;
    trim(&folder);
    Some(path)
}

/// Removes the oldest reports beyond [`KEEP`]. The names sort by time.
fn trim(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut reports: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_report(path))
        .collect();
    reports.sort();
    let excess = reports.len().saturating_sub(KEEP);
    for path in reports.into_iter().take(excess) {
        let _ = std::fs::remove_file(path);
    }
}

fn is_report(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("crash-") && name.ends_with(".txt"))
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

    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("geppio-test-crash-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn report(seconds: u64) -> Report {
        Report {
            version: "0.0.0",
            seconds,
            thread: Some("main".to_owned()),
            message: "index out of bounds".to_owned(),
            location: Some("src/x.rs:1:2".to_owned()),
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
    }

    #[test]
    fn payloads_of_either_string_kind_are_read() {
        assert_eq!(payload_text(&"static"), "static");
        assert_eq!(payload_text(&String::from("owned")), "owned");
        assert_eq!(payload_text(&42_u8), "unknown panic payload");
    }

    #[test]
    fn reports_land_in_the_diagnostics_folder_and_old_ones_are_trimmed() {
        let profile = scratch("trim");
        let unrelated = profile.join(FOLDER).join("notes.txt");
        for index in 0..(KEEP as u64 + 3) {
            let path = write(&profile, &report(1_796_409_005 + index)).unwrap();
            assert_eq!(path.parent(), Some(profile.join(FOLDER).as_path()));
            if index == 0 {
                std::fs::write(&unrelated, "kept").unwrap();
            }
        }
        let mut names: Vec<String> = std::fs::read_dir(profile.join(FOLDER))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names.len(), KEEP + 1, "ten reports and the unrelated file");
        assert_eq!(
            names[0], "crash-20261204-183008.txt",
            "the three oldest left"
        );
        assert!(unrelated.exists(), "only reports are trimmed");
        std::fs::remove_dir_all(&profile).unwrap();
    }

    #[test]
    fn an_unwritable_profile_gives_no_path() {
        let profile = scratch("blocked");
        // A file where the folder should be: the folder cannot be created.
        std::fs::write(profile.join(FOLDER), "x").unwrap();
        assert_eq!(write(&profile, &report(1)), None);
        std::fs::remove_dir_all(&profile).unwrap();
    }
}
