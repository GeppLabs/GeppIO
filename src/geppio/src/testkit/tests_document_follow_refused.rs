//! An operation of the person's on a tab whose file another program changed is refused. What
//! that protects, how long the tab says it, and what a refusal about something else leaves alone.
use std::path::Path;

use geppio_app_core::questions::test_dialogs;
use geppio_core::document::DocumentError;
use geppio_core::document::dialogs;
use geppio_core::document::registry::DocumentId;
use geppio_platform::watch::What;
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::tests_document_follow::{
    NEXT, QUIET, Tab, changed, clean, deletes, follow, notice, reports, tab, types, writes,
};
use super::tests_document_follow_orders::hold;
use super::tests_explorer::{open_project, row_of};
use super::tests_explorer_saved::{close_tab, current, replace_outside, save_as};
use super::{Profile, run_command};
use crate::i18n::{Msg, Text};
use crate::workbench::Workbench;

fn notes(app: &ViewTest<Workbench>) -> Tab {
    tab(app, "notes.txt")
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).expect("another program's change");
}

/// Takes the last change of the active document back, wherever the focus is.
fn undoes(app: &mut ViewTest<Workbench>) {
    app.click(&format!("editor-left-{}", current(app)));
    app.press("ctrl-z");
}

/// Something another program does to a file.
type Does<'a> = &'a dyn Fn();

/// Whatever another program made of the file, a refused save says it, and the changes that the
/// person takes back then are still one redo away when the file is an ordinary text again.
#[gpui::test]
fn a_refused_save_protects_what_is_taken_back(cx: &mut TestAppContext) {
    use DocumentError::{Conflict, Oversized, Unavailable, Unsupported};
    let elsewhere = Profile::create();
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let (path, other) = (
        project.join("notes.txt"),
        elsewhere.0.join("other name.txt"),
    );
    let large = "x".repeat(geppio_fs::limits::DOCUMENT + 1);
    follow(app, "notes.txt");
    let link = || std::fs::hard_link(&path, &other).expect("another name");
    let delete = || std::fs::remove_file(&path).expect("another program's deletion");
    let all: [(&str, Does, DocumentError); 5] = [
        ("another text", &|| write(&path, "outside\n"), Conflict),
        ("no text", &|| write(&path, "no text\0"), Unsupported),
        ("another name", &link, Unsupported),
        ("too large", &|| write(&path, &large), Oversized),
        ("deleted", &delete, Unavailable),
    ];
    for (what, does, code) in all {
        types(app, "x");
        does();
        app.press("ctrl-s");
        assert_eq!(notes(app), changed("xalpha\n").saying(code), "{what}");
        app.press("ctrl-z");
        let _ = std::fs::remove_file(&other);
        writes(app, &project, "notes.txt", "a text again\n");
        app.advance(NEXT);
        assert_eq!(notes(app), clean("alpha\n").saying(Conflict), "{what}");
        app.press("ctrl-y");
        assert_eq!(notes(app), changed("xalpha\n").saying(Conflict), "{what}");
        // The person takes them back for good, and the file's text.
        app.press("ctrl-z");
        write(&path, "alpha\n");
        app.click("code-editor-reload");
        assert_eq!(notes(app), clean("alpha\n"), "{what}");
    }
}

/// A tab without changes has nothing to protect: its save is refused, and the look that follows
/// takes the file's text, which is what the feedback line says then.
#[gpui::test]
fn a_refused_save_of_a_tab_without_changes_protects_nothing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    write(&project.join("notes.txt"), "outside\n");
    hold(app, true);
    app.click("code-editor-save");
    let refused = clean("alpha\n").saying(DocumentError::Conflict);
    assert_eq!(notes(app), refused);
    hold(app, false);
    app.settle();
    assert_eq!(notes(app), clean("outside\n"));
    assert_eq!(notice(app), Some(Msg::DocumentsReloaded));
}

/// The save was refused because of what the file was then. When it is what the tab knows again,
/// the tab says nothing of it any more, and the save works.
#[gpui::test]
fn a_refusal_goes_when_it_is_no_longer_true(cx: &mut TestAppContext) {
    use DocumentError::{Conflict, Oversized, Unsupported};
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let path = project.join("notes.txt");
    let large = "x".repeat(geppio_fs::limits::DOCUMENT + 1);
    follow(app, "notes.txt");
    let mut known = "alpha\n".to_owned();
    for (text, code) in [
        ("outside\n", Conflict),
        ("no text\0", Unsupported),
        (large.as_str(), Oversized),
    ] {
        types(app, "x");
        let draft = format!("x{known}");
        write(&path, text);
        hold(app, true);
        app.press("ctrl-s");
        assert_eq!(notes(app), changed(&draft).saying(code), "{code:?}");
        hold(app, false);
        writes(app, &project, "notes.txt", &known);
        app.advance(NEXT);
        assert_eq!(notes(app), changed(&draft), "{code:?}");
        assert_eq!(notice(app), None, "{code:?}");
        app.press("ctrl-s");
        assert_eq!(notes(app), clean(&draft), "{code:?}");
        known = draft;
    }
}

