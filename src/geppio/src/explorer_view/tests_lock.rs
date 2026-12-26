//! What the editors allow after an operation of the Explorer that ended in another way than it was
//! to: another one took its place, or the person canceled the restoration. They were locked while
//! it ran, and are not left so.
use geppio_app_core::questions::test_dialogs;
use geppio_core::apps::Experience;
use geppui::editor::Editing;
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::opening::tests::{file_of, folder, open, remembers_a_changed_file, restore, window};
use super::*;
use crate::testkit::Profile;

/// What the active document's editors allow.
fn mode(app: &ViewTest<Workbench>) -> Editing {
    app.read(|wb, cx| {
        let documents = &wb.documents;
        let editor = documents.current_id().and_then(|id| documents.any_view(id));
        editor.expect("an open document").read(cx).editing()
    })
}

/// The Workbench shows, which draws no document: a frame does not work the lock out again. The
/// person cannot go there while the name's form is open.
fn draws_no_document(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, cx| {
        wb.apps.experience = Experience::Workbench;
        cx.notify();
    });
}

fn pause(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, _| wb.explorer.listing.pause());
}

#[gpui::test]
fn a_write_that_was_superseded_unlocks_the_editors(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    open(&mut app, &project.0);
    let notes = file_of(&app, "notes.txt");
    app.update(|wb, _, cx| wb.explorer_open_file(notes, cx));
    app.settle();
    assert_eq!(mode(&app), Editing::Enabled);
    app.click("explorer-new-file");
    app.type_text("new.txt");
    pause(&mut app);
    app.click("explorer-name-submit");
    assert_eq!(mode(&app), Editing::ReadOnly);
    draws_no_document(&mut app);
    app.update(|wb, _, _| {
        wb.explorer.ticket += 1;
        wb.explorer.listing.resume();
    });
    app.settle();
    assert!(app.read(|wb, _| wb.explorer.session.root().is_none()));
    assert_eq!(mode(&app), Editing::Enabled);
}

#[gpui::test]
fn a_canceled_restoration_unlocks_the_editors(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let (profile, _project) = remembers_a_changed_file(cx);
    let mut app = window(later, &profile);
    app.update(|wb, _, cx| wb.document_new(cx));
    assert_eq!(mode(&app), Editing::Enabled);
    test_dialogs::asked();
    test_dialogs::answer_with(None);
    pause(&mut app);
    restore(&mut app);
    assert_eq!(mode(&app), Editing::ReadOnly);
    draws_no_document(&mut app);
    app.update(|wb, _, _| wb.explorer.listing.resume());
    app.settle();
    assert_eq!(test_dialogs::asked().len(), 1, "the file is asked about");
    assert!(app.read(|wb, _| wb.explorer.session.root().is_none()));
    assert_eq!(mode(&app), Editing::Enabled);
}
