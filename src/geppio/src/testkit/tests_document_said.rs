//! What a screen reader says of the open files ([`crate::said`]): why something was refused, at
//! once; that a save ended, or that a file was reloaded, after what is being said; what a tab says
//! of its file, when that happens, with the file's name, or when the person comes to the tab. The
//! state of the document, which changes with every key and every tab, is only read, as the whole
//! feedback line is.
use std::slice::from_ref;
use std::time::Duration;

use geppio_app_core::questions::test_dialogs;
use geppio_core::document::groups::{Side, close_tabs_feedback};
use geppio_core::document::registry::{DocumentId, SaveStatus, named_error};
use geppio_core::document::session::DRAFT_REFUSED;
use geppio_core::document::{DocumentError, SESSION_COUNT, dialogs};
use geppio_core::explorer::write::{Mutation, NOT_OPENED_BECAUSE};
use geppui::Announce;
use geppui::testing::ViewTest;
use gpui::{SharedString, TestAppContext};

use super::tests_document_follow::{NEXT, QUIET, deletes, follow, types, writes};
use super::tests_explorer::{open_project, row_of};
use super::tests_explorer_saved::{close_tab, current, rename_to};
use super::tests_said::{Said, Voice, says, so};
use crate::document_follow::REST;
use crate::i18n::{Msg, Text};
use crate::said::{Notice, SAID_AFTER};
use crate::workbench::Workbench;

const SAVED: Msg = Msg::DocumentsFeedbackSaved;

/// The feedback line's words. It is never without them, and is only read.
fn line(app: &mut ViewTest<Workbench>) -> SharedString {
    let (how, words) = says(app, "code-editor-feedback").expect("the editor's line");
    assert_eq!(how, Announce::Quiet, "{words}");
    words
}

/// The words of `message`.
fn words(message: impl Into<Text>) -> SharedString {
    so(Announce::Quiet, message).1
}

/// `message` about the file `name`, after what is being said.
fn about(name: &str, message: Msg) -> Said {
    so(Announce::Status, named_error(name, message))
}

/// Closes every tab, and answers each question about a draft with `answer`.
pub(super) fn close_all(app: &mut ViewTest<Workbench>, answer: usize) {
    test_dialogs::answer_with(Some(answer));
    app.click("code-editor-tabs");
    app.click("organize-close-all");
    test_dialogs::answer_with(None);
}

/// Of a document's states only one is news: that its save ended. The same words show for a file
/// that opened, for a tab that comes on screen and for changes taken back.
#[gpui::test]
fn the_end_of_a_save_is_said_and_no_other_state(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let mut voice = Voice::of(app);
    app.click(&row_of(app, "README.md"));
    let readme = current(app);
    app.click(&row_of(app, "notes.txt"));
    let notes = current(app);
    assert_eq!(line(app), words(SAVED));
    types(app, "x");
    assert_eq!(line(app), words(Msg::DocumentsUnsavedChanges));
    app.press("ctrl-z");
    for tab in [readme, notes] {
        app.click(&format!("document-tab-{tab}"));
        assert_eq!(line(app), words(SAVED), "{tab}");
    }
    assert_eq!(voice.said(app), []);
    // Each save is said, with the same words too.
    for _ in 0..2 {
        types(app, "x");
        app.press("ctrl-s");
        assert_eq!(voice.said(app), [so(Announce::Status, SAVED)]);
    }
    // A save that the person gave up is none: the words are there from the one before.
    app.click("code-editor-save-as");
    app.cx().simulate_new_path_selection(|_| None);
    app.settle();
    assert_eq!(line(app), words(SAVED));
    assert_eq!(voice.said(app), []);
    // Another message that took the line while the save ran is said as it ends, in its place; one
    // that was said already leaves nothing to say.
    let copied = Msg::DocumentsDraftCopied;
    let news = so(Announce::Status, copied);
    for (name, notice, said) in [
        ("copy.txt", Notice::done(copied), vec![news]),
        ("again.txt", Notice::shown(copied), Vec::new()),
    ] {
        app.click("code-editor-save-as");
        app.update(|wb, _, cx| {
            wb.documents.notice = Some(notice);
            cx.notify();
        });
        app.settle();
        assert_eq!(voice.said(app), [], "{name}");
        let copy = project.join(name);
        app.cx().simulate_new_path_selection(|_| Some(copy));
        app.settle();
        assert_eq!(voice.said(app), said, "{name}");
    }
}