/// A save that failed because the disk could not be used says so until another one ends well: a
/// file that is there again does not make it a save.
#[gpui::test]
fn a_failed_save_says_so_until_the_next_one(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    std::fs::remove_file(project.join("notes.txt")).expect("another program's deletion");
    app.press("ctrl-s");
    writes(app, &project, "notes.txt", "alpha\n");
    app.advance(NEXT);
    let failed = changed("xalpha\n").saying(DocumentError::Unavailable);
    assert_eq!(notes(app), failed);
    assert_eq!(notice(app), Some(Msg::DocumentsErrorUnavailable));
    app.press("ctrl-s");
    assert_eq!(notes(app), clean("xalpha\n"));
}

/// "Save as" to the file of another tab is refused, and that is nothing about this tab's file:
/// no look takes the message back, and the file is followed as before.
#[gpui::test]
fn a_refusal_about_another_file_is_not_this_one_s(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "README.md"));
    follow(app, "notes.txt");
    types(app, "x");
    // The tab says that its own file changed, then that the other one cannot be written.
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(NEXT);
    save_as(app, &project.join("README.md"));
    let refused = changed("xalpha\n").saying(DocumentError::Conflict);
    assert_eq!(notes(app), refused);
    // A look finds the same to say of this tab's own file, then that it is no longer true.
    for text in ["outside again\n", "alpha\n"] {
        writes(app, &project, "notes.txt", text);
        app.advance(NEXT);
        assert_eq!(notes(app), refused, "it is still true of the other");
        assert_eq!(notice(app), Some(Msg::DocumentsErrorConflict));
    }
    app.press("ctrl-s");
    assert_eq!(notes(app), clean("xalpha\n"));
    // Refused again with a new change, which is taken back, now by a file that no tab has and
    // that is no text: this tab's file never changed.
    types(app, "y");
    write(&project.join("data.bin"), "no text\0");
    save_as(app, &project.join("data.bin"));
    let refused = changed("yxalpha\n").saying(DocumentError::Unsupported);
    assert_eq!(notes(app), refused);
    undoes(app);
    writes(app, &project, "notes.txt", "outside again\n");
    app.advance(NEXT);
    assert_eq!(notes(app), clean("outside again\n"));
}

/// The notice of such a refusal is its only word once a look finds something else to say of the
/// tab's own file: neither a mark nor a text that is taken drops it.
#[gpui::test]
fn a_refusal_about_another_file_keeps_its_notice(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let missing = || clean("alpha\n").saying(DocumentError::Missing);
    deletes(app, &project, "notes.txt");
    app.advance(NEXT);
    app.advance(QUIET);
    assert_eq!(notes(app), missing());
    write(&project.join("data.bin"), "no text\0");
    let elsewhere = |app: &mut ViewTest<Workbench>| {
        save_as(app, &project.join("data.bin"));
        assert_eq!(notes(app).says(), Some(DocumentError::Unsupported));
        assert_eq!(notice(app), Some(Msg::DocumentsErrorUnsupported));
    };
    elsewhere(app);
    reports(app, &[(What::Removed, "notes.txt")]);
    app.advance(NEXT);
    app.advance(QUIET);
    assert_eq!(notes(app), missing(), "it is gone as before");
    assert_eq!(notice(app), Some(Msg::DocumentsErrorUnsupported));
    elsewhere(app);
    writes(app, &project, "notes.txt", "outside\n");
    app.advance(NEXT);
    assert_eq!(notes(app), clean("outside\n"));
    assert_eq!(notice(app), Some(Msg::DocumentsErrorUnsupported));
}

/// A text that is too large to be in a tab is not taken from the person, and the tab says so: a
/// look that finds the file as the tab knows it again takes back what was said of the file, also
/// in the feedback line, and not that.
#[gpui::test]
fn a_refused_text_is_not_a_word_about_the_file(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let large = "x".repeat(geppio_fs::limits::DOCUMENT + 1);
    follow(app, "notes.txt");
    let too_large = || clean("alpha\n").saying(DocumentError::Oversized);
    let says = |app: &ViewTest<Workbench>| {
        app.read(|wb, _| {
            let document = &wb.documents.registry.documents()[0];
            document.error.as_ref().map(Text::msg)
        })
    };
    writes(app, &project, "notes.txt", &large);
    app.advance(NEXT);
    assert_eq!(notes(app), too_large());
    assert_eq!(says(app), Some(Msg::DocumentsErrorOversized));
    app.click("code-editor-save");
    assert_eq!(notice(app), Some(Msg::DocumentsErrorOversized));
    let id = DocumentId(current(app));
    app.update(|wb, _, _| assert!(!wb.documents.registry.propose(id, &large)));
    writes(app, &project, "notes.txt", "alpha\n");
    app.advance(NEXT);
    assert_eq!(notes(app), too_large());
    assert_eq!(says(app), Some(Msg::DocumentsDraftRefused));
    assert_eq!(notice(app), None);
}

