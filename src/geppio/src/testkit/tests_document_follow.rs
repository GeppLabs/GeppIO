//! The open documents follow their files: what a tab shows when another program changes,
//! replaces, deletes or brings back its file, and how often the disk is asked. No watch runs
//! here, since the test platform refuses wake-ups from another thread: a test says itself what
//! the watch reports ([`reports`]), and [`crate::disk_watch`]'s own tests follow real folders.
//! The order of a change and of what the person does is in `tests_document_follow_orders`.
//!
//! Two different texts of one test have different lengths, unless the test is about that: the
//! system may give two writes made within one step of its clock the same time.
use std::path::Path;
use std::time::Duration;

use geppio_core::document::DocumentError;
use geppio_core::document::follow::{APART, AT_MOST, SETTLE, SHARE};
use geppio_core::document::groups::Side;
use geppio_core::document::registry::DocumentId;
use geppio_core::document::status::DocumentState;
use geppio_platform::watch::{Reach, What};
use geppui::Announce;
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::tests_explorer::{open_project, row_of};
use super::tests_explorer_follow as tree;
use super::tests_explorer_saved::{
    change_and_save, close_tab, current, rename_to, replace_in_project, replace_outside, save_as,
};
use super::tests_rest::{MEMORY_TICK, assert_at_rest};
use super::tests_said::{Voice, so};
use super::{Profile, run_command};
use crate::i18n::Msg;
use crate::said::Notice;
use crate::workbench::Workbench;

/// The quiet a file needs before it is looked at.
pub(super) const QUIET: Duration = Duration::from_millis(SETTLE);
/// Long enough after a read of the file for the next one.
pub(super) const NEXT: Duration = Duration::from_millis(APART);

/// One round of the project's memory, which looks at the open documents.
const TICK: Duration = MEMORY_TICK[1];

/// What a tab holds, and what it says of its file.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Tab {
    text: String,
    changed: bool,
    says: Option<DocumentError>,
}

/// A tab whose text is the file's.
pub(super) fn clean(text: &str) -> Tab {
    Tab {
        text: text.to_owned(),
        changed: false,
        says: None,
    }
}

/// A tab with a change of its own.
pub(super) fn changed(text: &str) -> Tab {
    Tab {
        changed: true,
        ..clean(text)
    }
}

impl Tab {
    /// What it says of its file.
    pub(super) fn says(&self) -> Option<DocumentError> {
        self.says
    }

    /// The same, and it says `error` of its file.
    pub(super) fn saying(self, error: DocumentError) -> Tab {
        Tab {
            says: Some(error),
            ..self
        }
    }
}

/// The tab named `name`; every editor that shows it has its text.
pub(super) fn tab(app: &ViewTest<Workbench>, name: &str) -> Tab {
    app.read(|wb, cx| {
        let documents = &wb.documents;
        let open = documents.registry.documents();
        let document = open.iter().find(|document| document.name == name);
        let document = document.expect("an open tab");
        for view in Side::BOTH.map(|side| documents.view(document.id, side)) {
            let same = view.is_none_or(|view| *view.read(cx).text() == *document.draft);
            assert!(same, "an editor shows the tab's text");
        }
        Tab {
            text: document.draft.clone(),
            changed: document.dirty(),
            says: document.code,
        }
    })
}

/// The feedback line's notice.
pub(super) fn notice(app: &ViewTest<Workbench>) -> Option<Msg> {
    app.read(|wb, _| wb.documents.notice.as_ref().map(Notice::msg))
}

/// What the feedback line says.
pub(super) fn feedback(app: &ViewTest<Workbench>) -> Msg {
    app.read(|wb, _| wb.document_feedback().msg())
}

/// How many files were looked at and how many were read until now.
pub(super) fn work(app: &ViewTest<Workbench>) -> (usize, usize) {
    app.read(|wb, _| {
        let tests = &wb.documents.follow.tests;
        (tests.looks, tests.reads)
    })
}

/// Every watch opens, and what its start asks for is over.
pub(super) fn watched(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, _| {
        let watches = wb.disk.watches();
        assert!(!watches.is_empty(), "the project or a file is followed");
        watches.iter().for_each(|watch| watch.opens());
    });
    app.advance(QUIET);
}

/// Opens the project's file `name` from the tree; its watch is open.
pub(super) fn follow(app: &mut ViewTest<Workbench>, name: &str) {
    app.click(&row_of(app, name));
    watched(app);
}

