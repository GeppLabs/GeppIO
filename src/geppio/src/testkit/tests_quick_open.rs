//! Quick Open's list while a pass over the names takes its time and while the walk of the project
//! goes on ([`crate::quick_open_view`]): the pass runs off the interface's thread, one at a time,
//! for the last question, and the window is drawn for what changes in the list.
//!
//! What the dialog leaves to other threads is held back as it starts ([`hold`]). A walk that goes
//! on is the test's own ([`Walk`]): it lists a project in memory on a thread of its own, and waits
//! before each folder below the project's until the test lets it go. So every step is
//! deterministic.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use geppio_core::document::DocumentError;
use geppio_core::explorer::FileId;
use geppio_core::explorer::listing::{Stat, StatKind};
use geppio_core::host::Expect;
use geppio_core::search::quick_open::{DEBOUNCE_MS, LIMITS, POLL_MS};
use geppio_core::search::scan::{Clock, Entry, EntryKind, Halt, Job, QuickJob, ScanFs};
use geppio_core::search::{SEARCH_LIMITS, SearchLimits};
use geppio_fs::name::ListedName;
use geppui::Announce;
use geppui::testing::ViewTest;
use gpui::{EntityInputHandler as _, Modifiers, MouseButton, TestAppContext};

use super::tests_document_follow::{clean, tab};
use super::tests_explorer::open_project;
use super::tests_rest::assert_at_rest;
use super::tests_said::{busy, drawn, says, so};
use crate::i18n::Msg;
use crate::quick_open_view::inventory::Work;
use crate::said::SAID_AFTER;
use crate::workbench::Workbench;

const DEBOUNCE: Duration = Duration::from_millis(DEBOUNCE_MS);
const POLL: Duration = Duration::from_millis(POLL_MS);

/// The folder of the project in memory.
const ROOT: &str = r"C:\p";

/// The files of the project in memory: one that is listed at once, and one in the folder that the
/// walk waits at.
const FILES: [&str; 2] = ["north.txt", r"z\norm.txt"];

/// What stands for the identity of what is at `path`.
fn identity(path: &str) -> FileId {
    let mixed = |sum: u64, byte: u8| sum.wrapping_mul(31).wrapping_add(byte.into());
    FileId {
        volume: 1,
        index: path.bytes().fold(1, mixed),
        created: 1,
    }
}

/// The identities from `path` up to its volume.
fn chain(path: &str) -> String {
    match path.rsplit_once('\\') {
        Some((above, _)) => format!("{}/{}", identity(path), chain(above)),
        None => identity(path).to_string(),
    }
}

/// The project in memory, with [`FILES`].
struct Disk {
    /// The walk is before a folder.
    waits: Sender<()>,
    /// It may go on.
    goes: Receiver<()>,
    /// The folders it waited at.
    met: Vec<String>,
}

impl ScanFs for Disk {
    type Dir = std::vec::IntoIter<(String, EntryKind)>;

    fn inspect(&mut self, path: &str, _: Expect) -> Result<String, Halt> {
        if path != ROOT && !self.met.iter().any(|met| met == path) {
            self.met.push(path.to_owned());
            // A test that failed waits for nothing and lets everything go.
            let _ = self.waits.send(());
            let _ = self.goes.recv();
        }
        Ok(chain(path))
    }

    fn open_dir(&mut self, path: &str, _: &str) -> Result<Self::Dir, Halt> {
        let mut entries: Vec<(String, EntryKind)> = Vec::new();
        for file in FILES.map(|file| format!(r"{ROOT}\{file}")) {
            let below = file.strip_prefix(path).and_then(|b| b.strip_prefix('\\'));
            let Some(below) = below else { continue };
            let entry = match below.split_once('\\') {
                Some((folder, _)) => (folder.to_owned(), EntryKind::Directory),
                None => (below.to_owned(), EntryKind::File),
            };
            if !entries.contains(&entry) {
                entries.push(entry);
            }
        }
        Ok(entries.into_iter())
    }

    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<Entry, Halt>> {
        let (name, kind) = dir.next()?;
        let name = ListedName::Text(name);
        Some(Ok(Entry { name, kind }))
    }

    fn lstat_entry(&mut self, _: &mut Self::Dir, path: &str) -> Result<Option<Stat>, Halt> {
        let file = FILES.iter().any(|file| path == format!(r"{ROOT}\{file}"));
        Ok(Some(Stat {
            kind: if file {
                StatKind::File
            } else {
                StatKind::Directory
            },
            links: 1,
            identity: identity(path),
        }))
    }
}

