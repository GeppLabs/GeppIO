//! A file and its tab both changed: the bar above the text, the person's choice, and what every
//! order of a change, a choice and a save leaves in the tab and on the disk. Before the choice
//! neither text is lost: the person's is in the tab and in its local copy, the other one on the
//! disk.
use std::path::Path;
use std::time::Duration;

use geppio_app_core::questions::test_dialogs;
use geppio_core::document::DocumentError;
use geppio_core::document::dialogs;
use geppio_core::document::groups::{Side, close_tabs_feedback};
use geppio_core::document::recovery::editor::MAX_WAIT;
use geppio_core::document::registry::{DocumentId, SaveStatus, named_error, save_summary};
use geppio_platform::watch::What;
use geppui::Announce;
use geppui::testing::ViewTest;
use gpui::{Modifiers, MouseButton, TestAppContext};

use super::tests_document_follow::{
    NEXT, QUIET, Tab, changed, clean, deletes, feedback, follow, notice, reports, tab, types, work,
    writes,
};
use super::tests_document_follow_orders::{answer, composes, finishes, hold, hold_answers};
use super::tests_document_said::close_all;
use super::tests_explorer::{element, open_project, row_of};
use super::tests_explorer_saved::{close_tab, current, replace_outside, save_as};
use super::tests_rest::assert_at_rest;
use super::tests_said::{Said, Voice, says, so};
use crate::document_follow::REST;
use crate::i18n::{Locale, Msg, Preference, Text, TextArg};
use crate::workbench::Workbench;

const BAR: &str = "document-conflict-left";
const USE_DISK: &str = "document-conflict-left-use-disk";
const KEEP_MINE: &str = "document-conflict-left-keep-mine";
/// The bar's words.
const MESSAGE: &str = "document-conflict-left-message";

/// The project's `notes.txt` is open with an `x` typed at its start, and another program wrote
/// "outside" in the file: the bar comes.
fn comes(app: &mut ViewTest<Workbench>, project: &Path) {
    follow(app, "notes.txt");
    types(app, "x");
    writes(app, project, "notes.txt", "outside\n");
    app.advance(QUIET);
    assert!(app.exists(BAR), "the person is asked");
    assert_eq!(tab(app, "notes.txt"), mine());
}

/// The same, once the bar takes a press.
fn asks(app: &mut ViewTest<Workbench>, project: &Path) {
    comes(app, project);
    stands(app);
}

/// Time passes until a bar that has just come takes a press.
fn stands(app: &mut ViewTest<Workbench>) {
    app.advance(Duration::from_millis(500));
}

/// The tab of [`asks`] while its bar shows.
fn mine() -> Tab {
    changed("xalpha\n").saying(DocumentError::Conflict)
}

/// What the project's `notes.txt` holds.
fn on_disk(project: &Path) -> String {
    std::fs::read_to_string(project.join("notes.txt")).expect("the project's file")
}

/// The texts of the local copies, once every pending one is written.
fn copies(app: &mut ViewTest<Workbench>) -> Vec<String> {
    app.advance(Duration::from_millis(MAX_WAIT));
    app.read(|wb, _| {
        let coordinator = wb.documents.recovery.coordinator.as_ref();
        let records = &coordinator.expect("the copies are on").data().records;
        records.iter().map(|copy| copy.text.clone()).collect()
    })
}

/// What the bar says, said so.
fn bar(how: Announce) -> Said {
    so(how, named_error("notes.txt", Msg::DocumentsConflictChanged))
}

/// An answer that was refused because the file holds yet another text, and the bar about that one.
fn refused_again() -> [Said; 2] {
    let refusal = Msg::DocumentsConflictRefused;
    [so(Announce::Alert, refusal), bar(Announce::Status)]
}

/// Another program writes `text` in the project's `notes.txt`, and no watch reports it.
fn write(project: &Path, text: &str) {
    std::fs::write(project.join("notes.txt"), text).expect("another program's change");
}

/// The left group asks about `notes.txt` while the person writes in the right one, in `README.md`.
fn asks_beside(app: &mut ViewTest<Workbench>, project: &Path) {
    follow(app, "notes.txt");
    types(app, "x");
    app.click("code-editor-split");
    app.click(&format!("editor-right-{}", current(app)));
    follow(app, "README.md");
    app.click(&format!("editor-right-{}", current(app)));
    writes(app, project, "notes.txt", "outside\n");
    app.advance(QUIET);
    assert!(app.exists(BAR), "the person is asked");
    assert!(writes_in(app, Side::Right));
}

/// Tab brings the focus to `button` from where it is.
fn tabs_to(app: &mut ViewTest<Workbench>, button: &str) {
    let mut passed = Vec::new();
    while passed.len() < 40 {
        app.press("tab");
        let focused = app.focused_control();
        if focused.as_deref() == Some(button) {
            return;
        }
        passed.push(focused);
    }
    panic!("Tab goes past {passed:?} and reaches no {button}");
}