/// The project's watch reports `changes`; with no project open, a file's own folder's does.
pub(super) fn reports(app: &mut ViewTest<Workbench>, changes: &[(What, &str)]) {
    app.update(|wb, _, _| {
        let watch = wb.project_watch().or(wb.disk.watches().first());
        watch.expect("a folder is followed").hears(changes);
    });
}

/// Another program writes `text` in the project's file `name`, in place, and the watch
/// reports it.
pub(super) fn writes(app: &mut ViewTest<Workbench>, project: &Path, name: &str, text: &str) {
    std::fs::write(project.join(name), text).expect("another program's change");
    reports(app, &[(What::Modified, name)]);
}

/// Another program deletes the project's file `name`, and the watch reports it.
pub(super) fn deletes(app: &mut ViewTest<Workbench>, project: &Path, name: &str) {
    std::fs::remove_file(project.join(name)).expect("another program's deletion");
    reports(app, &[(What::Removed, name)]);
}

/// Puts the carets of the active document after `at` characters, in each group that shows it.
pub(super) fn put_carets(app: &mut ViewTest<Workbench>, at: [usize; 2]) {
    let id = DocumentId(current(app));
    app.update(|wb, _, cx| {
        for side in Side::BOTH {
            if let Some(view) = wb.documents.view(id, side).cloned() {
                let at = at[side.index()];
                view.update(cx, |view, cx| view.set_selection_utf16(at, at, cx));
            }
        }
    });
}

/// Types `text` at the start of the active document.
pub(super) fn types(app: &mut ViewTest<Workbench>, text: &str) {
    app.click(&format!("editor-left-{}", current(app)));
    put_carets(app, [0, 0]);
    app.type_text(text);
}

/// The file is written in place, then another one is moved over it: the tab takes each text,
/// says so, and both editors keep their carets.
#[gpui::test]
fn a_clean_tab_reloads_when_its_file_changes(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    app.click("code-editor-split");
    put_carets(app, [2, 4]);
    writes(app, &project, "notes.txt", "alpha and more\n");
    assert_eq!(tab(app, "notes.txt"), clean("alpha\n"), "it is not quiet");
    app.advance(QUIET);
    assert_eq!(tab(app, "notes.txt"), clean("alpha and more\n"));
    assert_eq!(notice(app), Some(Msg::DocumentsReloaded));
    replace_outside(&project.join("notes.txt"), "beta\n");
    let moved = [(What::Removed, "notes.txt"), (What::RenamedTo, "notes.txt")];
    reports(app, &moved);
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), clean("beta\n"));
    let id = DocumentId(current(app));
    let carets = app.read(|wb, cx| {
        Side::BOTH.map(|side| {
            let view = wb.documents.view(id, side).expect("both groups show it");
            view.read(cx).selection_utf16()
        })
    });
    assert_eq!(carets, [(2, 2), (4, 4)]);
    // The text that was taken is the one the next save starts from.
    change_and_save(app, &project.join("notes.txt"));
}

/// The file of a tab that is not on screen: its text is taken, and the feedback line stays with
/// the tab that is.
#[gpui::test]
fn a_file_of_another_tab_reloads_silently(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    follow(app, "README.md");
    writes(app, &project, "notes.txt", "alpha and more\n");
    app.advance(QUIET);
    assert_eq!(tab(app, "notes.txt"), clean("alpha and more\n"));
    assert_eq!(tab(app, "README.md"), clean("# readme\n"));
    assert_eq!(notice(app), None);
}

