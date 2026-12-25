//! What Git ignores comes last in the window's search and in Quick Open, by what the last status
//! of the project left ([`crate::git_queue::following`]): whichever of them asks, whatever Git does
//! meanwhile, and in no other project.

use std::sync::Arc;
use std::time::Duration;

use geppio_core::git::{GitError, GitFailure};
use geppio_core::search::Status;
use geppio_core::search::quick_open::{DEBOUNCE_MS, POLL_MS};
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::tests_explorer::open_project;
use super::tests_git::{Script, another_project, refresh, with_one_change};
use super::tests_git_running::{hold, release};
use crate::quick_open_view::inventory::Work;
use crate::workbench::Workbench;

/// `docs/notes-old.txt` comes before `notes.txt` where nothing is known to be ignored.
const BY_NAME: [&str; 2] = ["docs/notes-old.txt", "notes.txt"];
const IGNORED_LAST: [&str; 2] = ["notes.txt", "docs/notes-old.txt"];

/// The files that a search of the window for `alpha`, which both have, finds.
fn searched(app: &mut ViewTest<Workbench>) -> Vec<String> {
    if !app.exists("code-search-query") {
        app.click("code-activity-search");
    }
    app.click("code-search-query");
    app.press("ctrl-a");
    app.type_text("alpha");
    app.press("enter");
    app.advance(Duration::from_millis(5));
    app.read(|wb, _| {
        assert_eq!(wb.search.status, Status::Complete);
        let matches = wb.search.matches.iter();
        matches.map(|found| found.file.clone()).collect()
    })
}

/// The files in Quick Open's list for `notes`, with which both names begin.
fn offered(app: &mut ViewTest<Workbench>) -> Vec<String> {
    app.click("code-quick-open");
    app.type_text("notes");
    app.advance(Duration::from_millis(DEBOUNCE_MS));
    app.advance(Duration::from_millis(POLL_MS));
    let names = shown(app);
    app.press("escape");
    names
}

fn shown(app: &mut ViewTest<Workbench>) -> Vec<String> {
    let rows = app.elements().into_iter();
    let rows = rows.filter(|row| row.id.starts_with("quick-open-row-"));
    rows.filter_map(|row| Some(row.name?.to_string())).collect()
}

/// The next status says that Git ignores `docs`, and nothing else that is new.
fn docs_are_ignored(app: &mut ViewTest<Workbench>, script: &Script) {
    app.update(|wb, _, _| {
        wb.git
            .store
            .as_mut()
            .expect("no question")
            .ignores(&["docs"])
    });
    script.says_the_same();
}

/// Whether the next search or list goes to `docs` last.
fn ignored(app: &ViewTest<Workbench>) -> bool {
    app.read(|wb, _| wb.git.following.ignores("docs"))
}

/// Before a status names the folder both have the order of the names. From the status on that does
/// they go to it last: also while the next one runs, and after one that fails. One that finds no
/// repository any more leaves none: what is there is the person's own.
#[gpui::test]
fn the_window_goes_by_the_last_status_and_waits_for_none(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    std::fs::write(project.join(r"docs\notes-old.txt"), "alpha\n").expect("a file");
    let script = with_one_change(app);
    let by_name = || BY_NAME.map(str::to_owned).to_vec();
    assert_eq!((searched(app), offered(app)), (by_name(), by_name()));
    docs_are_ignored(app, &script);
    refresh(app);
    let last = || IGNORED_LAST.map(str::to_owned).to_vec();
    assert_eq!((searched(app), offered(app)), (last(), last()));
    // The next status has what the last one left with it, and does not end.
    hold(app);
    script.then(Err(GitFailure::new(GitError::Invalid)));
    refresh(app);
    assert!(app.read(|wb, _| wb.git.store.is_none()), "the control");
    assert_eq!((searched(app), offered(app)), (last(), last()));
    release(app);
    assert!(app.read(|wb, _| wb.git.store.is_some()), "the control");
    assert_eq!((searched(app), offered(app)), (last(), last()));
    script.then(Err(GitFailure::new(GitError::NotRepository)));
    refresh(app);
    assert_eq!((searched(app), offered(app)), (by_name(), by_name()));
}

/// What a status says while the walk of Quick Open goes on is for the next one: the order of a list
/// does not change under the person.
#[gpui::test]
fn a_walk_that_began_keeps_its_order(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    std::fs::write(project.join(r"docs\notes-old.txt"), "alpha\n").expect("a file");
    let script = with_one_change(app);
    app.click("code-quick-open");
    app.update(|wb, _, _| wb.quick_open.asked.pause(Work::Walk));
    app.type_text("notes");
    app.advance(Duration::from_millis(DEBOUNCE_MS));
    docs_are_ignored(app, &script);
    refresh(app);
    assert!(ignored(app), "the next list has another order");
    app.update(|wb, _, _| wb.quick_open.asked.release(Work::Walk));
    app.advance(Duration::from_millis(POLL_MS));
    assert_eq!(shown(app), BY_NAME);
}

/// Another project has a `docs` of its own, and nothing is known of it.
#[gpui::test]
fn no_project_has_what_git_ignores_in_another(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    docs_are_ignored(app, &script);
    refresh(app);
    assert!(ignored(app));
    // Its first status does not end.
    hold(app);
    another_project(app);
    assert!(!ignored(app));
}

/// A search that ended can be the last to hold a set, of thousands of names, that Git has replaced
/// since. Once the search is let go the set is dropped, and not on the interface's thread.
#[gpui::test]
fn a_search_drops_an_old_set_off_the_interfaces_thread(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    docs_are_ignored(app, &script);
    refresh(app);
    let set = app.read(|wb, _| {
        let store = wb.git.store.as_ref().expect("no question");
        Arc::downgrade(&store.left_out())
    });
    searched(app);
    docs_are_ignored(app, &script);
    refresh(app);
    assert_eq!(set.strong_count(), 1, "the search alone has it");
    let on_this_thread = app.update(|wb, _, cx| {
        wb.project_jobs_revoke(cx);
        set.strong_count()
    });
    app.settle();
    assert_eq!((on_this_thread, set.strong_count()), (1, 0));
}
