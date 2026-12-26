//! Crash report: when the application panics it writes a local diagnostic file and tells the
//! user once, instead of vanishing.
//!
//! The report holds the version, the time, the thread, the panic message, its source location
//! and a backtrace. It holds no file contents. It is written to the data folder's
//! diagnostics folder ([`geppio_fs::ProfileFolder::Diagnostics`]), which keeps at most [`KEEP`]
//! reports.
//!
//! A panic on a thread of the plugins ([`THREADS`]), or in work done for one elsewhere
//! ([`contained`]), is contained there and the application goes on ([`Effect`]). It shows no
//! message, and its report is of another family ([`Report::plugins`]): it pushes out none of the
//! application's, says nothing that was put together as the plugins ran, and is written for the
//! first panic of each place in the code, at most [`PLACES`] in a run.
use std::{
    backtrace::Backtrace,
    cell::Cell,
    fmt::Write as _,
    panic::{AssertUnwindSafe, Location, catch_unwind},
    sync::atomic::{AtomicBool, Ordering},
    sync::{Mutex, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

use geppio_fs::{AbsPath, Diagnostics, Disk, FileName, Kind, ListedName, Profile};

use crate::i18n::{self, Msg};
use crate::plugins_start::THREADS;

/// Reports kept of each family; older ones are removed when a new one is written.
const KEEP: usize = 10;

/// The most reports of the plugins' threads in a run.
const PLACES: usize = 4;

const TITLE: &str = "GeppIO";

/// Only the first panic of a run shows a message; every panic writes its report, but for those
/// of the plugins' threads ([`Effect`]).
static SHOWN: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Whether what this thread does now is [`contained`].
    static CONTAINED: Cell<bool> = const { Cell::new(false) };
}

/// A place in the code: its file and its line.
type Place = (String, u32);

/// The places where a panic of the plugins' threads wrote its report in this run.
static PLUGIN_PLACES: Mutex<Vec<Place>> = Mutex::new(Vec::new());

/// What a panic does besides ending what it interrupts, by whose work it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Effect {
    /// The application is in an unknown state: the queued writes are flushed, a report is
    /// written, and the first of a run tells the user.
    ReportAndMessage,
    /// The first at its place in work of the plugins, where it is contained: a report, this one of
    /// them in the run, from 1. The user is told what became of the plugins by the interface, and
    /// the application's one message is not spent.
    Report(usize),
    /// Another one there: nothing. A plugin that provokes one after another writes no file each
    /// time, and one of the host itself that comes after still leaves its trace, while fewer than
    /// [`PLACES`] places wrote one.
    Nothing,
}

/// Does `work` for a plugin on a thread that is not the plugins' own. A panic of it ends the work
/// alone, and does what one on their threads does; `None` then.
pub(crate) fn contained<T>(work: impl FnOnce() -> T) -> Option<T> {
    let before = CONTAINED.replace(true);
    let done = catch_unwind(AssertUnwindSafe(work));
    CONTAINED.set(before);
    done.ok()
}

/// What a panic on `thread`, this one, at `place` does; `places` remembers those of the plugins'
/// work.
fn effect(thread: Option<&str>, place: Option<Place>, places: &Mutex<Vec<Place>>) -> Effect {
    if !(CONTAINED.get() || thread.is_some_and(|name| THREADS.contains(&name))) {
        return Effect::ReportAndMessage;
    }
    let place = place.unwrap_or_default();
    let mut places = places.lock().unwrap_or_else(PoisonError::into_inner);
    if places.len() >= PLACES || places.contains(&place) {
        return Effect::Nothing;
    }
    places.push(place);
    Effect::Report(places.len())
}

fn place(location: &Location<'_>) -> Place {
    (location.file().to_owned(), location.line())
}