/// No walk is ever late by it.
struct Stopped;

impl Clock for Stopped {
    fn elapsed_ms(&self) -> u64 {
        0
    }
}

/// The walk of the project in memory for the open dialog, on a thread of its own.
struct Walk {
    job: Arc<QuickJob>,
    go: Sender<()>,
    thread: JoinHandle<()>,
}

impl Walk {
    /// Begins it: what comes before its first folder is in the inventory.
    fn begin(app: &mut ViewTest<Workbench>) -> Self {
        let job = Arc::new(Job::quick(1, LIMITS, Box::new(Stopped)));
        let (at, waits) = channel();
        let (go, goes) = channel();
        let scan: Arc<QuickJob> = job.clone();
        let thread = std::thread::spawn(move || {
            let mut disk = Disk {
                waits: at,
                goes,
                met: Vec::new(),
            };
            scan.run(&mut disk, Some((ROOT, &chain(ROOT))));
        });
        waits.recv().expect("the walk before a folder");
        app.update(|wb, _, _| wb.quick_open.lists(job.clone()));
        Self { job, go, thread }
    }

    /// Lets it go to its end.
    fn ends(self) {
        drop(self.go);
        self.thread.join().expect("the end of the walk");
    }
}

/// Holds every `work` back as it starts.
fn hold(app: &mut ViewTest<Workbench>, work: Work) {
    app.update(|wb, _, _| wb.quick_open.asked.pause(work));
}

/// Lets the `work` held back run, holding the next ones back too; then settles.
fn let_run(app: &mut ViewTest<Workbench>, work: Work) {
    app.update(|wb, _, _| wb.quick_open.asked.release(work));
}

/// How many passes began.
fn passes(app: &ViewTest<Workbench>) -> usize {
    app.read(|wb, _| wb.quick_open.asked.passes())
}

/// The names in the list on screen.
fn rows(app: &mut ViewTest<Workbench>) -> Vec<String> {
    let shown = app.elements().into_iter();
    let rows = shown.filter(|shown| shown.id.starts_with("quick-open-row-"));
    rows.filter_map(|row| Some(row.name?.to_string())).collect()
}

/// The line under the field says `words`.
fn line(app: &mut ViewTest<Workbench>, words: Msg) -> bool {
    says(app, "quick-open-status") == Some(so(Announce::Quiet, words))
}

const NONE: [&str; 0] = [];

/// The window takes each letter while the pass for the first one is held back, and no other pass
/// begins beside it. The list for the first text never shows, and the last text's does. Then the
/// open dialog waits for nothing more.
#[gpui::test]
fn the_list_is_ranked_apart_from_the_window_and_for_the_last_text(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click("code-quick-open");
    hold(app, Work::Pass);
    // Each of the three texts has a list of its own: of three files, of two and of one.
    for (letters, text) in [("s", "s"), ("r", "sr"), ("c/l", "src/l")] {
        app.type_text(letters);
        app.advance(DEBOUNCE);
        let typed = app.read(|wb, cx| wb.quick_open.field.read(cx).text().to_owned());
        assert_eq!((typed.as_str(), passes(app)), (text, 1));
        assert_eq!(rows(app), NONE);
        assert!(line(app, Msg::QuickOpenSearching));
    }
    // The answer is still to come, however long ago the last key was.
    app.advance(SAID_AFTER);
    assert_eq!(busy(app), ["quick-open"]);
    let_run(app, Work::Pass);
    assert_eq!(
        (rows(app), passes(app)),
        (Vec::new(), 2),
        "the first text's"
    );
    let_run(app, Work::Pass);
    assert_eq!(rows(app), ["src/lib.rs"]);
    assert_eq!(busy(app), [""; 0]);
    // The walk ended: the list is asked for no more, and the open dialog leaves the window at rest.
    app.advance(10 * POLL);
    assert_eq!(passes(app), 2);
    app.fire_timers();
    assert_at_rest(app, &[]);
}