/// Why a file did not open, and that a draft was copied. The button beside the words is no part
/// of them.
#[gpui::test]
fn a_refusal_is_said_at_once_and_a_result_after(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let mut voice = Voice::of(app);
    std::fs::write(project.join("README.md"), "\0").expect("no text any more");
    for _ in 0..2 {
        app.click(&row_of(app, "README.md"));
        let refusal = DocumentError::Unsupported.message();
        assert_eq!(voice.said(app), [so(Announce::Alert, refusal)]);
        assert_eq!(line(app), words(refusal));
    }
    app.click("code-editor-save");
    deletes(app, &project, "notes.txt");
    app.advance(NEXT);
    app.advance(QUIET);
    let copy = "code-editor-copy-draft";
    let (text, button) = (app.bounds("code-editor-feedback"), app.bounds(copy));
    assert!(text.right() <= button.left(), "{text:?} {button:?}");
    voice.said(app);
    app.click(copy);
    let copied = Msg::DocumentsDraftCopied;
    assert_eq!(voice.said(app), [so(Announce::Status, copied)]);
}

/// Another program writes the file on screen, takes it away and brings it back: the text that was
/// taken and that the file is gone are said, after what is being said, since the person asked for
/// neither. With the file back the words of its last save show again, and nothing is said.
#[gpui::test]
fn what_happens_to_the_file_on_screen_is_said_as_it_happens(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "README.md");
    follow(app, "notes.txt");
    let mut voice = Voice::of(app);
    writes(app, &project, "notes.txt", "alpha and more\n");
    app.advance(QUIET);
    let reloaded = about("notes.txt", Msg::DocumentsReloaded);
    assert_eq!(voice.said(app), from_ref(&reloaded));
    // A program that goes on writing is not said each time, however long it does.
    for n in 1..=12 {
        writes(app, &project, "notes.txt", &"more\n".repeat(n));
        app.advance(NEXT);
        assert_eq!(line(app), words(Msg::DocumentsReloaded));
    }
    assert!(Duration::from_millis(REST) < 12 * NEXT);
    assert_eq!(voice.said(app), []);
    app.elapse(Duration::from_millis(REST));
    // The line keeps a word of something else, and the reload is said all the same.
    app.update(|wb, _, _| wb.documents.notice = Some(Notice::shown(Msg::SearchUnavailable)));
    writes(app, &project, "notes.txt", "alpha and still more\n");
    app.advance(NEXT);
    assert_eq!(line(app), words(Msg::SearchUnavailable));
    assert_eq!(voice.said(app), [reloaded]);
    app.update(|wb, _, _| wb.documents.notice = None);
    // A file that is not on screen changes without a word.
    writes(app, &project, "README.md", "another text\n");
    app.advance(NEXT);
    deletes(app, &project, "notes.txt");
    app.advance(NEXT);
    app.advance(QUIET);
    let gone = DocumentError::Missing.message();
    assert_eq!(voice.said(app), [about("notes.txt", gone)]);
    writes(app, &project, "notes.txt", "alpha and still more\n");
    app.advance(QUIET);
    assert_eq!(line(app), words(SAVED));
    assert_eq!(voice.said(app), []);
}

/// What a tab says of its file while another one is on screen is said when the person comes to it,
/// each time.
#[gpui::test]
fn a_tab_says_what_is_wrong_when_the_person_comes_to_it(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let notes = current(app);
    follow(app, "README.md");
    let readme = current(app);
    let mut voice = Voice::of(app);
    deletes(app, &project, "notes.txt");
    app.advance(NEXT);
    app.advance(QUIET);
    assert_eq!(voice.said(app), []);
    let gone = so(Announce::Status, DocumentError::Missing.message());
    for _ in 0..2 {
        app.click(&format!("document-tab-{notes}"));
        assert_eq!(voice.said(app), from_ref(&gone));
        app.click(&format!("document-tab-{readme}"));
        assert_eq!(voice.said(app), []);
    }
    // The other tab closes, which brings this one.
    close_tab(app);
    assert_eq!(current(app), notes);
    assert_eq!(voice.said(app), [gone]);
}