/// Installs the panic hook. `profile` is the data folder in use, when there is one, and
/// `writer` the writer of its files. `first` is what cannot wait for a report: it is done before
/// all else, on the thread that failed.
///
/// Before the report is written, what the writer has queued is flushed, waiting at most
/// [`crate::writes::CRASH_BOUND`]; when the failure is on the writer's own thread, the writer's
/// queue is locked at the moment (the failing thread may hold it) or the wait runs out, the
/// flush is skipped and the report says so. The report itself is written from the failing
/// thread, through the diagnostics folder's handle ([`Profile::diagnostics`]), the one write
/// allowed off the writer's thread: the writer may be the thread that failed.
pub fn install(
    first: impl Fn() + Send + Sync + 'static,
    profile: Option<Profile>,
    writer: Option<geppio_fs::Writer>,
) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        first();
        let thread = std::thread::current();
        let effect = effect(thread.name(), info.location().map(place), &PLUGIN_PLACES);
        if effect == Effect::Nothing {
            previous(info);
            return;
        }
        let plugins = match effect {
            Effect::Report(number) => Some(number),
            _ => None,
        };
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        let writes = writer.as_ref().map(|writer| {
            if plugins.is_some() {
                return Writes::GoesOn;
            }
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
            thread: thread.name().map(str::to_owned),
            message: if plugins.is_some() {
                fixed_text(info.payload())
            } else {
                payload_text(info.payload())
            },
            location,
            writes,
            plugins,
            backtrace: Backtrace::force_capture().to_string(),
        };
        let saved = profile
            .as_ref()
            .and_then(|profile| write(&profile.diagnostics(), &report));
        if effect == Effect::ReportAndMessage && !SHOWN.swap(true, Ordering::SeqCst) {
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
    /// Which one of the plugins' threads it is in this run; `None` for the application's own.
    plugins: Option<usize>,
    backtrace: String,
}

/// How the names of the application's reports begin.
const APPLICATION: &str = "crash-";
/// How those of the plugins' threads do.
const PLUGINS: &str = "plugins-";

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
    /// The failure is on a thread of the plugins: the application goes on, and so does the writer.
    GoesOn,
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
            Writes::GoesOn => "not flushed (the application goes on)".to_owned(),
        }
    }
}

impl Report {
    /// How the names of its family begin.
    fn family(&self) -> &'static str {
        if self.plugins.is_some() {
            PLUGINS
        } else {
            APPLICATION
        }
    }

    /// Its file's name. Two of the plugins' threads may come in one second, the second the one that
    /// ends it, and none refuses the other.
    fn name(&self) -> String {
        let number = self.plugins.map(|number| format!("-{number}"));
        let (family, time) = (self.family(), timestamp(self.seconds, false));
        format!("{family}{time}{}.txt", number.unwrap_or_default())
    }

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

/// The message of a panic when it is text of the code itself, and what stands for it when it was
/// put together as the code ran: on a thread of the plugins that may hold words of a plugin, or
/// what the person typed in one.
fn fixed_text(payload: &(dyn std::any::Any + Send)) -> String {
    let fixed = payload.downcast_ref::<&'static str>().copied();
    fixed.unwrap_or(LEFT_OUT).to_owned()
}

/// See [`fixed_text`].
const LEFT_OUT: &str = "left out: it was not a fixed text";

/// The time of day, in seconds since the Unix epoch.
pub(crate) fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn write<D: Disk>(diagnostics: &Diagnostics<D>, report: &Report) -> Option<AbsPath> {
    keep(diagnostics, report.family(), &report.name(), &report.text())
}

/// Writes `text` as the new file `name` of `family` into the diagnostics folder (created when
/// missing) and trims the family; where it went. `None` when the folder or the file cannot be
/// written.
pub(crate) fn keep<D: Disk>(
    diagnostics: &Diagnostics<D>,
    family: &str,
    name: &str,
    text: &str,
) -> Option<AbsPath> {
    let name = FileName::new(name).ok()?;
    diagnostics.create(&name, text.as_bytes()).ok()?;
    trim(diagnostics, family, &name);
    diagnostics
        .path()
        .and_then(|folder| folder.join(&name))
        .ok()
}

/// Removes the oldest reports of `family` beyond [`KEEP`], each only while it is the file listed.
/// The names sort by time; `newest`, the one just written, stays whatever its name says, since the
/// clock may have been set back.
fn trim<D: Disk>(diagnostics: &Diagnostics<D>, family: &str, newest: &FileName) {
    let mut reports: Vec<FileName> = Vec::new();
    let _ = diagnostics.list(&mut |entry| {
        if let Ok(entry) = entry
            && entry.kind == Kind::File
            && let ListedName::Text(name) = entry.name
            && is_report(&name, family)
            && let Ok(name) = FileName::new(&name)
            && name != *newest
        {
            reports.push(name);
        }
        true
    });
    reports.sort();
    let excess = (reports.len() + 1).saturating_sub(KEEP);
    for name in reports.into_iter().take(excess) {
        if let Ok(Some(entry)) = diagnostics.entry(&name) {
            let _ = diagnostics.remove(&name, &entry.witness);
        }
    }
}

fn is_report(name: &str, family: &str) -> bool {
    name.starts_with(family) && name.ends_with(".txt")
}

