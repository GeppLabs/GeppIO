//! A file that changes outside while the person does something with its tab: types, saves,
//! picks a name, reloads, closes the tab or the window. In every order, no character that the
//! person typed is lost, and an answer that comes late is asked again.
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use geppio_core::document::DocumentError;
use geppio_core::document::registry::DocumentId;
use geppio_platform::watch::{Reach, What};
use geppui::testing::ViewTest;
use gpui::{EntityInputHandler as _, TestAppContext};

use super::tests_document_follow::{
    NEXT, QUIET, Tab, changed, clean, deletes, feedback, follow, notice, reports, tab, types,
    watched, work, writes,
};
use super::tests_explorer::{open_project, row_of};
use super::tests_explorer_saved::{close_tab, current, rename_to, save_as};
use super::tests_rest::assert_at_rest;
use crate::document_text::test_dialogs;
use crate::i18n::Msg;
use crate::workbench::Workbench;

/// Holds every look and every read back before it starts, or lets them run again.
pub(super) fn hold(app: &mut ViewTest<Workbench>, held: bool) {
    app.update(|wb, _, _| {
        let gate = &mut wb.documents.follow.tests.gate;
        let before = std::mem::replace(gate, held.then(Arc::default));
        // The one that is held back runs.
        before.into_iter().for_each(|gate| gate.notify());
    });
}

/// Lets the look or the read that is held back run, and holds the next one.
fn step(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, _| {
        let gate = wb.documents.follow.tests.gate.as_ref();
        gate.expect("they are held back").notify();
    });
}

/// Holds back what every look and every read found, before it is an answer, or lets it go on.
pub(super) fn hold_answers(app: &mut ViewTest<Workbench>, held: bool) {
    app.update(|wb, _, _| {
        let late = &mut wb.documents.follow.tests.late;
        let before = std::mem::replace(late, held.then(Arc::default));
        before.into_iter().for_each(|late| late.notify());
    });
}

/// Lets the answer that is held back go on, and holds the next one.
pub(super) fn answer(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, _| {
        let late = wb.documents.follow.tests.late.as_ref();
        late.expect("they are held back").notify();
    });
}

/// A key goes in before the look, during it, or while the file is read: each time the draft
/// stays, and the tab says that the file changed.
#[gpui::test]
fn a_key_typed_while_the_file_is_read_wins(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let mut text = "alpha\n".to_owned();
    for steps in 0..3 {
        let (looks, reads) = work(app);
        hold(app, true);
        let outside = format!("{text}outside\n");
        writes(app, &project, "notes.txt", &outside);
        if steps > 0 {
            app.advance(NEXT);
            assert_eq!(work(app), (looks + 1, reads), "it is looked at");
        }
        if steps > 1 {
            step(app);
            assert_eq!(work(app), (looks + 1, reads + 1), "it is read");
        }
        types(app, "x");
        hold(app, false);
        app.advance(NEXT);
        let marked = changed(&format!("x{text}")).saying(DocumentError::Conflict);
        assert_eq!(tab(app, "notes.txt"), marked, "after {steps} steps");
        // The person takes the change back, then the file's text.
        app.press("ctrl-z");
        app.click("code-editor-reload");
        assert_eq!(tab(app, "notes.txt"), clean(&outside));
        text = outside;
    }
}

/// The person takes their changes back, perhaps only to compare: a tab that said that its file
/// changed, by itself or because a save was refused, keeps its text, and the changes are one
/// redo away. "Reload from disk" takes the file's text, with no question: nothing is unsaved.
#[gpui::test]
fn a_marked_tab_without_changes_waits_for_the_person(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let waits = |app: &mut ViewTest<Workbench>, known: &str| {
        let marked = |tab: Tab| tab.saying(DocumentError::Conflict);
        assert_eq!(tab(app, "notes.txt"), marked(clean(known)));
        app.press("ctrl-y");
        assert_eq!(tab(app, "notes.txt"), marked(changed(&format!("x{known}"))));
        app.press("ctrl-z");
    };
    types(app, "x");
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(NEXT);
    app.press("ctrl-z");
    let (_, reads) = work(app);
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    assert_eq!(work(app).1, reads + 1, "it is read again");
    waits(app, "alpha\n");
    app.advance(Duration::from_secs(1));
    let (looks, _) = work(app);
    app.deactivate();
    app.activate();
    let asked = (looks + 1, reads + 1);
    assert_eq!(work(app), asked, "the text that the tab asks about");
    waits(app, "alpha\n");
    app.click("code-editor-reload");
    assert!(test_dialogs::asked().is_empty());
    assert_eq!(tab(app, "notes.txt"), clean("outside again\n"));
    // The save finds the change before any look does.
    types(app, "x");
    std::fs::write(project.join("notes.txt"), "a third text\n").expect("another change");
    app.press("ctrl-s");
    app.press("ctrl-z");
    reports(app, &[(What::Modified, "notes.txt")]);
    app.advance(NEXT);
    waits(app, "outside again\n");
}