/// The disk's answer comes between the click on a tab and the next frame: what the tab says is
/// said once, with the file's name.
#[gpui::test]
fn what_the_disk_has_just_said_is_not_said_by_the_tab_too(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let notes = DocumentId(current(app));
    follow(app, "README.md");
    deletes(app, &project, "notes.txt");
    app.advance(NEXT);
    app.advance(QUIET);
    let mut voice = Voice::of(app);
    let gone = DocumentError::Missing.message();
    app.update(|wb, _, cx| {
        wb.documents_view(Some(notes), cx);
        wb.disk_tell(notes, Announce::Status, gone, cx);
    });
    app.settle();
    assert_eq!(voice.said(app), [about("notes.txt", gone)]);
}

/// An operation brings a tab on screen: what the tab says of its file waits for the end, and
/// comes after what became of the operation.
#[gpui::test]
fn a_tab_that_an_operation_brings_waits_for_its_end(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "README.md");
    let readme = current(app);
    follow(app, "notes.txt");
    let notes = current(app);
    types(app, "x");
    deletes(app, &project, "notes.txt");
    app.advance(NEXT);
    app.advance(QUIET);
    app.click(&format!("document-tab-{readme}"));
    let mut voice = Voice::of(app);
    close_all(app, dialogs::CANCEL);
    assert_eq!(current(app), notes);
    let gone = so(Announce::Status, DocumentError::Missing.message());
    assert_eq!(voice.said(app), [(Announce::Status, line(app)), gone]);
}

/// Both files are gone: only the tab on screen says so.
#[gpui::test]
fn a_tab_out_of_sight_says_nothing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    follow(app, "README.md");
    let mut voice = Voice::of(app);
    let gone = about("README.md", DocumentError::Missing.message());
    for (name, said) in [("README.md", vec![gone]), ("notes.txt", Vec::new())] {
        deletes(app, &project, name);
        app.advance(NEXT);
        app.advance(QUIET);
        assert_eq!(voice.said(app), said, "{name}");
    }
}

/// What became of several documents or tabs is one message: with a refusal in it, it is said as
/// one, and the bar that the refusal brings has its turn after it.
#[gpui::test]
fn the_outcome_of_several_documents_is_said_by_its_refusal(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let mut voice = Voice::of(app);
    types(app, "x");
    app.click("code-editor-save-all");
    assert_eq!(voice.said(app), [(Announce::Status, line(app))]);
    types(app, "y");
    close_all(app, dialogs::CANCEL);
    assert_eq!(voice.said(app), [(Announce::Status, line(app))]);
    // The file changed on the disk: neither order writes over it. The first one says so before the
    // bar comes, and its line sends the person to the bar from then on.
    std::fs::write(project.join("notes.txt"), "outside\n").expect("another program's change");
    close_all(app, dialogs::SAVE);
    let stopped = |why: Msg| words(close_tabs_feedback(0, 1, true, Some(&why.into())));
    let refused = (Announce::Alert, stopped(DocumentError::Conflict.message()));
    let bar = about("notes.txt", Msg::DocumentsConflictChanged);
    assert_eq!(voice.said(app), [refused, bar]);
    assert_eq!(line(app), stopped(Msg::DocumentsConflictRefused));
    app.click("code-editor-save-all");
    assert_eq!(voice.said(app), [(Announce::Alert, line(app))]);
}