/// `seconds` since the Unix epoch as UTC: `2026-12-04 18:30:05` when `readable`, else the
/// file-name form `20261204-183005`.
pub(crate) fn timestamp(seconds: u64, readable: bool) -> String {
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

#[cfg(all(test, windows))]
mod stack_tests;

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
            plugins: None,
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
            (Writes::GoesOn, "not flushed (the application goes on)"),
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

    fn at(file: &str, line: u32) -> Option<Place> {
        Some((file.to_owned(), line))
    }

    #[test]
    fn a_panic_on_the_plugins_thread_shows_no_crash_message() {
        let places = Mutex::default();
        for line in 0..2 * PLACES as u32 {
            for thread in THREADS {
                let effect = effect(Some(thread), at("engine.rs", line), &places);
                assert_ne!(effect, Effect::ReportAndMessage);
            }
        }
        // Any other thread's does, also after one there.
        for thread in [None, Some("main"), Some(geppio_fs::writer::THREAD)] {
            let effect = effect(thread, at("engine.rs", 1), &places);
            assert_eq!(effect, Effect::ReportAndMessage);
        }
    }

    /// Work for a plugin on any other thread is the plugins' own as long as it goes on, and no
    /// longer: a panic ends it alone.
    #[test]
    fn a_panic_of_contained_work_is_one_of_the_plugins() {
        let places = Mutex::default();
        let does = |line| effect(Some("main"), at("prepared.rs", line), &places);
        assert_eq!(contained(|| does(1)), Some(Effect::Report(1)));
        assert_eq!(does(2), Effect::ReportAndMessage);
        let failed = contained::<()>(|| std::panic::panic_any("a known defect"));
        assert_eq!(failed, None);
        assert_eq!(does(3), Effect::ReportAndMessage);
    }

    /// One of a plugin, contained as often as it likes, does not keep the one of the host, which
    /// ends them all, from leaving its trace, unless as many places as may wrote theirs before.
    #[test]
    fn the_first_panic_of_each_place_writes_a_report() {
        let places = Mutex::default();
        let does = |thread, place| effect(Some(thread), place, &places);
        let [plugins, ticker] = THREADS;
        let first = does("main", at("engine.rs", 1));
        assert_eq!(first, Effect::ReportAndMessage, "and it does not count");
        assert_eq!(does(plugins, at("engine.rs", 1)), Effect::Report(1));
        for _ in 0..100 {
            assert_eq!(does(plugins, at("engine.rs", 1)), Effect::Nothing);
        }
        assert_eq!(does(plugins, at("host.rs", 1)), Effect::Report(2));
        assert_eq!(does(ticker, at("engine.rs", 2)), Effect::Report(3));
        assert_eq!(does(plugins, None), Effect::Report(4));
        // As many as may be in a run.
        assert_eq!(does(plugins, at("engine.rs", 3)), Effect::Nothing);
    }

    #[test]
    fn payloads_of_either_string_kind_are_read() {
        assert_eq!(payload_text(&"static"), "static");
        assert_eq!(payload_text(&String::from("owned")), "owned");
        assert_eq!(payload_text(&42_u8), "unknown panic payload");
    }

    /// What a panic of the plugins' thread says is told only when the code says it whatever ran.
    #[test]
    fn no_text_put_together_on_the_plugins_thread_is_told() {
        let typed = "typed\nLocation: elsewhere".to_owned();
        let made = std::panic::catch_unwind(|| std::panic::panic_any(format!("no {typed}")));
        assert_eq!(fixed_text(&*made.unwrap_err()), LEFT_OUT);
        let known = std::panic::catch_unwind(|| std::panic::panic_any("a known defect"));
        assert_eq!(fixed_text(&*known.unwrap_err()), "a known defect");
        assert_eq!(fixed_text(&42_u8), LEFT_OUT);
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

    /// Neither family counts the other's, and two of the plugins' thread in one second are two.
    #[test]
    fn the_reports_of_the_plugins_thread_push_out_none_of_the_applications() {
        let (disk, profile) = crate::testkit::memory_profile("crash");
        let diagnostics = profile.diagnostics();
        let from = 1_796_409_005;
        assert!(write(&diagnostics, &report(from)).is_some());
        for run in 0..KEEP as u64 {
            for number in 1..=2 {
                let contained = Report {
                    plugins: Some(number),
                    ..report(from + run)
                };
                assert!(write(&diagnostics, &contained).is_some());
            }
        }
        let names = disk.names(diagnostics.path().unwrap().as_str());
        let (plugins, own): (Vec<_>, Vec<_>) =
            names.iter().partition(|name| name.starts_with(PLUGINS));
        assert_eq!(own, ["crash-20261204-183005.txt"]);
        assert_eq!(plugins.len(), KEEP);
        assert_eq!(plugins[0], "plugins-20261204-183010-1.txt");
        assert_eq!(plugins[1], "plugins-20261204-183010-2.txt");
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