/// The file of a tab with changes that is not on screen changes, and so does the file of the tab
/// that is: the first keeps its changes and is marked, and the feedback line speaks only of the
/// second, also when the mark of the first ends.
#[gpui::test]
fn a_changed_tab_that_is_not_on_screen_is_marked_silently(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    let notes = current(app);
    follow(app, "README.md");
    let readme = current(app);
    let mut voice = Voice::of(app);
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(NEXT);
    let marked = |text: &str| changed(text).saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked("xalpha\n"));
    assert_eq!(notice(app), None);
    assert_eq!(voice.said(app), []);
    writes(app, &project, "README.md", "# another\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "README.md"), clean("# another\n"));
    assert_eq!(notice(app), Some(Msg::DocumentsReloaded));
    // On screen, the first says what it has to say, and not what was said of the second.
    assert!(!app.exists("document-conflict-left"));
    voice.said(app);
    app.click(&format!("document-tab-{notes}"));
    assert!(app.exists("document-conflict-left"));
    let asks = so(Announce::Status, Msg::DocumentsConflictChanged);
    assert_eq!(voice.said(app), std::slice::from_ref(&asks));
    assert_eq!(feedback(app), Msg::DocumentsUnsavedChanges);
    app.click(&format!("document-tab-{readme}"));
    assert!(!app.exists("document-conflict-left"));
    assert_eq!(notice(app), None);
    // Now both are marked, and the one on screen says so in the feedback line too.
    types(app, "y");
    writes(app, &project, "README.md", "# a third text\n");
    app.press("ctrl-s");
    app.advance(NEXT);
    // What the line goes on saying is about the second: the first says its own as it comes.
    voice.said(app);
    app.click(&format!("document-tab-{notes}"));
    assert_eq!(notice(app), Some(Msg::DocumentsErrorConflict));
    assert_eq!(voice.said(app), [asks]);
    app.click(&format!("document-tab-{readme}"));
    writes(app, &project, "notes.txt", "alpha\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), changed("xalpha\n"));
    assert_eq!(tab(app, "README.md"), marked("y# another\n"));
    assert_eq!(notice(app), Some(Msg::DocumentsErrorConflict));
}

/// What a look changes shows by itself, without anything else that draws the window: a mark, its
/// end, a text that is taken, and that the tab has no change any more.
#[gpui::test]
fn what_a_look_changes_asks_for_a_frame(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let shows = |app: &mut ViewTest<Workbench>, text: &str, then: Tab| {
        // The project's memory has written what is open.
        app.elapse(TICK * 2);
        let frames = app.frames_requested();
        app.elapse(NEXT);
        assert_eq!(app.frames_requested(), frames, "the control: {text:?}");
        writes(app, &project, "notes.txt", text);
        app.elapse(NEXT);
        assert_eq!(tab(app, "notes.txt"), then);
        assert!(app.frames_requested() > frames, "{text:?}");
    };
    let refused = clean("alpha\n").saying(DocumentError::Unsupported);
    shows(app, "no text\0", refused);
    shows(app, "alpha\n", clean("alpha\n"));
    shows(app, "outside\n", clean("outside\n"));
    types(app, "x");
    // The focus leaves the editor, whose caret blinks.
    app.update(|_, window, cx| window.blur(cx));
    shows(app, "xoutside\n", clean("xoutside\n"));
}

/// A notice about something else stays when the tab on screen takes a text: it may be the only
/// word of an operation that failed.
#[gpui::test]
fn a_reload_keeps_a_notice_about_something_else(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    std::fs::write(project.join("README.md"), "\0").expect("no text any more");
    app.click(&row_of(app, "README.md"));
    let refused = notice(app);
    assert!(refused.is_some(), "the file is not opened");
    writes(app, &project, "notes.txt", "alpha and more\n");
    app.advance(QUIET);
    assert_eq!(tab(app, "notes.txt"), clean("alpha and more\n"));
    assert_eq!(notice(app), refused);
}

#[gpui::test]
fn a_tab_with_changes_keeps_its_draft_and_is_marked(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(QUIET);
    let marked = || changed("xalpha\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked());
    let state = app.read(|wb, _| wb.document_status().0);
    assert_eq!(state, DocumentState::Error { conflict: true });
    // The bar over the text says it, so the feedback line does not.
    assert!(app.exists("document-conflict-left"));
    assert_eq!(feedback(app), Msg::DocumentsUnsavedChanges);
    // Saving stays refused, whatever changes there next, and the draft goes on.
    app.press("ctrl-s");
    assert_eq!(feedback(app), Msg::DocumentsConflictRefused);
    let (_, reads) = work(app);
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    assert_eq!(work(app).1, reads + 1, "it is read again");
    let text = std::fs::read_to_string(project.join("notes.txt")).expect("the other's file");
    assert_eq!(text, "outside again\n");
    assert_eq!(tab(app, "notes.txt"), marked());
    types(app, "y");
    let marked = changed("yxalpha\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked);
}

/// What the application itself writes is heard like any other change, and is what the document
/// knows by then: a save, a rename from the tree, "Save as" and a replacement in the project.
#[gpui::test]
fn the_application_s_own_writes_are_not_read_again(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let heard = |app: &mut ViewTest<Workbench>, name: &str| {
        let (looks, _) = work(app);
        reports(
            app,
            &[
                (What::Added, ".geppio-0.tmp"),
                (What::Removed, name),
                (What::RenamedTo, name),
                (What::Modified, name),
            ],
        );
        app.advance(QUIET);
        let (now, reads) = work(app);
        assert!(now > looks, "{name} is looked at");
        assert_eq!(reads, 0, "{name} is the file the document knows");
    };
    change_and_save(app, &project.join("notes.txt"));
    heard(app, "notes.txt");
    let id = DocumentId(current(app));
    let undo = |app: &ViewTest<Workbench>| {
        app.read(|wb, cx| {
            let view = wb.documents.any_view(id).expect("an editor");
            view.read(cx).can_undo()
        })
    };
    assert!(undo(app), "the history of the change is there");
    rename_to(app, "renamed.txt");
    heard(app, "renamed.txt");
    save_as(app, &project.join("copy.txt"));
    heard(app, "copy.txt");
    assert!(undo(app));
    follow(app, "README.md");
    replace_in_project(app, "readme", "omega");
    heard(app, "README.md");
    assert_eq!(tab(app, "README.md"), clean("# omega\n"));
}

/// A program that writes a file in two steps, 100 ms apart: the first half never shows.
#[gpui::test]
fn a_file_written_in_two_steps_is_read_once_it_settles(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let (looks, _) = work(app);
    writes(app, &project, "notes.txt", "first");
    app.advance(Duration::from_millis(100));
    writes(app, &project, "notes.txt", "first and second\n");
    // To the moment the first half asked for, and to the last one before the second half's.
    app.advance(Duration::from_millis(50));
    app.advance(Duration::from_millis(99));
    assert_eq!(work(app), (looks, 0), "149 ms of quiet");
    assert_eq!(tab(app, "notes.txt"), clean("alpha\n"));
    app.advance(Duration::from_millis(1));
    assert_eq!(work(app), (looks + 1, 1));
    assert_eq!(tab(app, "notes.txt"), clean("first and second\n"));
}

/// A deleted file is said to be missing after the second look, and its tab keeps its text.
/// Saving says the same: it writes nothing, and names the way to keep the text.
#[gpui::test]
fn a_deleted_file_keeps_its_tab(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    deletes(app, &project, "notes.txt");
    app.advance(QUIET);
    // One look is not enough.
    assert_eq!(tab(app, "notes.txt"), clean("alpha\n"));
    app.advance(QUIET);
    let missing = || clean("alpha\n").saying(DocumentError::Missing);
    assert_eq!(tab(app, "notes.txt"), missing());
    assert_eq!(feedback(app), Msg::DocumentsErrorMissing);
    app.click("code-editor-save");
    assert_eq!(tab(app, "notes.txt"), missing());
    assert_eq!(feedback(app), Msg::DocumentsErrorMissing);
    assert!(!project.join("notes.txt").exists());
    app.click("code-editor-reload");
    assert_eq!(tab(app, "notes.txt"), missing(), "the reload too");
    assert_eq!(feedback(app), Msg::DocumentsErrorMissing);
    types(app, "x");
    let missing = changed("xalpha\n").saying(DocumentError::Missing);
    assert_eq!(tab(app, "notes.txt"), missing);
    // It is there again with another text, and the save finds that before any look does.
    std::fs::write(project.join("notes.txt"), "outside\n").expect("another program's file");
    app.press("ctrl-s");
    let marked = changed("xalpha\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked);
}

/// Back with the bytes it had, the file is what the tab knows; with others, it is a change like
/// any other.
#[gpui::test]
fn a_deleted_file_that_returns_is_read_again(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let go = |app: &mut ViewTest<Workbench>| {
        deletes(app, &project, "notes.txt");
        app.advance(NEXT);
        app.advance(QUIET);
        assert_eq!(tab(app, "notes.txt").says, Some(DocumentError::Missing));
        assert_eq!(feedback(app), Msg::DocumentsErrorMissing, "no older word");
    };
    go(app);
    writes(app, &project, "notes.txt", "alpha\n");
    app.advance(QUIET);
    assert_eq!(tab(app, "notes.txt"), clean("alpha\n"));
    go(app);
    writes(app, &project, "notes.txt", "another\n");
    app.advance(QUIET);
    assert_eq!(tab(app, "notes.txt"), clean("another\n"));
    types(app, "x");
    go(app);
    writes(app, &project, "notes.txt", "a third text\n");
    app.advance(QUIET);
    let marked = changed("xanother\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked);
}

/// A program that deletes the file and writes another one a moment later.
#[gpui::test]
fn a_replaced_file_never_says_it_is_missing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    deletes(app, &project, "notes.txt");
    app.advance(QUIET);
    assert_eq!(tab(app, "notes.txt"), clean("alpha\n"));
    writes(app, &project, "notes.txt", "another\n");
    app.advance(QUIET);
    assert_eq!(tab(app, "notes.txt"), clean("another\n"));
}

/// Without any watch, as on a drive that reports nothing: the window's activation looks at each
/// open file, at most once a second, and starts again a watch that ended.
#[gpui::test]
fn a_change_is_seen_on_window_activation(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "notes.txt"));
    app.click(&row_of(app, "README.md"));
    assert_eq!(work(app), (0, 0), "a file just read is not looked at");
    let turn_to = |app: &mut ViewTest<Workbench>| {
        let before = work(app);
        app.deactivate();
        assert_eq!(work(app), before, "the window is left");
        app.activate();
    };
    std::fs::write(project.join("notes.txt"), "alpha and more\n").expect("a change");
    turn_to(app);
    assert_eq!(work(app), (2, 1));
    assert_eq!(tab(app, "notes.txt"), clean("alpha and more\n"));
    std::fs::write(project.join("notes.txt"), "beta\n").expect("another change");
    turn_to(app);
    assert_eq!(work(app), (2, 1), "within the same second");
    app.advance(Duration::from_secs(1));
    turn_to(app);
    assert_eq!(work(app), (4, 2));
    assert_eq!(tab(app, "notes.txt"), clean("beta\n"));
    // A watch that ends has every file looked at once, and is over until the next activation.
    app.update(|wb, _, _| wb.project_watch().expect("it is followed").ends());
    app.advance(Duration::from_secs(1));
    assert_eq!(work(app), (6, 2));
    let over = |app: &ViewTest<Workbench>| {
        app.read(|wb, _| {
            let watches = wb.disk.watches().iter();
            watches.map(|watch| watch.is_over()).collect::<Vec<_>>()
        })
    };
    assert_eq!(over(app), [true]);
    turn_to(app);
    assert_eq!(work(app), (8, 2));
    assert_eq!(over(app), [false], "a new watch");
}

/// Two writes that the system reports to no watch: one that keeps the file's size and its last
/// write time, and one through another name of the file, outside the project. The window's
/// activation finds both.
#[gpui::test]
fn a_write_that_no_watch_reports_is_found_on_window_activation(cx: &mut TestAppContext) {
    use std::io::Write as _;
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "notes.txt"));
    let activate_later = |app: &mut ViewTest<Workbench>| {
        app.advance(Duration::from_secs(1));
        app.deactivate();
        app.activate();
    };
    let path = project.join("notes.txt");
    let size_and_time = || {
        let file = std::fs::metadata(&path).expect("the file");
        (file.len(), file.modified().expect("its last write time"))
    };
    let before = size_and_time();
    let mut file = std::fs::File::options();
    let mut file = file.write(true).open(&path).expect("the file");
    file.write_all(b"ALPHA\n").expect("another program's write");
    file.set_modified(before.1).expect("the time it had");
    drop(file);
    assert_eq!(size_and_time(), before, "the control: neither tells");
    activate_later(app);
    assert_eq!(tab(app, "notes.txt"), clean("ALPHA\n"));

    let elsewhere = Profile::create();
    let other = elsewhere.0.join("other name.txt");
    std::fs::hard_link(&path, &other).expect("another name");
    std::fs::write(&other, "by another name\n").expect("a write through it");
    activate_later(app);
    // A file with two names is none that a tab opens or reloads: it says so and keeps its text.
    let refused = clean("ALPHA\n").saying(DocumentError::Unsupported);
    assert_eq!(tab(app, "notes.txt"), refused);
    std::fs::remove_file(&other).expect("the other name");
    activate_later(app);
    assert_eq!(tab(app, "notes.txt"), clean("by another name\n"));
}