/// The file changes once more after it was read and before the answer comes: the answer is the
/// older text, and the report has the file looked at again, with no other one. Neither that nor
/// the window's activation starts a second look beside the first.
#[gpui::test]
fn a_change_while_the_file_is_read_asks_for_another_look(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let (looks, reads) = work(app);
    hold_answers(app, true);
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(QUIET);
    answer(app);
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    app.deactivate();
    app.activate();
    assert_eq!(work(app), (looks + 1, reads + 1), "it is still read");
    hold_answers(app, false);
    app.settle();
    assert_eq!(tab(app, "notes.txt"), clean("outside\n"), "the older text");
    app.advance(NEXT);
    assert_eq!(work(app), (looks + 2, reads + 2));
    assert_eq!(tab(app, "notes.txt"), clean("outside again\n"));
}

/// A key that comes right after the text was taken goes into the new text.
#[gpui::test]
fn a_key_typed_after_the_reload_changes_the_new_text(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    app.press("ctrl-z");
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(QUIET);
    app.type_text("y");
    assert_eq!(tab(app, "notes.txt"), changed("youtside\n"));
}

/// The input method of the system puts `text` in the place of `range` in the active document and
/// goes on: another letter may still change it.
pub(super) fn composes(app: &mut ViewTest<Workbench>, range: Range<usize>, text: &str) {
    let id = DocumentId(current(app));
    app.update(|wb, window, cx| {
        let view = wb.documents.any_view(id).cloned().expect("an editor");
        view.update(cx, |view, cx| {
            view.replace_and_mark_text_in_range(Some(range), text, None, window, cx);
        });
    });
}

/// The input method leaves its text as it is.
pub(super) fn finishes(app: &mut ViewTest<Workbench>) {
    let id = DocumentId(current(app));
    app.update(|wb, window, cx| {
        let view = wb.documents.any_view(id).cloned().expect("an editor");
        view.update(cx, |view, cx| view.unmark_text(window, cx));
    });
}

/// Text that the input method has not finished counts as typed, even while it is the file's own
/// text: nothing is replaced under it. When it is finished, the tab is like any other.
#[gpui::test]
fn unfinished_input_text_counts_as_typed(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    app.click(&format!("editor-left-{}", current(app)));
    composes(app, 0..5, "alpha");
    assert_eq!(tab(app, "notes.txt"), clean("alpha\n"));
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), clean("alpha\n"), "it waits");
    finishes(app);
    assert_eq!(tab(app, "notes.txt"), clean("outside\n"));
    composes(app, 0..0, "x");
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), changed("xoutside\n"), "it waits");
    finishes(app);
    let marked = changed("xoutside\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked);
}

/// The input method starts while the file is looked at or read: what was found is dropped, and
/// the file is looked at again when the text is finished.
#[gpui::test]
fn input_that_starts_during_a_read_counts_as_typed(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    app.click(&format!("editor-left-{}", current(app)));
    let mut text = "alpha\n".to_owned();
    for read in [false, true] {
        hold_answers(app, true);
        let outside = format!("{text}outside\n");
        writes(app, &project, "notes.txt", &outside);
        app.advance(NEXT);
        if read {
            answer(app);
        }
        let (looks, reads) = work(app);
        // A word is taken back to be converted: the text is still the file's.
        composes(app, 0..5, "alpha");
        hold_answers(app, false);
        app.advance(NEXT);
        assert_eq!(tab(app, "notes.txt"), clean(&text), "it waits");
        assert_eq!(work(app), (looks, reads), "nothing is looked at meanwhile");
        finishes(app);
        app.advance(NEXT);
        assert_eq!(tab(app, "notes.txt"), clean(&outside));
        assert_eq!(work(app), (looks + 1, reads + 1));
        text = outside;
    }
}