/// Whether the editor of the active document in the group `side` has the keyboard.
fn writes_in(app: &mut ViewTest<Workbench>, side: Side) -> bool {
    let id = DocumentId(current(app));
    app.update(|wb, window, cx| {
        let view = wb.documents.view(id, side).expect("the group shows it");
        view.read(cx).is_focused(window)
    })
}

/// The person keeps their text, then saves: the version that the bar showed is replaced.
#[gpui::test]
fn keeping_mine_then_saving_replaces_the_disk_version(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    app.click(KEEP_MINE);
    assert!(!app.exists(BAR));
    assert_eq!(tab(app, "notes.txt"), changed("xalpha\n"));
    assert!(writes_in(app, Side::Left));
    app.press("ctrl-s");
    assert_eq!(tab(app, "notes.txt"), clean("xalpha\n"));
    assert_eq!(on_disk(&project), "xalpha\n");
}

#[gpui::test]
fn keeping_mine_writes_nothing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    let written = || std::fs::metadata(project.join("notes.txt")).and_then(|file| file.modified());
    let before = written().expect("the file's time");
    app.click(KEEP_MINE);
    app.advance(NEXT);
    assert_eq!(on_disk(&project), "outside\n");
    assert_eq!(written().expect("the file's time"), before);
}

/// The kept text's file is touched, and no watch says so: the save goes over it, as over any other
/// text that the tab knows.
#[gpui::test]
fn a_save_after_keeping_mine_goes_over_a_touched_file(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    app.click(KEEP_MINE);
    replace_outside(&project.join("notes.txt"), "outside\n");
    app.press("ctrl-s");
    assert_eq!(on_disk(&project), "xalpha\n");
    assert_eq!(tab(app, "notes.txt"), clean("xalpha\n"));
}

/// Until the person chooses, their text is in the tab and in its local copy and the other one
/// on the disk. "Keep mine" leaves the copy and the undo history as they are.
#[gpui::test]
fn keeping_mine_keeps_the_undo_history_and_the_local_copy(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    assert_eq!(copies(app), ["xalpha\n"]);
    assert_eq!(on_disk(&project), "outside\n");
    app.click(KEEP_MINE);
    assert_eq!(copies(app), ["xalpha\n"]);
    app.press("ctrl-z");
    assert_eq!(tab(app, "notes.txt"), changed("alpha\n"));
    app.press("ctrl-y");
    assert_eq!(tab(app, "notes.txt"), changed("xalpha\n"));
}

/// The disk's text becomes the tab's; the draft, its undo history and its copy go, as the button
/// says, and no question is asked.
#[gpui::test]
fn taking_the_disk_version_discards_the_draft_and_its_copy(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    assert_eq!(copies(app), ["xalpha\n"]);
    app.click(USE_DISK);
    assert!(!app.exists(BAR));
    assert_eq!(tab(app, "notes.txt"), clean("outside\n"));
    assert_eq!(notice(app), Some(Msg::DocumentsReloaded));
    assert!(test_dialogs::asked().is_empty());
    assert!(writes_in(app, Side::Left));
    assert!(copies(app).is_empty());
    app.press("ctrl-z");
    assert_eq!(tab(app, "notes.txt"), clean("outside\n"));
    // The file is followed as before.
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), clean("outside again\n"));
}

/// Another text while the bar shows: it is said by itself and without a hurry, and the choice is
/// about that text. The same bytes in another file are the
/// text already asked about, and can still be replaced.
#[gpui::test]
fn a_second_change_updates_the_bar(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let mut voice = Voice::of(app);
    asks(app, &project);
    assert_eq!(voice.said(app), [bar(Announce::Alert)]);
    app.elapse(Duration::from_millis(REST));
    writes(app, &project, "notes.txt", "outside again\n");
    app.elapse(NEXT);
    assert_eq!(voice.said(app), [bar(Announce::Status)]);
    assert_eq!(tab(app, "notes.txt"), mine());
    replace_outside(&project.join("notes.txt"), "outside again\n");
    reports(app, &[(What::RenamedTo, "notes.txt")]);
    let (_, reads) = work(app);
    app.advance(NEXT);
    assert_eq!(work(app).1, reads + 1, "another file");
    assert_eq!(voice.said(app), []);
    app.click(KEEP_MINE);
    app.press("ctrl-s");
    assert_eq!(on_disk(&project), "xalpha\n");
}