/// With two open files, and with changes in the project that are not theirs, inside files and in
/// folded folders: no frame, no timer and no look. Beside an open file, an entry that came and went
/// has its folder looked at, and not the file; the folder holds what it did, so nothing is drawn.
#[gpui::test]
fn an_idle_window_with_open_files_asks_for_no_frame(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    follow(app, "notes.txt");
    app.click(&row_of(app, "src"));
    follow(app, "main.rs");
    // What the steps so far left behind.
    app.fire_timers();
    assert_at_rest(app, &[]);
    let (before, frames) = (work(app), app.frames_requested());
    reports(
        app,
        &[
            (What::Modified, r"target\debug\main.o"),
            (What::Modified, "src"),
            (What::Modified, r"src\other.rs"),
            (What::Added, r"docs\other.md"),
            (What::Removed, r"docs\guide.md"),
        ],
    );
    assert_eq!(app.frames_requested(), frames);
    assert_at_rest(app, &[]);
    assert_eq!(work(app), before);
    let ((looks, changes), frames) = (tree::work(app), app.frames_requested());
    let never = r"src\never.rs";
    reports(app, &[(What::Added, never), (What::Removed, never)]);
    app.elapse(tree::GATHERED);
    assert_eq!(tree::work(app), (looks + 1, changes));
    assert_eq!(work(app), before);
    assert_eq!(app.frames_requested(), frames);
}