/// "Save as" over the tab's own path is refused while another program has the file, and
/// protects the changes like a save.
#[gpui::test]
fn a_refused_save_as_over_the_same_file_protects_too(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let path = project.join("notes.txt");
    follow(app, "notes.txt");
    for (text, code) in [
        ("outside\n", DocumentError::Conflict),
        ("no text\0", DocumentError::Unsupported),
    ] {
        types(app, "x");
        write(&path, text);
        save_as(app, &path);
        assert_eq!(notes(app), changed("xalpha\n").saying(code));
        undoes(app);
        writes(app, &project, "notes.txt", "a text again\n");
        app.advance(NEXT);
        let marked = clean("alpha\n").saying(DocumentError::Conflict);
        assert_eq!(notes(app), marked, "{code:?}");
        write(&path, "alpha\n");
        app.click("code-editor-reload");
    }
}

/// A file that may only be read is not written, by a save or by "Save as" over it. The tab says so
/// however often the file is looked at, and the changes stay protected as long.
#[gpui::test]
fn a_read_only_file_protects_the_changes(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let path = project.join("notes.txt");
    let read_only = |on: bool| run_command(&["attrib", if on { "+R" } else { "-R" }], &[&path]);
    read_only(true);
    follow(app, "notes.txt");
    for over_itself in [false, true] {
        types(app, "x");
        if over_itself {
            test_dialogs::answer_with(Some(1));
            save_as(app, &path);
            test_dialogs::answer_with(None);
        } else {
            app.press("ctrl-s");
        }
        let failed = |tab: Tab| tab.saying(DocumentError::Write);
        assert_eq!(notes(app), failed(changed("xalpha\n")), "{over_itself}");
        reports(app, &[(What::Modified, "notes.txt")]);
        app.advance(NEXT);
        assert_eq!(notes(app), failed(changed("xalpha\n")), "{over_itself}");
        undoes(app);
        read_only(false);
        writes(app, &project, "notes.txt", "outside\n");
        app.advance(NEXT);
        let marked = clean("alpha\n").saying(DocumentError::Conflict);
        assert_eq!(notes(app), marked, "{over_itself}");
        write(&path, "alpha\n");
        read_only(!over_itself);
        app.click("code-editor-reload");
        assert_eq!(notes(app), clean("alpha\n"));
    }
}

/// The person gives the changes up for the file's text, and the file is no text: the changes
/// stay, and protected like after a refused save.
#[gpui::test]
fn a_refused_reload_protects_the_changes(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    write(&project.join("notes.txt"), "no text\0");
    test_dialogs::answer_with(Some(1));
    app.click("code-editor-reload");
    test_dialogs::answer_with(None);
    let refused = changed("xalpha\n").saying(DocumentError::Unsupported);
    assert_eq!(notes(app), refused);
    undoes(app);
    writes(app, &project, "notes.txt", "a text again\n");
    app.advance(NEXT);
    let marked = clean("alpha\n").saying(DocumentError::Conflict);
    assert_eq!(notes(app), marked);
}

/// The person closes a tab with changes whose file changes under the question. "Save" is refused
/// and the tab stays; "Don't save" closes it; a cancelled question has the file looked at.
#[gpui::test]
fn a_tab_closed_while_its_file_changes_keeps_what_was_not_given_up(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    let marked = || changed("xalpha\n").saying(DocumentError::Conflict);
    write(&project.join("notes.txt"), "outside\n");
    let _ = test_dialogs::asked();
    let closes = |app: &mut ViewTest<Workbench>| {
        close_tab(app);
        assert_eq!(test_dialogs::asked().len(), 1, "the person is asked");
    };
    closes(app);
    let kept = changed("xalpha\n");
    assert_eq!(notes(app), kept, "the question was cancelled");
    reports(app, &[(What::Modified, "notes.txt")]);
    app.advance(NEXT);
    assert_eq!(notes(app), marked());
    test_dialogs::answer_with(Some(dialogs::SAVE));
    closes(app);
    assert_eq!(notes(app), marked(), "the save is refused");
    let text = std::fs::read_to_string(project.join("notes.txt"));
    assert_eq!(text.expect("the other's file"), "outside\n");
    test_dialogs::answer_with(Some(dialogs::DISCARD));
    closes(app);
    test_dialogs::answer_with(None);
    let left = app.read(|wb, _| wb.documents.registry.documents().len());
    assert_eq!(left, 0);
}