/// The keyboard goes from the tab strip to the bar and on to the text, and each button acts by
/// it. A screen reader says the message as the bar comes, and reads it there.
#[gpui::test]
fn the_bar_works_by_keyboard_and_is_announced(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let mut voice = Voice::of(app);
    comes(app, &project);
    let words = "Este arquivo mudou no disco.";
    let named = format!("notes.txt \u{2014} {words}");
    assert_eq!(voice.said(app), [(Announce::Alert, named.into())]);
    assert_eq!(says(app, MESSAGE), Some((Announce::Quiet, words.into())));
    let strip = format!("document-tab-{}", current(app));
    app.click(&strip);
    tabs_to(app, USE_DISK);
    app.press("tab");
    assert_eq!(app.focused_control().as_deref(), Some(KEEP_MINE));
    app.press("shift-tab");
    assert_eq!(app.focused_control().as_deref(), Some(USE_DISK));
    app.press("tab space");
    assert_eq!(tab(app, "notes.txt"), changed("xalpha\n"), "kept");
    assert!(writes_in(app, Side::Left));
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    app.click(&strip);
    tabs_to(app, USE_DISK);
    app.press("enter");
    assert_eq!(tab(app, "notes.txt"), clean("outside again\n"), "taken");
    assert!(writes_in(app, Side::Left));
}

/// The bar comes under a pointer that was on its way to the text: a press then answers nothing, not
/// even when it ends later, and the focus stays, so the next key is text and no answer. Another text
/// does not start that again: the bar of a file that is written all the time can be answered, and
/// is not said each time.
#[gpui::test]
fn a_press_as_the_bar_comes_answers_nothing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    comes(app, &project);
    app.advance(Duration::from_millis(499));
    for button in [USE_DISK, KEEP_MINE] {
        app.click(button);
        app.press("space");
    }
    let (at, with) = (app.bounds(USE_DISK).center(), Modifiers::none());
    app.cx().simulate_mouse_down(at, MouseButton::Left, with);
    app.advance(NEXT);
    app.cx().simulate_mouse_up(at, MouseButton::Left, with);
    app.settle();
    let typed = changed("x  alpha\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), typed);
    let mut voice = Voice::of(app);
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    assert_eq!(voice.said(app), []);
    app.click(USE_DISK);
    assert_eq!(tab(app, "notes.txt"), clean("outside again\n"));
}

/// The bar of a tab that was not on screen comes with the tab, as new to the person as one that
/// comes by itself. To open the file that is on screen already brings nothing.
#[gpui::test]
fn a_press_as_a_tab_brings_its_bar_answers_nothing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    let notes = current(app);
    follow(app, "README.md");
    app.click(&format!("document-tab-{notes}"));
    app.click(USE_DISK);
    assert_eq!(tab(app, "notes.txt"), mine());
    stands(app);
    follow(app, "notes.txt");
    app.click(USE_DISK);
    assert_eq!(tab(app, "notes.txt"), clean("outside\n"));
}