/// The same bytes under a new time, and another file with the same bytes: nothing shows, no
/// frame is asked for, and the next save is not refused.
#[gpui::test]
fn a_touched_file_changes_nothing_and_still_saves(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    // The project's memory has written that the file is open.
    app.elapse(TICK * 2);
    let path = project.join("notes.txt");
    for moved_over in [false, true] {
        if moved_over {
            replace_outside(&path, "alpha\n");
        } else {
            std::fs::write(&path, "alpha\n").expect("another program's touch");
        }
        let (_, reads) = work(app);
        let frames = app.frames_requested();
        reports(app, &[(What::Modified, "notes.txt")]);
        app.elapse(TICK * 2);
        assert_eq!(work(app).1, reads + 1);
        assert_eq!(app.frames_requested(), frames);
        assert_eq!(tab(app, "notes.txt"), clean("alpha\n"));
        assert_eq!(notice(app), None);
    }
    change_and_save(app, &path);
}

/// Another program writes the very text the person typed: the tab has nothing left to save, its
/// history stays, and nothing is said.
#[gpui::test]
fn a_draft_equal_to_the_new_disk_text_becomes_clean(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt").says, Some(DocumentError::Conflict));
    let mut voice = Voice::of(app);
    writes(app, &project, "notes.txt", "xalpha\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), clean("xalpha\n"));
    assert_eq!(notice(app), None);
    assert_eq!(voice.said(app), []);
    app.press("ctrl-z");
    assert_eq!(tab(app, "notes.txt"), changed("alpha\n"));
}

/// The file gets back the bytes the tab knows, after a save that was refused too: the mark, the
/// question and the refusal's notice go, and the draft can be saved.
#[gpui::test]
fn the_mark_goes_when_the_disk_text_comes_back(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    writes(app, &project, "notes.txt", "outside\n");
    app.press("ctrl-s");
    assert_eq!(notice(app), Some(Msg::DocumentsErrorConflict));
    app.advance(NEXT);
    let marked = changed("xalpha\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked);
    assert!(app.exists("document-conflict-left"));
    writes(app, &project, "notes.txt", "alpha\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), changed("xalpha\n"));
    assert_eq!(notice(app), None);
    assert!(!app.exists("document-conflict-left"));
    app.press("ctrl-s");
    assert_eq!(tab(app, "notes.txt"), clean("xalpha\n"));
}

/// A tab that cannot show what its file became keeps its text and says why.
#[gpui::test]
fn a_clean_tab_says_why_it_cannot_show_its_file(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    writes(app, &project, "notes.txt", "no text\0");
    app.advance(NEXT);
    let refused = |error| clean("alpha\n").saying(error);
    assert_eq!(tab(app, "notes.txt"), refused(DocumentError::Unsupported));
    let large = "x".repeat(geppio_fs::limits::DOCUMENT + 1);
    writes(app, &project, "notes.txt", &large);
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), refused(DocumentError::Oversized));
    assert_eq!(notice(app), None);
    writes(app, &project, "notes.txt", "a text again\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), clean("a text again\n"));
}

/// A rename that found another content than the document knew left it uncertain: only the
/// person's own reload settles that.
#[gpui::test]
fn an_uncertain_document_is_left_alone(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    std::fs::write(project.join("notes.txt"), "outside\n").expect("another program's change");
    rename_to(app, "renamed.txt");
    let uncertain = || clean("alpha\n").saying(DocumentError::Unconfirmed);
    assert_eq!(tab(app, "notes.txt"), uncertain());
    reports(app, &[(What::RenamedFrom, "notes.txt")]);
    app.advance(QUIET);
    app.advance(QUIET);
    // Nor is it said to be missing.
    assert_eq!(tab(app, "notes.txt"), uncertain());
    writes(app, &project, "notes.txt", "a new file\n");
    app.advance(QUIET);
    assert_eq!(tab(app, "notes.txt"), uncertain());
    assert_eq!(notice(app), Some(Msg::ExplorerRenameUnconfirmed));
}

/// A file whose content is not on this computer: reading it would bring it here, which nobody
/// asked for.
#[gpui::test]
fn a_cloud_file_is_never_read_by_itself(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let incoming = project.join("incoming");
    std::fs::write(&incoming, "alpha and more\n").expect("another program's file");
    run_command(&["attrib", "+O"], &[&incoming]);
    std::fs::rename(&incoming, project.join("notes.txt")).expect("moved over the file");
    reports(app, &[(What::RenamedTo, "notes.txt")]);
    app.advance(QUIET);
    assert_eq!(work(app).1, 0, "no read");
    assert_eq!(tab(app, "notes.txt"), clean("alpha\n"));
    run_command(&["attrib", "-O"], &[&project.join("notes.txt")]);
    reports(app, &[(What::Modified, "notes.txt")]);
    app.advance(QUIET);
    assert_eq!(tab(app, "notes.txt"), clean("alpha and more\n"), "here now");
}

/// The folder of the file becomes a junction to another one, which has a file of that name: its
/// text never reaches the tab.
#[gpui::test]
fn a_folder_replaced_by_a_link_is_never_read(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "src"));
    follow(app, "main.rs");
    let (src, other) = (project.join("src"), Profile::create());
    std::fs::write(other.0.join("main.rs"), "// elsewhere\n").expect("a file elsewhere");
    std::fs::rename(&src, project.join("moved")).expect("the folder moved");
    run_command(&["mklink", "/J"], &[&src, &other.0]);
    reports(app, &[(What::RenamedFrom, "src"), (What::Added, "src")]);
    app.advance(NEXT);
    let refused = clean("fn main() {}\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "main.rs"), refused);
    std::fs::remove_dir(&src).expect("the junction");
    std::fs::rename(project.join("moved"), &src).expect("the folder moved back");
    reports(app, &[(What::Removed, "src"), (What::RenamedTo, "src")]);
    app.advance(NEXT);
    assert_eq!(tab(app, "main.rs"), clean("fn main() {}\n"));
}

/// A program that writes the file again and again for three seconds, with and without the quiet a
/// look needs: the file is read at most twice a second, and the last text arrives.
#[gpui::test]
fn a_burst_of_writes_is_read_at_most_twice_a_second_and_ends_on_the_last_text(
    cx: &mut TestAppContext,
) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    for (every, writes_made, expected) in [(50, 60, 3), (200, 15, 5)] {
        let reads = burst(app, &project, every, writes_made);
        assert_eq!(reads, expected, "every {every} ms");
        app.advance(Duration::from_millis(AT_MOST));
        assert_eq!(tab(app, "notes.txt"), clean(&"x".repeat(writes_made)));
        app.advance(NEXT);
    }
}

