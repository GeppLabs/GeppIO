//! Who hears of an operation of the Explorer, of a save and of a replaced file, and in which order:
//! on the real disk, with each part noting that it heard ([`heard`]).
use std::time::Duration;

use geppio_app_core::questions::test_dialogs;
use geppui::testing::ViewTest;
use gpui::{Context, TestAppContext};

use super::opening::tests::{
    close, file_of, folder, open, remembers_a_changed_file, restore, window,
};
use super::*;
use crate::testkit::{self, Profile, heard};

/// All the parts, in their order. Then the frame that follows draws the documents, which locks or
/// unlocks their editors once more.
const ALL: [&str; 6] = [
    "documents",
    "git",
    "search",
    "quick open",
    "reports",
    "documents",
];

type Act = fn(&mut Workbench, &mut Context<Workbench>);

/// What each of `acts` is told to, after the first folder opened.
fn told(app: &mut ViewTest<Workbench>, acts: &[(&'static str, Act)]) -> Vec<Vec<&'static str>> {
    let each = acts.iter().map(|(name, act)| {
        heard::take();
        app.update(|wb, _, cx| act(wb, cx));
        app.settle();
        let mut told = vec![*name];
        told.extend(heard::take());
        told
    });
    each.collect()
}

fn named(name: &'static str, parts: &[&'static str]) -> Vec<&'static str> {
    [&[name][..], parts].concat()
}

/// The operation that starts next is held back, and another one takes its place before it ends.
fn superseded(app: &mut ViewTest<Workbench>, act: Act) -> Vec<&'static str> {
    app.update(|wb, _, _| wb.explorer.listing.pause());
    app.update(|wb, _, cx| act(wb, cx));
    heard::take();
    app.update(|wb, _, _| {
        wb.explorer.ticket += 1;
        wb.explorer.listing.resume();
    });
    app.settle();
    assert!(app.read(|wb, _| wb.explorer.session.root().is_none()));
    heard::take()
}

/// The person names a new file of the open folder.
fn name_a_file(app: &mut ViewTest<Workbench>, name: &str) {
    app.click("explorer-new-file");
    app.type_text(name);
    app.click("explorer-name-submit");
    app.settle();
}

/// What reads the remembered project as the window opens, which shows nothing.
#[gpui::test]
fn the_silent_read_at_the_start_is_told_too(cx: &mut TestAppContext) {
    heard::take();
    let app = testkit::open(cx);
    assert!(app.read(|wb, _| !wb.explorer.busy));
    // No document is drawn yet.
    assert_eq!(heard::take(), &ALL[..5]);
}

#[gpui::test]
fn after_an_operation_the_parts_hear_in_one_order(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    open(&mut app, &project.0);
    let acts: [(&'static str, Act); 4] = [
        ("the folder again", |wb, cx| wb.open_project_folder(cx)),
        ("a refresh", |wb, cx| wb.explorer_refresh(cx)),
        ("a preference", |wb, cx| wb.workspace_configure(true, cx)),
        ("the folder closes", |wb, cx| wb.release_project(cx)),
    ];
    let heard = told(&mut app, &acts);
    assert_eq!(heard, acts.map(|(name, _)| named(name, &ALL)));
}

#[gpui::test]
fn a_file_of_the_project_is_told_in_the_same_order(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    open(&mut app, &project.0);
    let notes = file_of(&app, "notes.txt");
    let mut all = Vec::new();
    heard::take();
    app.update(|wb, _, cx| wb.explorer_open_file(notes, cx));
    app.settle();
    all.push(named("opened", &heard::take()));
    let id = app.read(|wb, _| wb.documents.current_id());
    app.click(&format!("editor-left-{}", id.expect("a document").0));
    app.type_text("x");
    heard::take();
    app.press("ctrl-s");
    app.settle();
    all.push(named("saved", &heard::take()));
    name_a_file(&mut app, "new.txt");
    all.push(named("created", &heard::take()));
    let expected = [
        named("opened", &ALL),
        // Git asks about the file when the save ends.
        named("saved", &["documents", "git", "documents"]),
        named("created", &ALL),
    ];
    assert_eq!(all, expected);
    assert!(project.0.join("new.txt").exists());
    let saved = std::fs::read_to_string(project.0.join("notes.txt")).expect("the file");
    assert!(saved.contains('x'), "{saved:?}");
}

/// A file that a replacement wrote is told as a save is.
#[gpui::test]
fn a_replaced_file_is_told_as_a_save_is(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    open(&mut app, &project.0);
    app.click("code-activity-search");
    app.click("code-search-query");
    app.type_text("alpha");
    app.press("enter");
    app.advance(Duration::from_millis(5));
    app.click("code-search-replace");
    app.click("code-search-replacement");
    app.type_text("omega");
    app.click("code-search-include-0");
    app.update(|wb, _, cx| wb.replace_prepare(cx));
    app.settle();
    heard::take();
    app.update(|wb, _, cx| wb.replace_apply(cx));
    app.settle();
    let after = std::fs::read_to_string(project.0.join("notes.txt")).expect("the file");
    assert_eq!(after, "omega\n");
    assert_eq!(heard::take(), ["documents", "git", "documents"]);
}

/// An operation that another one took the place of: its folder is gone, and the parts hear of it.
#[gpui::test]
fn a_superseded_operation_is_told_too(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    open(&mut app, &project.0);
    let refreshed = superseded(&mut app, |wb, cx| wb.explorer_refresh(cx));
    open(&mut app, &project.0);
    let opened = superseded(&mut app, |wb, cx| {
        let notes = {
            let mut nodes = wb.explorer.session.listings().flat_map(|(_, nodes)| nodes);
            nodes.find(|node| node.name == "notes.txt").map(|n| n.id)
        };
        wb.explorer_open_file(notes.expect("the file is listed"), cx);
    });
    assert_eq!([refreshed, opened], [ALL, ALL]);
}

#[gpui::test]
fn a_restoration_is_told_when_it_ends(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let (profile, _project) = remembers_a_changed_file(cx);
    let mut app = window(later, &profile);
    // Canceled at the question about the file, then not.
    let answers = [None, Some(0)].map(|answer| {
        test_dialogs::asked();
        test_dialogs::answer_with(answer);
        heard::take();
        restore(&mut app);
        app.settle();
        assert_eq!(test_dialogs::asked().len(), 1, "the file is asked about");
        let open = app.read(|wb, _| wb.explorer.session.root().is_some());
        (open, heard::take())
    });
    assert_eq!(answers, [(false, ALL.to_vec()), (true, ALL.to_vec())]);
    close(&mut app);
}