/// The person is typing when the bar comes: every key goes on into the text.
#[gpui::test]
fn the_bar_never_takes_the_focus(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    assert!(writes_in(app, Side::Left));
    app.type_text("y");
    let marked = changed("xyalpha\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked);
    assert!(app.exists(BAR));
}

/// Both groups show the document: each has the bar, its message is said once, and an answer in the
/// group without the focus brings the focus there.
#[gpui::test]
fn both_groups_show_the_bar_and_it_is_announced_once(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    app.click("code-editor-split");
    types(app, "x");
    let mut voice = Voice::of(app);
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(QUIET);
    let bars = [BAR, "document-conflict-right"];
    assert!(bars.iter().all(|bar| app.exists(bar)));
    assert_eq!(voice.said(app), [bar(Announce::Alert)]);
    stands(app);
    app.click("document-conflict-right-keep-mine");
    assert!(!bars.iter().any(|bar| app.exists(bar)));
    assert_eq!(app.read(|wb, _| wb.documents.groups.active), Side::Right);
    assert!(writes_in(app, Side::Right));
}

/// How a message about `notes.txt` calls it while another document is on screen.
fn label(project: &Path) -> String {
    let folder = project.file_name().expect("its folder").to_string_lossy();
    format!("{folder}/notes.txt")
}

/// The group with the focus shows another document: what is said names the file. The person goes on
/// where they are, until they answer the bar: that is about its own document, and they go on
/// there.
#[gpui::test]
fn a_bar_beside_another_document_is_announced(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let mut voice = Voice::of(app);
    asks_beside(app, &project);
    let named = named_error(&label(&project), Msg::DocumentsConflictChanged);
    assert_eq!(voice.said(app), [so(Announce::Alert, named)]);
    let other = tab(app, "README.md");
    stands(app);
    app.click(USE_DISK);
    assert_eq!(tab(app, "notes.txt"), clean("outside\n"));
    assert_eq!(tab(app, "README.md"), other);
    assert!(writes_in(app, Side::Left));
}

/// By keyboard no press brings the other group first. The answer does, so that what the feedback
/// line says is about the document of the bar.
#[gpui::test]
fn an_answer_by_keyboard_brings_its_group(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks_beside(app, &project);
    follow(app, "README.md");
    let active = |app: &mut ViewTest<Workbench>| app.read(|wb, _| wb.documents.groups.active);
    tabs_to(app, USE_DISK);
    assert_eq!(active(app), Side::Right, "no press");
    app.press("enter");
    assert_eq!(tab(app, "notes.txt"), clean("outside\n"));
    assert_eq!(notice(app), Some(Msg::DocumentsReloaded));
    assert_eq!(active(app), Side::Left);
    assert!(writes_in(app, Side::Left));
}

/// The feedback line leaves to the bar what the bar says, and nothing else: another error of the
/// document is still there to read.
#[gpui::test]
fn another_error_shows_beside_the_bar(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    assert_eq!(feedback(app), Msg::DocumentsUnsavedChanges);
    let id = DocumentId(current(app));
    let failed = DocumentError::Write;
    app.update(|wb, _, cx| {
        let registry = &mut wb.documents.registry;
        registry.set_error(id, failed, failed.message());
        cx.notify();
    });
    assert!(app.exists(BAR));
    assert_eq!(feedback(app), failed.message());
    let state = app.read(|wb, _| wb.document_status().1);
    assert_eq!(state, crate::i18n::t(failed.message()));
}

/// An answer by keyboard in the group without the focus brings its tab there, and is refused: the
/// tab has nothing more to say as it comes, and says nothing before the answer ends.
#[gpui::test]
fn a_refused_answer_in_the_other_group_is_said_once(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks_beside(app, &project);
    follow(app, "README.md");
    stands(app);
    tabs_to(app, USE_DISK);
    write(&project, "a third text\n");
    let mut voice = Voice::of(app);
    app.press("enter");
    assert!(writes_in(app, Side::Left));
    assert_eq!(voice.said(app), refused_again());
}

/// The file changes again and no watch says so: nothing is taken, the feedback line says why, and
/// the bar asks about the text that is there now.
#[gpui::test]
fn taking_the_disk_version_reads_again_when_the_file_changed_again(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    app.advance(NEXT);
    write(&project, "a third text\n");
    let mut voice = Voice::of(app);
    app.click(USE_DISK);
    assert_eq!(tab(app, "notes.txt"), mine());
    assert_eq!(notice(app), Some(Msg::DocumentsErrorConflict));
    assert_eq!(voice.said(app), refused_again());
    assert!(writes_in(app, Side::Left));
    app.click(USE_DISK);
    assert_eq!(tab(app, "notes.txt"), clean("a third text\n"));
    assert_eq!(notice(app), Some(Msg::DocumentsReloaded));
}

/// The file changes once more after it was compared, and before the tab has the text that the
/// person took. That is the text the tab knows: the next save is refused, and both texts stay.
#[gpui::test]
fn a_change_after_the_comparison_is_not_saved_over(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    hold_answers(app, true);
    app.click(USE_DISK);
    write(&project, "a third text\n");
    hold_answers(app, false);
    app.settle();
    assert_eq!(tab(app, "notes.txt"), clean("outside\n"));
    types(app, "y");
    app.press("ctrl-s");
    assert_eq!(on_disk(&project), "a third text\n");
    let marked = changed("youtside\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked);
}

/// The file holds the text that the tab knew when the person takes the disk's, and no watch says
/// so: there is nothing to take or to ask, and the draft stays.
#[gpui::test]
fn taking_the_disk_version_of_a_file_that_is_back_keeps_the_draft(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    write(&project, "alpha\n");
    app.click(USE_DISK);
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), changed("xalpha\n"));
    assert!(!app.exists(BAR));
}

/// The same bytes by then, in a file moved over the first or under a new time, are the text that
/// the person chose.
#[gpui::test]
fn taking_the_disk_version_takes_the_same_bytes_of_another_file(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    replace_outside(&project.join("notes.txt"), "outside\n");
    app.click(USE_DISK);
    assert_eq!(tab(app, "notes.txt"), clean("outside\n"));
    // The document knows the file that is there now: "Save all" compares it once, and no more.
    types(app, "y");
    app.click("code-editor-save-all");
    assert_eq!(tab(app, "notes.txt"), clean("youtside\n"));
}

/// The file was read with the text that the tab knows. Before that answer comes, another program
/// writes a third text, and the person takes the disk's version of the bar: that is refused, and
/// the older answer ends neither the mark nor the question.
#[gpui::test]
fn an_answer_older_than_a_refused_choice_changes_nothing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    app.advance(NEXT);
    hold_answers(app, true);
    writes(app, &project, "notes.txt", "alpha\n");
    app.advance(QUIET);
    answer(app);
    // What that read found is held back, and what is asked from here on is not.
    let older = app.update(|wb, _, _| wb.documents.follow.tests.late.take());
    write(&project, "a third text\n");
    let mut voice = Voice::of(app);
    app.click(USE_DISK);
    assert_eq!(tab(app, "notes.txt"), mine());
    older.expect("the read is held back").notify();
    app.settle();
    assert_eq!(tab(app, "notes.txt"), mine());
    assert_eq!(voice.said(app), refused_again());
}