/// The walk has the search's limits but for its time, which is enough for the largest project.
#[gpui::test]
fn the_walk_has_a_time_of_its_own(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click("code-quick-open");
    app.type_text("no");
    app.advance(DEBOUNCE);
    let job = app.read(|wb, _| wb.quick_open.inventory());
    let limits = SearchLimits {
        deadline_ms: 120_000,
        ..SEARCH_LIMITS
    };
    assert_eq!(job.map(|job| job.limits), Some(limits));
}

/// While the walk goes on the list is asked for again a while after each answer, and not before
/// there is one. The window is drawn when the list changes, and only then.
#[gpui::test]
fn the_list_follows_the_walk_and_what_changes_is_drawn(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click("code-quick-open");
    let walk = Walk::begin(app);
    app.type_text("no");
    app.advance(DEBOUNCE);
    assert_eq!(rows(app), ["north.txt"]);
    assert!(line(app, Msg::QuickOpenSearching));
    for begun in 2..5 {
        assert_eq!((drawn(app, POLL), passes(app)), (0, begun));
    }
    hold(app, Work::Pass);
    for _ in 0..5 {
        app.elapse(POLL);
        assert_eq!(passes(app), 5);
    }
    walk.ends();
    let_run(app, Work::Pass);
    assert_eq!(rows(app), ["north.txt", "z/norm.txt"]);
    assert!(!line(app, Msg::QuickOpenSearching));
    app.elapse(10 * POLL);
    assert_eq!(passes(app), 5);
}

/// The end of the walk is drawn too when it adds no name to the list, before the answer is due to be
/// said.
#[gpui::test]
fn the_end_of_the_walk_is_drawn_for_the_same_names(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click("code-quick-open");
    let walk = Walk::begin(app);
    app.type_text("north");
    app.advance(DEBOUNCE);
    assert_eq!(rows(app), ["north.txt"]);
    assert!(line(app, Msg::QuickOpenSearching));
    walk.ends();
    assert!(DEBOUNCE + POLL < SAID_AFTER);
    app.advance(POLL);
    assert_eq!(rows(app), ["north.txt"]);
    assert!(!line(app, Msg::QuickOpenSearching));
}

/// A pass that runs while a file is opened is late: the line goes on saying why the file did not
/// open until the list is asked for again.
#[gpui::test]
fn a_late_list_takes_no_place_of_why_a_file_did_not_open(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click("code-quick-open");
    let walk = Walk::begin(app);
    app.type_text("no");
    app.advance(DEBOUNCE);
    hold(app, Work::Pass);
    app.advance(POLL);
    assert_eq!(passes(app), 2);
    // The disk has no such file.
    app.press("enter");
    assert!(line(app, DocumentError::Stale.message()));
    let_run(app, Work::Pass);
    assert!(line(app, DocumentError::Stale.message()));
    app.advance(POLL);
    assert_eq!(passes(app), 3);
    let_run(app, Work::Pass);
    assert!(line(app, Msg::QuickOpenSearching));
    assert_eq!(rows(app), ["north.txt"]);
    walk.ends();
}

/// What is typed while a file opens has its list once that file did not open.
#[gpui::test]
fn a_text_typed_while_a_file_opens_has_its_list(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click("code-quick-open");
    app.type_text("no");
    app.advance(DEBOUNCE);
    // Which of the two is done first, the walk or the first pass over it, is chance.
    app.advance(POLL);
    assert_eq!(rows(app), ["notes.txt"]);
    std::fs::remove_file(project.join("notes.txt")).expect("another program's deletion");
    hold(app, Work::Open);
    app.press("enter");
    app.press("ctrl-a");
    app.type_text("rea");
    app.advance(DEBOUNCE);
    assert!(line(app, Msg::QuickOpenOpening));
    assert_eq!(rows(app), ["notes.txt"], "the one that it opens from");
    let_run(app, Work::Open);
    app.advance(DEBOUNCE);
    assert_eq!(rows(app), ["README.md"]);
}

/// A dialog that closes stops its walk at once, and what the walk found is dropped off the
/// interface's thread.
#[gpui::test]
fn a_dialog_that_closes_lets_its_walk_go(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click("code-quick-open");
    let walk = Walk::begin(app);
    let job = walk.job.clone();
    let held = || job.quick_page("no").total;
    assert!(job.current());
    hold(app, Work::LetGo);
    app.press("escape");
    assert_eq!((job.current(), held()), (false, 1));
    let_run(app, Work::LetGo);
    assert_eq!(held(), 0);
    walk.ends();
    assert_eq!(held(), 0);
}