/// What does not open is said once, wherever it shows: a file that was just created, by the
/// Explorer with what became of the write; a file of Quick Open and a result of the search, by the
/// editor's line.
#[gpui::test]
fn why_a_file_did_not_open_is_said_once(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    for _ in 0..SESSION_COUNT {
        app.click("code-editor-new");
    }
    let full = DocumentError::Limit.message();
    let mut voice = Voice::of(app);
    app.update(|wb, window, cx| {
        wb.explorer_prompt(Mutation::CreateFile, None, window, cx);
        let field = &wb.explorer.form_field;
        field.update(cx, |field, cx| field.set_text("new.txt", cx));
    });
    app.click("explorer-name-submit");
    let created = says(app, "explorer-write-feedback").expect("the Explorer's notice");
    assert_eq!(created.0, Announce::Quiet);
    let notice = app.read(|wb, _| wb.explorer.session().mutation_notice().map(Text::msg));
    assert_eq!(notice, Some(NOT_OPENED_BECAUSE));
    assert!(created.1.contains(&*words(full)), "{}", created.1);
    assert_eq!(voice.said(app), [(Announce::Status, created.1)]);
    assert_eq!(line(app), words(full));
    // Quick Open.
    app.click("code-quick-open");
    app.type_text("notes");
    app.advance(SAID_AFTER);
    voice.said(app);
    app.click("quick-open-row-0");
    let refusal = so(Announce::Alert, full);
    assert_eq!(voice.said(app), from_ref(&refusal));
    let shown = says(app, "quick-open-status");
    assert_eq!(shown, Some(so(Announce::Quiet, full)));
    app.press("escape");
    // The search.
    app.click("code-activity-search");
    app.click("code-search-query");
    app.type_text("alpha");
    app.press("enter");
    app.advance(QUIET);
    voice.said(app);
    app.click("code-search-result-0");
    assert_eq!(voice.said(app), [refusal]);
    let shown = says(app, "code-search-feedback");
    assert_eq!(shown, Some(so(Announce::Quiet, full)));
}

/// "Save" answered as the tab closes: no line says any more that the save ended.
#[gpui::test]
fn a_save_as_the_tab_closes_is_said_with_the_file_s_name(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    let mut voice = Voice::of(app);
    test_dialogs::answer_with(Some(dialogs::SAVE));
    close_tab(app);
    test_dialogs::answer_with(None);
    let text = std::fs::read_to_string(project.join("notes.txt")).expect("the saved file");
    assert_eq!(text, "xalpha\n");
    assert!(app.read(|wb, _| wb.documents.current_id().is_none()));
    assert_eq!(
        voice.said(app),
        [about("notes.txt", SaveStatus::Saved.label())]
    );
}

/// A blank that is no space has a mark in code, where it does something else than a space, and none in
/// prose. Which of them a document is goes by its name, also by one that it gets while it is open.
#[gpui::test]
fn a_blank_that_is_no_space_has_a_mark_but_in_prose(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let text = "rm\u{a0}-r\n";
    std::fs::write(project.join("notes.txt"), text).expect("a file of the test project");
    follow(app, "notes.txt");
    let shown = |app: &mut ViewTest<Workbench>| {
        let id = app.read(|wb, _| wb.documents.current_id());
        let id = id.expect("an open document").0;
        let editor = format!("editor-{:?}-{id}", Side::Left).to_lowercase();
        let all = app.elements().into_iter();
        all.filter(|own| own.id == editor).find_map(|own| own.value)
    };
    assert_eq!(shown(app).as_deref(), Some("rm\u{a0}-r"));
    rename_to(app, "notes.ps1");
    app.advance(QUIET);
    assert_eq!(shown(app).as_deref(), Some("rm\u{fffd}-r"));
    rename_to(app, "notes.MD");
    app.advance(QUIET);
    assert_eq!(shown(app).as_deref(), Some("rm\u{a0}-r"));
    let kept = std::fs::read_to_string(project.join("notes.MD")).expect("the file");
    assert_eq!(kept, text, "a mark is never in the text");
}

/// A text that is too large for a tab: each key is refused, which is said once, and again after a
/// change that was accepted.
#[gpui::test]
fn a_refused_change_is_said_once(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let full = "x".repeat(geppio_fs::limits::DOCUMENT);
    std::fs::write(project.join("notes.txt"), full).expect("a file of the test project");
    follow(app, "notes.txt");
    let mut voice = Voice::of(app);
    let refused = so(Announce::Alert, DRAFT_REFUSED);
    for _ in 0..2 {
        types(app, "a");
        assert_eq!(voice.said(app), from_ref(&refused));
        app.type_text("bc");
        assert_eq!(voice.said(app), []);
        assert_eq!(line(app), words(DRAFT_REFUSED));
        app.press("delete");
        app.type_text("d");
        assert_eq!(voice.said(app), [], "there is room for one");
    }
}