/// The file changes again and is read while the person keeps their text: that answer is about the
/// tab as it was before, and the person is asked about the text that is there now.
#[gpui::test]
fn a_change_while_the_person_keeps_theirs_is_asked_about(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    hold_answers(app, true);
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    answer(app);
    app.click(KEEP_MINE);
    assert_eq!(tab(app, "notes.txt"), changed("xalpha\n"));
    hold_answers(app, false);
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), mine());
    assert!(app.exists(BAR));
    assert_eq!(on_disk(&project), "outside again\n");
}

/// Deleted, and no watch says so: there is nothing to take, the draft stays, and the tab says
/// that the file is gone.
#[gpui::test]
fn taking_the_disk_version_of_a_deleted_file_keeps_the_draft(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    app.advance(NEXT);
    std::fs::remove_file(project.join("notes.txt")).expect("another program's deletion");
    app.click(USE_DISK);
    app.advance(QUIET);
    let missing = changed("xalpha\n").saying(DocumentError::Missing);
    assert_eq!(tab(app, "notes.txt"), missing);
    assert_eq!(feedback(app), Msg::DocumentsErrorMissing);
    assert!(!app.exists(BAR));
}

/// The file becomes one that no tab can show: there is no text to choose, so the bar goes, and
/// the feedback line says that the file changed. When a text is there again, the person is asked.
#[gpui::test]
fn a_file_that_cannot_be_shown_has_no_bar(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    writes(app, &project, "notes.txt", "no text\0");
    app.advance(NEXT);
    assert!(!app.exists(BAR));
    assert_eq!(tab(app, "notes.txt"), mine());
    assert_eq!(feedback(app), Msg::DocumentsErrorConflict);
    writes(app, &project, "notes.txt", "a text again\n");
    app.advance(NEXT);
    assert!(app.exists(BAR));
    assert_eq!(feedback(app), Msg::DocumentsUnsavedChanges);
}

/// "Keep mine" is about the text the bar showed. A third one is not replaced: the save is
/// refused and the bar asks again, with no watch that says anything.
#[gpui::test]
fn a_third_version_after_keeping_mine_refuses_the_save_and_shows_the_bar_again(
    cx: &mut TestAppContext,
) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    app.click(KEEP_MINE);
    app.advance(NEXT);
    write(&project, "a third text\n");
    let mut voice = Voice::of(app);
    app.press("ctrl-s");
    // The refusal comes before the bar does, and names it once it is there.
    let refusal = DocumentError::Conflict.message();
    let said = [so(Announce::Alert, refusal), bar(Announce::Status)];
    assert_eq!(voice.said(app), said);
    assert_eq!(feedback(app), Msg::DocumentsConflictRefused);
    assert_eq!(on_disk(&project), "a third text\n");
    assert_eq!(tab(app, "notes.txt"), mine());
    assert_eq!(notice(app), Some(refusal));
    assert!(app.exists(BAR));
    stands(app);
    app.click(KEEP_MINE);
    assert_eq!(notice(app), None, "the refusal is answered");
    app.press("ctrl-s");
    assert_eq!(on_disk(&project), "xalpha\n");
}

/// A press that was on its way to the bar of the second text when a third one took its place
/// answers nothing: the person has not seen that one.
#[gpui::test]
fn an_answer_to_an_earlier_bar_does_nothing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    let id = DocumentId(current(app));
    app.update(|wb, _, cx| wb.conflict_answers(id, 1, cx));
    assert_eq!(tab(app, "notes.txt"), mine());
    app.update(|wb, _, cx| wb.conflict_answers(id, 2, cx));
    assert_eq!(tab(app, "notes.txt"), changed("xalpha\n"));
}

/// The document has another confirmed text, and no frame came since: a press that was on its way
/// is about the text before that, and changes nothing.
#[gpui::test]
fn an_answer_older_than_another_confirmed_text_does_nothing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    let id = DocumentId(current(app));
    app.update(|wb, _, cx| {
        wb.documents.registry.rebased(id, "confirmed\n".into());
        wb.conflict_answers(id, 1, cx);
    });
    let known = app.read(|wb, _| wb.documents.registry.get(id).map(|own| own.disk.clone()));
    assert_eq!(known.as_deref(), Some("confirmed\n"));
}