/// Writes the project's `notes.txt` so many times, `every` ms, each time longer. Returns how often
/// it was read meanwhile.
fn burst(app: &mut ViewTest<Workbench>, project: &Path, every: u64, times: usize) -> usize {
    let (_, reads) = work(app);
    for n in 1..=times {
        writes(app, project, "notes.txt", &"x".repeat(n));
        app.advance(Duration::from_millis(every));
    }
    work(app).1 - reads
}

/// The same for a tab with changes, which has said already that its file changed: it is not read
/// more often because nothing is taken from it.
#[gpui::test]
fn a_marked_tab_is_read_at_most_twice_a_second(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "y");
    assert_eq!(burst(app, &project, 200, 15), 5);
    app.advance(Duration::from_millis(AT_MOST));
    let marked = changed("yalpha\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked);
}

/// A text that takes the interface's thread long holds back the next one. The time to give it to
/// the tab and the time of the first frame with it count together. The next text still arrives,
/// and after a quick one the usual distance is back.
#[gpui::test]
fn a_text_that_is_slow_to_show_holds_back_the_next_one(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let ms = Duration::from_millis;
    let takes = |app: &mut ViewTest<Workbench>, [applying, drawing]: [u64; 2]| {
        app.update(|wb, _, _| {
            let tests = &mut wb.documents.follow.tests;
            (tests.applying, tests.drawing) = (applying, drawing);
        });
    };
    for times in [[60, 0], [0, 60], [20, 40]] {
        takes(app, times);
        writes(app, &project, "notes.txt", "slow\n");
        app.advance(QUIET);
        assert_eq!(tab(app, "notes.txt"), clean("slow\n"));
        // Another frame is not the text's.
        app.update(|_, _, cx| cx.notify());
        takes(app, [0, 0]);
        writes(app, &project, "notes.txt", "the next\n");
        // 60 ms have passed since the read. The file is looked at as after any other, and the
        // text waits until the slow one had its share.
        let (looks, reads) = work(app);
        app.advance(NEXT - ms(60));
        assert_eq!(work(app), (looks + 1, reads), "{times:?}");
        app.advance(ms(60 * SHARE - APART - 1));
        assert_eq!(tab(app, "notes.txt"), clean("slow\n"), "{times:?}");
        app.advance(ms(1));
        assert_eq!(tab(app, "notes.txt"), clean("the next\n"), "{times:?}");
        writes(app, &project, "notes.txt", "quick\n");
        app.advance(NEXT - ms(1));
        assert_eq!(tab(app, "notes.txt"), clean("the next\n"), "{times:?}");
        app.advance(ms(1));
        assert_eq!(tab(app, "notes.txt"), clean("quick\n"), "{times:?}");
        app.advance(NEXT);
    }
}