/// The walk of a closed dialog that has not returned yet comes first: the next dialog waits for it,
/// asking for nothing, and then has its own.
#[gpui::test]
fn a_dialog_waits_for_the_walk_of_the_one_before(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click("code-quick-open");
    hold(app, Work::Walk);
    app.type_text("r");
    app.advance(DEBOUNCE);
    app.press("escape");
    app.click("code-quick-open");
    app.type_text("no");
    app.advance(DEBOUNCE);
    let begun = passes(app);
    app.advance(10 * POLL);
    assert_eq!((rows(app), passes(app)), (Vec::new(), begun));
    assert!(line(app, Msg::QuickOpenSearching));
    // The first returns, and the one of the open dialog begins; then that one goes to its end.
    let_run(app, Work::Walk);
    assert_eq!((rows(app), passes(app)), (Vec::new(), begun + 1));
    let_run(app, Work::Walk);
    app.advance(POLL);
    assert_eq!(rows(app), ["notes.txt"]);
}

/// A dialog that closes while a pass runs leaves it behind: its list shows in no other, whose own
/// pass begins when that one returns.
#[gpui::test]
fn the_list_of_a_closed_dialog_shows_in_no_other(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click("code-quick-open");
    hold(app, Work::Pass);
    app.type_text("r");
    app.advance(DEBOUNCE);
    app.press("escape");
    assert!(!app.exists("quick-open-status"));
    app.click("code-quick-open");
    app.type_text("no");
    app.advance(DEBOUNCE);
    assert_eq!((rows(app), passes(app)), (Vec::new(), 1));
    let_run(app, Work::Pass);
    assert_eq!((rows(app), passes(app)), (Vec::new(), 2));
    let_run(app, Work::Pass);
    assert_eq!(rows(app), ["notes.txt"]);
}

/// The input method writes `word` at the end of the text, and may still change it.
fn compose(app: &mut ViewTest<Workbench>, word: &str) {
    app.update(|wb, window, cx| {
        let field = wb.quick_open.field.clone();
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, word, None, window, cx);
        });
    });
}

/// The dialog with a result for a text whose next word is being composed, and the button down on
/// that result for longer than a new list takes.
fn press_while_composing(app: &mut ViewTest<Workbench>, text: &str, word: &str) {
    app.click("code-quick-open");
    app.type_text(text);
    app.advance(DEBOUNCE);
    // Which of the two is done first, the walk or the first pass over it, is chance.
    app.advance(POLL);
    let listed = rows(app);
    assert!(!listed.is_empty());
    compose(app, word);
    let row = app.bounds("quick-open-row-0").center();
    let (left, none) = (MouseButton::Left, Modifiers::none());
    app.cx().simulate_mouse_down(row, left, none);
    app.settle();
    let all = format!("{text}{word}");
    assert!(app.read(|wb, cx| wb.quick_open.field.read(cx).text() == all));
    app.advance(DEBOUNCE);
    app.advance(POLL);
    assert_eq!(rows(app), listed);
}

/// The press takes the focus from the field, which tells the word then. The result that was pressed
/// opens, and not one of a list for the word.
#[gpui::test]
fn a_press_on_a_result_opens_it_while_a_word_is_composed(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    press_while_composing(app, "no", "k");
    let row = app.bounds("quick-open-row-0").center();
    app.cx()
        .simulate_mouse_up(row, MouseButton::Left, Modifiers::none());
    app.settle();
    assert!(!app.exists("quick-open-status"), "the dialog closed");
    assert_eq!(tab(app, "notes.txt"), clean("alpha\n"));
}

/// The button goes up elsewhere, or where the window does not hear it and the person goes back to
/// the field: nothing opens, and the list is for all that the field says.
#[gpui::test]
fn a_press_that_opens_nothing_gives_the_word_its_list(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    for heard in [true, false] {
        press_while_composing(app, "r", "ea");
        if heard {
            let away = app.bounds("quick-open-status").center();
            app.cx()
                .simulate_mouse_up(away, MouseButton::Left, Modifiers::none());
            app.settle();
        } else {
            app.press("up");
        }
        assert_eq!(rows(app), NONE, "heard: {heard}");
        app.advance(DEBOUNCE);
        assert_eq!(rows(app), ["README.md"], "heard: {heard}");
        app.press("escape");
        assert!(!app.exists("quick-open-status"));
    }
}