/// While the bar shows, every save over the file is refused, and a tab that is closed with "Save"
/// stays: the disk's text is only replaced after a choice. The refusal sends the person to the
/// bar.
#[gpui::test]
fn saving_without_choosing_is_refused(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    let mut voice = Voice::of(app);
    let refusal = Text::from(Msg::DocumentsConflictRefused);
    let line = |app: &ViewTest<Workbench>| app.read(|wb, _| wb.document_feedback());
    app.press("ctrl-s");
    assert_eq!(line(app), refusal);
    let state = app.read(|wb, _| wb.document_status().1);
    assert_eq!(state, crate::i18n::t(Msg::DocumentsConflictRefused));
    assert_eq!(voice.said(app), [so(Announce::Alert, refusal.clone())]);
    app.click("code-editor-save-all");
    let failed = save_summary(&[("notes.txt".into(), SaveStatus::Failed)]);
    let failed = failed.map(|all| Text::with(Msg::DocumentsSaveAllFailure, [all, refusal.clone()]));
    assert_eq!(Some(line(app)), failed);
    close_all(app, dialogs::SAVE);
    let stopped = close_tabs_feedback(0, 1, true, Some(&refusal));
    assert_eq!(line(app), stopped);
    save_as(app, &project.join("notes.txt"));
    test_dialogs::answer_with(Some(dialogs::SAVE));
    close_tab(app);
    test_dialogs::answer_with(None);
    assert_eq!(test_dialogs::asked().len(), 2, "only the closings asked");
    assert_eq!(on_disk(&project), "outside\n");
    assert_eq!(tab(app, "notes.txt"), mine());
    assert!(app.exists(BAR));
}

/// "Save as" to the file of another tab is refused while the bar asks. The bar has no answer to
/// that, so nothing sends the person there, not after another change of the tab's own file
/// either. A save over that file does.
#[gpui::test]
fn a_refusal_about_another_file_does_not_name_the_bar(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "README.md"));
    asks(app, &project);
    let state = |app: &ViewTest<Workbench>| app.read(|wb, _| wb.document_status().1);
    let mut voice = Voice::of(app);
    save_as(app, &project.join("README.md"));
    let elsewhere = Msg::DocumentsErrorConflict;
    assert_eq!(voice.said(app), [so(Announce::Alert, elsewhere)]);
    for text in ["outside\n", "outside again\n"] {
        writes(app, &project, "notes.txt", text);
        app.advance(NEXT);
        assert!(app.exists(BAR), "the bar still asks");
        assert_eq!(feedback(app), elsewhere, "after {text:?}");
        assert_eq!(state(app), crate::i18n::t(elsewhere), "after {text:?}");
    }
    app.press("ctrl-s");
    assert_eq!(feedback(app), Msg::DocumentsConflictRefused);
    assert_eq!(state(app), crate::i18n::t(Msg::DocumentsConflictRefused));
}

/// What "Save all" says of a refusal names the bar once it has come, and no longer once the person
/// has answered it.
#[gpui::test]
fn what_save_all_says_goes_with_the_bar(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    write(&project, "outside\n");
    app.click("code-editor-save-all");
    assert!(app.exists(BAR), "the refusal looked at the file");
    let failed = |why: Msg| {
        let all = save_summary(&[("notes.txt".into(), SaveStatus::Failed)]);
        all.map(|all| Text::with(Msg::DocumentsSaveAllFailure, [all, why.into()]))
    };
    let line = |app: &ViewTest<Workbench>| app.read(|wb, _| Some(wb.document_feedback()));
    assert_eq!(line(app), failed(Msg::DocumentsConflictRefused));
    stands(app);
    app.click(KEEP_MINE);
    assert_eq!(line(app), failed(Msg::DocumentsErrorConflict));
}

/// "Save all" stops at another tab, whose file changed too: the bar on screen is not about it.
#[gpui::test]
fn what_save_all_says_of_another_tab_does_not_name_the_bar(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let names = ["notes.txt", "README.md"];
    for name in names {
        follow(app, name);
        types(app, "x");
        writes(app, &project, name, "outside\n");
        app.advance(NEXT);
        assert!(app.exists(BAR), "the person is asked about {name}");
    }
    app.click("code-editor-save-all");
    let ends = [SaveStatus::Failed, SaveStatus::Pending];
    let all = save_summary(&[0, 1].map(|at| (names[at].to_owned(), ends[at])));
    let why = named_error(&label(&project), Msg::DocumentsErrorConflict);
    let failed = all.map(|all| Text::with(Msg::DocumentsSaveAllFailure, [all, why]));
    assert_eq!(app.read(|wb, _| Some(wb.document_feedback())), failed);
}

/// The hint of a tab says where its file is, then what the tab says of it: the bar while it asks,
/// though another tab is on screen, and "Reload from disk" without one.
#[gpui::test]
fn the_hint_of_a_tab_names_the_bar(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    let notes = DocumentId(current(app));
    let hint = |app: &ViewTest<Workbench>| {
        app.read(|wb, _| {
            let document = wb.documents.registry.get(notes).expect("the tab is open");
            wb.document_hint(document)
        })
    };
    let names = |why: Msg| TextArg::from(named_error("notes.txt", why));
    assert_eq!(hint(app), names(Msg::DocumentsConflictRefused));
    follow(app, "README.md");
    assert_eq!(hint(app), names(Msg::DocumentsConflictRefused));
    // No bar can show what is no text.
    writes(app, &project, "notes.txt", "\0");
    app.advance(NEXT);
    assert_eq!(hint(app), names(Msg::DocumentsErrorConflict));
}