/// While the person picks a name for "Save as", nothing is looked at and no timer waits for it;
/// once the picker closes, the file is.
#[gpui::test]
fn a_change_during_a_save_waits_for_its_end(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let before = work(app);
    app.click("code-editor-save-as");
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(NEXT);
    // What the steps so far left behind.
    app.fire_timers();
    assert_at_rest(app, &[]);
    assert_eq!(work(app), before);
    assert_eq!(tab(app, "notes.txt"), clean("alpha\n"));
    // The person closes the picker without a name.
    app.cx().simulate_new_path_selection(|_| None);
    app.settle();
    assert_eq!(tab(app, "notes.txt"), clean("outside\n"));
    // The same with a change in the tab, which goes to the file that is picked.
    types(app, "x");
    app.click("code-editor-save-as");
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    let copy = project.join("copy.txt");
    app.cx().simulate_new_path_selection(|_| Some(copy));
    app.settle();
    app.advance(NEXT);
    assert_eq!(tab(app, "copy.txt"), clean("xoutside\n"));
    let other = std::fs::read_to_string(project.join("notes.txt"));
    assert_eq!(other.expect("the other's file"), "outside again\n");
}

/// The file is looked at, or read, when the person saves: the answer is about the file before
/// the save, and it is dropped.
#[gpui::test]
fn an_answer_from_before_a_save_is_asked_again(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    for read in [false, true] {
        let (looks, _) = work(app);
        hold(app, true);
        // The same bytes under a new time are different to a look, and no conflict to a read.
        let known = std::fs::read_to_string(project.join("notes.txt")).expect("the file");
        writes(app, &project, "notes.txt", &known);
        app.advance(QUIET);
        if read {
            step(app);
        }
        save_as(app, &project.join(format!("copy-{read}.txt")));
        hold(app, false);
        app.advance(NEXT);
        assert!(work(app).0 > looks + 1, "looked at again");
        assert_eq!(tab(app, &format!("copy-{read}.txt")), clean("xalpha\n"));
        assert_eq!(notice(app), None);
        // The document is the copy's now: the file is opened again for the next round.
        app.click(&row_of(app, "notes.txt"));
        watched(app);
        types(app, "x");
    }
}

/// The person saves while the file is looked at: against what the document knew before, the
/// saved file is another one. That answer is dropped, and the file is not read.
#[gpui::test]
fn an_answer_from_before_a_plain_save_is_asked_again(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    follow(app, "notes.txt");
    for late in [false, true] {
        types(app, "x");
        let (looks, _) = work(app);
        hold(app, !late);
        hold_answers(app, late);
        reports(app, &[(What::Modified, "notes.txt")]);
        app.advance(QUIET);
        app.press("ctrl-s");
        hold(app, false);
        hold_answers(app, false);
        app.advance(NEXT);
        let draft = if late { "xxalpha\n" } else { "xalpha\n" };
        assert_eq!(tab(app, "notes.txt"), clean(draft));
        assert_eq!(work(app), (looks + 2, 0), "looked at again, not read");
        assert_eq!(notice(app), None);
    }
}

/// The file is looked at, or read, and found as the tab knows it. Before that answer comes, another
/// program changes the file and the person's save is refused: the older answer takes nothing
/// back, and the changes are protected.
#[gpui::test]
fn an_answer_older_than_a_refusal_changes_nothing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    for read in [false, true] {
        types(app, "x");
        hold_answers(app, true);
        if read {
            // The same bytes under a new time: only a read finds them.
            writes(app, &project, "notes.txt", "alpha\n");
        } else {
            reports(app, &[(What::Modified, "notes.txt")]);
        }
        app.advance(NEXT);
        if read {
            answer(app);
        }
        let known = work(app);
        std::fs::write(project.join("notes.txt"), "outside\n").expect("another change");
        app.press("ctrl-s");
        app.press("ctrl-z");
        let marked = || clean("alpha\n").saying(DocumentError::Conflict);
        assert_eq!(tab(app, "notes.txt"), marked());
        assert_eq!(work(app), known, "the answer is held back");
        hold_answers(app, false);
        app.advance(NEXT);
        assert_eq!(work(app), (known.0 + 1, known.1 + 1), "it is asked again");
        assert_eq!(tab(app, "notes.txt"), marked(), "read: {read}");
        std::fs::write(project.join("notes.txt"), "alpha\n").expect("the text it had");
        app.click("code-editor-reload");
        assert_eq!(tab(app, "notes.txt"), clean("alpha\n"));
    }
}