/// Another program touched the file, or put another one with the same text there, and the tab does
/// not know yet: the person's save goes over it, and nothing is said.
#[gpui::test]
fn a_save_over_a_touched_file_is_made_once_more(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let path = project.join("notes.txt");
    follow(app, "notes.txt");
    let mut known = "alpha\n".to_owned();
    for moved_over in [false, true] {
        hold(app, true);
        types(app, "x");
        let draft = format!("x{known}");
        if moved_over {
            replace_outside(&path, &known);
        } else {
            write(&path, &known);
        }
        app.press("ctrl-s");
        assert_eq!(notes(app), clean(&draft), "{moved_over}");
        assert_eq!(notice(app), None, "{moved_over}");
        let text = std::fs::read_to_string(&path).expect("the saved file");
        assert_eq!(text, draft);
        hold(app, false);
        app.advance(NEXT);
        assert_eq!(notes(app), clean(&draft), "{moved_over}");
        known = draft;
    }
}

/// Only "Save file" is made once more. "Save all", "Save as" over the same file, and the save of a
/// tab or a window that closes are refused over a touched file; the look that follows finds the
/// text that the tab knows, and the tab says nothing more.
#[gpui::test]
fn a_save_within_another_order_is_refused_over_a_touched_file(cx: &mut TestAppContext) {
    type Order<'a> = &'a dyn Fn(&mut ViewTest<Workbench>);
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let path = project.join("notes.txt");
    follow(app, "notes.txt");
    types(app, "x");
    let closes_window = |app: &mut ViewTest<Workbench>| {
        app.update(|wb, window, cx| wb.close_requested(window, cx));
        app.settle();
    };
    let orders: [(&str, Order); 4] = [
        ("all", &|app| app.click("code-editor-save-all")),
        ("as", &|app| save_as(app, &path)),
        ("the tab", &close_tab),
        ("the window", &closes_window),
    ];
    for (order, gives) in orders {
        write(&path, "alpha\n");
        hold(app, true);
        test_dialogs::answer_with(Some(dialogs::SAVE));
        gives(app);
        test_dialogs::answer_with(None);
        let refused = changed("xalpha\n").saying(DocumentError::Conflict);
        assert_eq!(notes(app), refused, "{order}");
        hold(app, false);
        app.advance(NEXT);
        assert_eq!(notes(app), changed("xalpha\n"), "{order}");
        let text = std::fs::read_to_string(&path).expect("the file of the test");
        assert_eq!(text, "alpha\n", "{order}");
    }
}

/// The window is asked to close, and the person to save: the refused save keeps the window, the
/// tab and its text.
#[gpui::test]
fn a_save_refused_at_the_window_s_close_keeps_the_window(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    types(app, "x");
    write(&project.join("notes.txt"), "outside\n");
    test_dialogs::answer_with(Some(dialogs::SAVE));
    let closed = app.update(|wb, window, cx| wb.close_requested(window, cx));
    app.settle();
    test_dialogs::answer_with(None);
    assert!(!closed);
    let marked = changed("xalpha\n").saying(DocumentError::Conflict);
    assert_eq!(notes(app), marked);
    assert!(!app.read(|wb, _| wb.documents_disabled()), "it stays open");
}

/// A tab without changes whose file was deleted has nothing unsaved: it closes without a
/// question. With "Save as" elsewhere its text is kept, and the new file is followed.
#[gpui::test]
fn a_tab_of_a_deleted_file_can_be_closed_or_saved_elsewhere(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    follow(app, "notes.txt");
    let missing = |app: &mut ViewTest<Workbench>, name: &str, text: &str| {
        deletes(app, &project, name);
        app.advance(NEXT);
        app.advance(QUIET);
        let missing = clean(text).saying(DocumentError::Missing);
        assert_eq!(tab(app, name), missing);
    };
    missing(app, "notes.txt", "alpha\n");
    save_as(app, &project.join("copy.txt"));
    assert_eq!(tab(app, "copy.txt"), clean("alpha\n"));
    assert_eq!(notice(app), None);
    writes(app, &project, "copy.txt", "outside\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "copy.txt"), clean("outside\n"));
    missing(app, "copy.txt", "outside\n");
    let _ = test_dialogs::asked();
    let closed = current(app);
    close_tab(app);
    assert!(test_dialogs::asked().is_empty());
    let left = app.read(|wb, _| wb.documents.registry.documents().len());
    assert_eq!(left, 0, "{closed}");
}