/// "Save as" to another file ends the choice: both texts have a file of their own.
#[gpui::test]
fn save_as_ends_the_conflict(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    save_as(app, &project.join("copy.txt"));
    assert_eq!(tab(app, "copy.txt"), clean("xalpha\n"));
    assert!(!app.exists(BAR));
    assert_eq!(on_disk(&project), "outside\n");
    let kept = app.read(|wb, _| wb.documents.follow.conflicts());
    assert!(kept.is_empty(), "nothing is kept for a choice that is over");
}

/// The person takes their changes back while the bar shows, and the file changes once more: the
/// tab is still not replaced by itself, since the changes are one redo away. The choice then
/// has the text that is in the tab.
#[gpui::test]
fn a_draft_taken_back_still_waits_for_the_choice(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    app.press("ctrl-z");
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    let back = clean("alpha\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), back);
    assert!(app.exists(BAR));
    app.press("ctrl-y");
    assert_eq!(tab(app, "notes.txt"), mine());
    app.press("ctrl-z");
    app.click(KEEP_MINE);
    assert_eq!(tab(app, "notes.txt"), changed("alpha\n"));
    app.press("ctrl-s");
    assert_eq!(on_disk(&project), "alpha\n");
}

/// The person types the very text that the disk holds, then keeps theirs: the two are one, and
/// nothing is left to save. The tab is like that file from then on, without its byte order mark.
#[gpui::test]
fn keeping_the_same_text_leaves_nothing_to_save(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    std::fs::write(project.join("notes.txt"), "\u{feff}alpha\n").expect("the project's file");
    follow(app, "notes.txt");
    types(app, "x");
    writes(app, &project, "notes.txt", "xyalpha\n");
    app.advance(QUIET);
    app.type_text("y");
    assert!(app.exists(BAR));
    stands(app);
    assert_eq!(copies(app), ["xyalpha\n"]);
    app.click(KEEP_MINE);
    assert_eq!(tab(app, "notes.txt"), clean("xyalpha\n"));
    assert!(copies(app).is_empty());
    app.type_text("z");
    app.press("ctrl-s");
    assert_eq!(on_disk(&project), "xyzalpha\n");
}

/// The same, but another program has put a third text there by then, and no watch said so. The
/// person's text is in the tab alone: it stays, and they are asked about the third one.
#[gpui::test]
fn keeping_the_same_text_asks_about_a_third_one(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    writes(app, &project, "notes.txt", "xyalpha\n");
    app.advance(QUIET);
    app.type_text("y");
    stands(app);
    write(&project, "a third text\n");
    let mut voice = Voice::of(app);
    app.click(KEEP_MINE);
    app.advance(NEXT);
    let marked = changed("xyalpha\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked);
    assert_eq!(voice.said(app), refused_again());
}

/// The draft keeps its own line endings and byte order mark over a text without them.
#[gpui::test]
fn a_draft_with_other_line_endings_keeps_them(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let path = project.join("notes.txt");
    std::fs::write(&path, "\u{feff}alpha\r\nbeta\r\n").expect("the project's file");
    follow(app, "notes.txt");
    types(app, "x");
    writes(app, &project, "notes.txt", "outside\nagain\n");
    app.advance(QUIET);
    stands(app);
    app.click(KEEP_MINE);
    app.press("ctrl-s");
    assert_eq!(on_disk(&project), "\u{feff}xalpha\r\nbeta\r\n");
}

/// The file is deleted while the bar shows: there is nothing to take, and the tab says so. When
/// another text comes back, the person is asked again.
#[gpui::test]
fn a_file_deleted_while_the_bar_shows_says_it_is_missing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    deletes(app, &project, "notes.txt");
    app.advance(NEXT);
    app.advance(QUIET);
    assert!(!app.exists(BAR));
    let missing = changed("xalpha\n").saying(DocumentError::Missing);
    assert_eq!(tab(app, "notes.txt"), missing);
    assert_eq!(feedback(app), Msg::DocumentsErrorMissing);
    writes(app, &project, "notes.txt", "back again\n");
    app.advance(QUIET);
    assert_eq!(tab(app, "notes.txt"), mine());
    assert!(app.exists(BAR));
}

/// A document whose last save could not be confirmed has no bar: neither answer would be about
/// a known text. The person's own reload settles it.
#[gpui::test]
fn an_uncertain_document_has_no_bar(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    let id = DocumentId(current(app));
    app.update(|wb, _, cx| {
        let lost = Msg::DocumentsErrorUnconfirmed;
        let registry = &mut wb.documents.registry;
        registry.set_error(id, DocumentError::Unconfirmed, lost);
        cx.notify();
    });
    assert!(!app.exists(BAR));
    app.update(|wb, _, cx| wb.conflict_answers(id, 1, cx));
    let uncertain = changed("xalpha\n").saying(DocumentError::Unconfirmed);
    assert_eq!(tab(app, "notes.txt"), uncertain);
}

/// While an operation holds the documents, both buttons are disabled and act on nothing; a
/// change that comes meanwhile is asked about when it ends.
#[gpui::test]
fn the_choice_waits_while_something_holds_the_documents(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    app.click("code-editor-save-as");
    for button in [USE_DISK, KEEP_MINE] {
        assert!(
            element(app, button).states.contains(&"disabled"),
            "{button}"
        );
        app.click(button);
    }
    // Nor does a press that was on its way.
    let id = DocumentId(current(app));
    app.update(|wb, _, cx| wb.conflict_answers(id, 1, cx));
    assert_eq!(tab(app, "notes.txt"), mine());
    let mut voice = Voice::of(app);
    app.elapse(Duration::from_millis(REST));
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    assert_eq!(voice.said(app), []);
    app.cx().simulate_new_path_selection(|_| None);
    app.settle();
    assert_eq!(voice.said(app), [bar(Announce::Status)]);
    assert_eq!(tab(app, "notes.txt"), mine());
}

/// A change and a key while the disk's text is on its way to the tab: the editor takes no key
/// then, and the change is seen after.
#[gpui::test]
fn a_change_while_the_disk_version_is_taken_is_seen_after(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    hold(app, true);
    app.click(USE_DISK);
    app.click(&format!("editor-left-{}", current(app)));
    app.type_text("y");
    assert_eq!(tab(app, "notes.txt"), mine(), "no key is taken now");
    writes(app, &project, "notes.txt", "outside again\n");
    hold(app, false);
    app.advance(NEXT);
    assert_eq!(
        tab(app, "notes.txt"),
        mine(),
        "the text is another one by now"
    );
    app.click(USE_DISK);
    assert_eq!(tab(app, "notes.txt"), clean("outside again\n"));
}

/// Text that the input method has not finished is the person's: "Keep mine" leaves it as it is,
/// and it goes with the draft when they take the disk's.
#[gpui::test]
fn unfinished_input_text_goes_with_the_draft(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    composes(app, 0..0, "k");
    app.click(KEEP_MINE);
    finishes(app);
    assert_eq!(tab(app, "notes.txt"), changed("kxalpha\n"));
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    stands(app);
    composes(app, 0..0, "k");
    app.click(USE_DISK);
    finishes(app);
    assert_eq!(tab(app, "notes.txt"), clean("outside again\n"));
}

/// With the bar on screen the window is at rest: no frame and no timer. A report about the text
/// already asked about is one look and no read.
#[gpui::test]
fn a_window_that_waits_for_the_choice_is_at_rest(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    // The caret's blink goes with the focus, and with it what the steps so far left behind.
    app.deactivate();
    app.fire_timers();
    assert_at_rest(app, &[]);
    let ((looks, reads), frames) = (work(app), app.frames_requested());
    reports(app, &[(What::Modified, "notes.txt")]);
    app.elapse(NEXT);
    assert_eq!(work(app), (looks + 1, reads), "the text asked about");
    // Written again with the same bytes: it is read, and nothing on screen changes.
    writes(app, &project, "notes.txt", "outside\n");
    app.elapse(NEXT);
    assert_eq!(work(app), (looks + 2, reads + 1));
    assert_eq!(app.frames_requested(), frames);
    // With the third of these steps the project memory's tick comes, which the check counts from.
    app.elapse(NEXT);
    assert_at_rest(app, &[]);
}

/// The first answer says after its name what it discards, and the second has nothing to add: in
/// both languages, and when the language changes while the bar shows.
#[gpui::test]
fn the_first_answer_says_what_it_discards_in_both_languages(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    asks(app, &project);
    for (preference, locale) in [
        (Preference::PtBr, Locale::PtBr),
        (Preference::En, Locale::En),
    ] {
        app.update(|wb, _, cx| wb.set_language(preference, cx));
        app.settle();
        let text = |msg: Msg| Some(geppio_i18n::text(locale, msg));
        let message = element(app, MESSAGE);
        assert_eq!(message.name.as_deref(), text(Msg::DocumentsConflictChanged));
        let first = element(app, USE_DISK);
        assert_eq!(first.name.as_deref(), text(Msg::DocumentsConflictUseDisk));
        let discards = text(Msg::DocumentsConflictUseDiskHint);
        assert_eq!(first.description.as_deref(), discards);
        let second = element(app, KEEP_MINE);
        assert_eq!(second.name.as_deref(), text(Msg::DocumentsConflictKeepMine));
        assert_eq!(second.description, None);
    }
}