/// The person renames the file in the tree while it is read: the answer is about the old name.
#[gpui::test]
fn an_answer_from_before_a_rename_is_asked_again(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    hold_answers(app, true);
    // The same bytes under a new time: another file to a look, and the same one to a rename.
    writes(app, &project, "notes.txt", "alpha\n");
    app.advance(QUIET);
    answer(app);
    rename_to(app, "renamed.txt");
    let (looks, reads) = work(app);
    hold_answers(app, false);
    app.advance(NEXT);
    let (looked, read) = work(app);
    assert!(looked > looks, "looked at again");
    assert_eq!(read, reads, "and the renamed file is the known one");
    assert_eq!(tab(app, "renamed.txt"), clean("alpha\n"));
    writes(app, &project, "renamed.txt", "outside\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "renamed.txt"), clean("outside\n"));
}

/// The save finds the change before the watch says so: it is refused, and the person is asked at
/// once. The report that follows changes nothing.
#[gpui::test]
fn a_save_that_finds_the_change_first_is_refused(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    std::fs::write(project.join("notes.txt"), "outside\n").expect("another program's change");
    app.press("ctrl-s");
    let marked = || changed("xalpha\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked());
    assert_eq!(notice(app), Some(Msg::DocumentsErrorConflict));
    assert!(app.exists("document-conflict-left"));
    let (looks, reads) = work(app);
    reports(app, &[(What::Modified, "notes.txt")]);
    app.advance(NEXT);
    assert_eq!(work(app), (looks + 1, reads));
    assert_eq!(tab(app, "notes.txt"), marked());
    assert_eq!(notice(app), Some(Msg::DocumentsErrorConflict), "it stays");
    let text = std::fs::read_to_string(project.join("notes.txt"));
    assert_eq!(text.expect("the other's file"), "outside\n");
}

/// The person's own reload of a marked tab, after its question: the draft goes because they
/// said so, and the file is followed as before.
#[gpui::test]
fn the_person_s_reload_settles_a_mark(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(QUIET);
    // Cancelled, then confirmed.
    app.click("code-editor-reload");
    let marked = changed("xalpha\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked);
    test_dialogs::answer_with(Some(1));
    app.click("code-editor-reload");
    test_dialogs::answer_with(None);
    assert_eq!(test_dialogs::asked().len(), 2);
    assert_eq!(tab(app, "notes.txt"), clean("outside\n"));
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), clean("outside again\n"));
}

/// The tab is closed while its file is looked at or read: the answer finds no document, and
/// nothing is left to wait for.
#[gpui::test]
fn an_answer_for_a_closed_tab_is_dropped(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    for (read, text) in [(false, "outside\n"), (true, "outside again\n")] {
        app.click(&row_of(app, "README.md"));
        follow(app, "notes.txt");
        hold(app, true);
        writes(app, &project, "notes.txt", text);
        app.advance(NEXT);
        if read {
            step(app);
        }
        close_tab(app);
        hold(app, false);
        app.advance(NEXT);
        let waits = app.read(|wb, _| wb.documents.follow.waits());
        let readme = DocumentId(current(app));
        assert_eq!(waits, [(readme, None, false)]);
        assert_eq!(tab(app, "README.md"), clean("# readme\n"));
        assert_eq!(notice(app), None);
    }
}

/// The window closes: whatever comes then is ignored, an answer on its way too. When the close
/// is given up, the file is looked at.
#[gpui::test]
fn a_change_while_the_window_closes_is_ignored(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    hold(app, true);
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(QUIET);
    let closing = |app: &mut ViewTest<Workbench>, closing: bool| {
        app.update(|wb, _, cx| {
            wb.documents.closing = closing;
            cx.notify();
        });
    };
    let marked = || changed("xalpha\n").saying(DocumentError::Conflict);
    // The answer comes during the close, and nothing is reported after it.
    closing(app, true);
    hold(app, false);
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), changed("xalpha\n"));
    closing(app, false);
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), marked(), "it is asked again");
    writes(app, &project, "notes.txt", "alpha\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), changed("xalpha\n"));
    closing(app, true);
    let before = work(app);
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    app.deactivate();
    app.activate();
    assert_eq!(work(app), before, "nothing is looked at");
    assert_eq!(tab(app, "notes.txt"), changed("xalpha\n"));
    closing(app, false);
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), marked());
}