/// The person acts while a text waits for its turn: after a key they are asked about it, after a
/// refused save it is there, and no time passes.
#[gpui::test]
fn a_text_that_waits_for_its_turn_comes_when_the_person_acts(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let waits = |app: &mut ViewTest<Workbench>, [slow, next]: [&str; 2]| {
        app.update(|wb, _, _| wb.documents.follow.tests.applying = 60);
        writes(app, &project, "notes.txt", slow);
        app.advance(NEXT);
        app.update(|wb, _, _| wb.documents.follow.tests.applying = 0);
        writes(app, &project, "notes.txt", next);
        app.advance(NEXT);
        assert_eq!(tab(app, "notes.txt"), clean(slow), "it waits");
    };
    waits(app, ["slow\n", "the next\n"]);
    app.click("code-editor-save");
    assert_eq!(tab(app, "notes.txt"), clean("the next\n"));
    waits(app, ["slow again\n", "outside\n"]);
    types(app, "x");
    let asked = changed("xslow again\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), asked);
}

/// Hints that keep coming do not set a timer each: the one that runs stays, and sets the next.
#[gpui::test]
fn a_file_that_waits_has_one_timer(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    follow(app, "notes.txt");
    // What the steps so far left behind; time stands at a tick of the project's memory.
    app.fire_timers();
    let ms = Duration::from_millis;
    for _ in 0..3 {
        reports(app, &[(What::Modified, "notes.txt")]);
        app.advance(ms(40));
    }
    let [wait, tick] = MEMORY_TICK.map(|due| due - ms(120));
    app.assert_quiet_except_timers(&[ms(30), wait, tick]);
}

/// One watch of the project's folder while it is open, for the Explorer's tree and for whatever
/// file is open in it; for a file outside it, one of the file's own folder while the file is
/// open. The names follow a rename.
#[gpui::test]
fn what_is_followed_follows_the_documents(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let folders = |app: &ViewTest<Workbench>| {
        app.read(|wb, _| {
            let mut folders = Vec::new();
            for watch in wb.disk.watches() {
                let folder = watch.folder();
                folders.push((folder.path.clone(), folder.reach == Reach::Subtree));
            }
            folders.sort();
            folders
        })
    };
    let at = |path: &Path| path.to_str().expect("a Unicode folder").to_owned();
    let root = (at(&project), true);
    assert_eq!(folders(app), std::slice::from_ref(&root), "with no file");
    follow(app, "notes.txt");
    app.click(&row_of(app, "src"));
    follow(app, "main.rs");
    assert_eq!(folders(app), std::slice::from_ref(&root));
    let (before, _) = work(app);
    rename_to(app, "other.rs");
    app.advance(QUIET);
    let (looks, _) = work(app);
    assert_eq!(looks, before + 1, "a path the watch did not have before");
    reports(app, &[(What::Added, r"src\main.rs")]);
    app.advance(QUIET);
    assert_eq!(work(app).0, looks, "another file's name by now");
    reports(app, &[(What::Modified, r"src\other.rs")]);
    app.advance(QUIET);
    assert_eq!(work(app).0, looks + 1);
    let elsewhere = Profile::create();
    save_as(app, &elsewhere.0.join("away.rs"));
    let mut both = vec![root.clone(), (at(&elsewhere.0), false)];
    both.sort();
    assert_eq!(folders(app), both);
    close_tab(app);
    assert_eq!(folders(app), std::slice::from_ref(&root));
    close_tab(app);
    assert_eq!(folders(app), [root], "with no file any more");
    app.click("explorer-release");
    assert!(folders(app).is_empty(), "with no project");
}