/// A text taken from the disk starts the history again: undo and redo never bring back a text
/// that belongs to another state of the file.
#[gpui::test]
fn a_reload_starts_the_history_again(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    app.press("ctrl-s");
    types(app, "y");
    app.press("ctrl-z");
    assert_eq!(tab(app, "notes.txt"), clean("xalpha\n"));
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(NEXT);
    for key in ["ctrl-z", "ctrl-y"] {
        app.press(key);
        assert_eq!(tab(app, "notes.txt"), clean("outside\n"), "{key}");
    }
}

/// The person saves, and another program writes the file after that: its text is taken.
#[gpui::test]
fn a_change_after_a_save_is_taken(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    app.press("ctrl-s");
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), clean("outside\n"));
}

/// "Save all" with a tab whose file changed: that one is refused and keeps its text, and its
/// file keeps the other program's. The other tab is saved.
#[gpui::test]
fn save_all_does_not_write_over_a_changed_file(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "README.md");
    types(app, "y");
    follow(app, "notes.txt");
    types(app, "x");
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(NEXT);
    app.click("code-editor-save-all");
    assert_eq!(tab(app, "README.md"), clean("y# readme\n"));
    let text = std::fs::read_to_string(project.join("README.md"));
    assert_eq!(text.expect("the saved file"), "y# readme\n");
    let marked = changed("xalpha\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked);
    let text = std::fs::read_to_string(project.join("notes.txt"));
    assert_eq!(text.expect("the other's file"), "outside\n");
}

/// The project closes and its files stay open: each is followed from its own folder. A document
/// that has no file is not followed.
#[gpui::test]
fn files_are_followed_without_their_project(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    app.click("explorer-release");
    let own = app.read(|wb, _| {
        let watches = wb.documents.follow.watches().iter();
        watches
            .map(|watch| watch.folder().reach == Reach::Folder)
            .collect::<Vec<_>>()
    });
    assert_eq!(own, [true], "the file's own folder alone");
    watched(app);
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "notes.txt"), clean("outside\n"));
    app.click("code-editor-new");
    app.type_text("a draft");
    close_tab_named(app, "notes.txt");
    let follow = |app: &ViewTest<Workbench>| {
        app.read(|wb, _| {
            let follow = &wb.documents.follow;
            (follow.watches().len(), follow.waits().len())
        })
    };
    assert_eq!(follow(app), (0, 0));
}

/// Closes the tab named `name`.
fn close_tab_named(app: &mut ViewTest<Workbench>, name: &str) {
    let id = app.read(|wb, _| {
        let open = wb.documents.registry.documents();
        let document = open.iter().find(|document| document.name == name);
        document.expect("an open tab").id.0
    });
    app.click(&format!("document-tab-close-{id}"));
}

/// Once the tab says that its file is gone, "Save as" may write it where it was. Before that,
/// and when another program put a file there meanwhile, it is refused.
#[gpui::test]
fn save_as_over_a_deleted_file_s_own_path_writes_it(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let path = project.join("notes.txt");
    follow(app, "notes.txt");
    types(app, "x");
    deletes(app, &project, "notes.txt");
    save_as(app, &path);
    let marked = changed("xalpha\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "notes.txt"), marked, "the tab did not know");
    app.advance(NEXT);
    app.advance(QUIET);
    let missing = changed("xalpha\n").saying(DocumentError::Missing);
    assert_eq!(tab(app, "notes.txt"), missing);
    assert_eq!(feedback(app), Msg::DocumentsErrorMissing);
    std::fs::write(&path, "outside\n").expect("another program's file");
    save_as(app, &path);
    let text = std::fs::read_to_string(&path).expect("the other's file");
    assert_eq!(text, "outside\n");
    let marked = changed("xalpha\n").saying(DocumentError::Conflict);
    assert_eq!(
        tab(app, "notes.txt"),
        marked,
        "it says that there is another file"
    );
    deletes(app, &project, "notes.txt");
    app.advance(NEXT);
    app.advance(QUIET);
    save_as(app, &path);
    assert_eq!(tab(app, "notes.txt"), clean("xalpha\n"));
    let text = std::fs::read_to_string(&path).expect("the saved file");
    assert_eq!(text, "xalpha\n");
}
