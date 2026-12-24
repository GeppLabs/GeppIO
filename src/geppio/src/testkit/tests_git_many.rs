//! More changes than the Git panel lists: the line with their number, the rows, the badges of
//! the ones it does not list, the state the test channel reads; and what the panel's controls
//! and its error say of themselves.
//! Git's replies are scripted ([`Script`]).
use std::sync::Arc;

use geppio_core::explorer::ExplorerSession;
use geppio_core::git::{GitError, GitFailure, GitSnapshot, GitStatus};
use geppui::Announce;
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::tests_explorer::{element, open_project};
use super::tests_git::{
    Script, badge, lines, open_git_window, refresh, snapshot, with_one_change, work,
};
use super::tests_said::{says, so};
use crate::git_fs::Reply;
use crate::git_queue::DiskChange;
use crate::git_text;
use crate::i18n::{Locale, Msg, Text, TextArg, Tr, text};
use crate::workbench::Workbench;

/// The line over the changes of the floating Git window.
const LINE: &str = "git-window-first-changes";

/// A status of `files` changed files: `notes.txt`, the last one, with that number as its id,
/// and others the project does not have.
fn many(files: u64) -> GitStatus {
    let names: Vec<String> = (1..files).map(|id| format!("f{id:05}.txt")).collect();
    let names = names.iter().map(String::as_str).chain(["notes.txt"]);
    let changes: Vec<_> = (1..)
        .zip(names)
        .map(|(id, name)| (id, name, ' ', 'M'))
        .collect();
    snapshot(&changes)
}

/// The message `msg` with the numbers `counts`, as the window says it.
fn told(msg: Msg, counts: &[usize]) -> String {
    let told = counts.iter().fold(Text::new(msg), |told, count| {
        told.arg(TextArg::grouped(*count))
    });
    text(&told).to_string()
}

/// Whether the floating window has the row of the change `id`.
fn listed(app: &mut ViewTest<Workbench>, id: u64) -> bool {
    app.exists(&format!("git-window-file-working-{id}"))
}

#[gpui::test]
fn five_hundred_and_thirteen_changes_show_the_first_and_the_count(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = Script::install(app);
    // As many as the list holds: all of them, and no line.
    script.says(many(512));
    refresh(app);
    open_git_window(app);
    assert_eq!((lines(app).len(), listed(app, 512)), (512, true));
    assert!(!app.exists(LINE));
    // One more, then more than were counted.
    let more = GitStatus {
        more: true,
        ..many(1_234)
    };
    for (status, line) in [
        (many(513), told(Msg::GitFirstChanges, &[512, 513])),
        (more, told(Msg::GitFirstChangesMore, &[512, 1_234])),
    ] {
        script.says(status);
        refresh(app);
        assert_eq!((lines(app).len(), listed(app, 513)), (512, false));
        assert_eq!(element(app, LINE).name, Some(line.into()));
    }
}

/// A group's heading has the number of all its changes, written as the language writes it.
#[test]
fn a_group_s_heading_counts_the_changes_it_does_not_list() {
    let shared = GitSnapshot::new(many(1_234));
    let (group, rows) = shared.groups().next().expect("one group");
    assert_eq!(rows.count(), 512);
    for (locale, number) in [(Locale::En, "1,234"), (Locale::PtBr, "1.234")] {
        let title = geppio_i18n::text(locale, Msg::GitGroupUnstaged);
        let heading = git_text::group_heading(Tr(locale), group);
        assert_eq!(heading, format!("{title} ({number})"));
    }
}

/// A snapshot goes when the next one comes, or when its project closes, also while the
/// Explorer that showed its badges is not drawn.
#[gpui::test]
fn a_replaced_snapshot_goes_with_the_explorer_hidden(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = Script::install(app);
    let says = |files: u64| {
        let shared = Arc::new(GitSnapshot::new(many(files)));
        let held = Arc::downgrade(&shared);
        script.then(Ok(Reply::Status(shared)));
        held
    };
    let first = says(3);
    refresh(app);
    assert!(app.exists(&badge(app, "notes.txt")));
    // The Workbench has no Explorer: GeppIO Code's own is not drawn.
    app.click("app-workbench");
    assert!(!app.exists(crate::explorer_tree::ID));
    assert!(first.upgrade().is_some());
    let second = says(4);
    refresh(app);
    assert!(first.upgrade().is_none(), "replaced");
    assert!(second.upgrade().is_some());
    app.update(|wb, _, cx| {
        let closed = ExplorerSession::new();
        wb.explorer.update(None, |s| s.replace_with(closed));
        wb.git_sync(None, cx);
    });
    app.settle();
    assert!(second.upgrade().is_none(), "the project closed");
}

#[gpui::test]
fn the_state_counts_every_change_and_names_the_listed_ones(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = Script::install(app);
    script.says(many(1_234));
    refresh(app);
    let state = app.read(|wb, _| wb.trace_git());
    assert_eq!(state["unstaged"], 1_234);
    assert_eq!(state["staged"], 0);
    let named = state["changes"].as_array().expect("the listed files");
    assert_eq!(named.len(), 512);
    assert_eq!(named[511], " M f00512.txt");
}

#[gpui::test]
fn the_tree_marks_changes_the_panel_does_not_list(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = Script::install(app);
    script.says(many(1_234));
    refresh(app);
    open_git_window(app);
    assert!(!listed(app, 1_234), "the change of `notes.txt`");
    let marked = badge(app, "notes.txt");
    assert!(app.exists(&marked));
    // The project's own row counts them all.
    let folder = badge(app, "<root>");
    let counted = told(Msg::GitDecorationFolderOther, &[1_234]);
    assert_eq!(element(app, &folder).name, Some(counted.into()));
}

/// A new snapshot costs the tree its shown rows, however many changes it has.
#[gpui::test]
fn the_tree_s_work_does_not_grow_with_the_changes(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = Script::install(app);
    let mut spent = |files: u64| {
        script.says(many(files));
        refresh(app);
        work(app)
    };
    // Twice each: the first one also moves the tree under another Git line.
    let [_, one] = [1, 1].map(&mut spent);
    let [_, more] = [1_234, 1_234].map(&mut spent);
    assert_eq!(one.decorated, 1);
    assert_eq!(more, one);
}

#[gpui::test]
fn a_git_action_that_is_not_offered_is_a_disabled_control(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = Script::install(app);
    let mut status = snapshot(&[(1, "README.md", ' ', 'M'), (2, "notes.txt", ' ', 'M')]);
    status.changes[0].stage = false;
    status.changes[0].action_reason = Some(Msg::GitStageNotOrdinary);
    script.says(status);
    refresh(app);
    open_git_window(app);
    let mut states = |id: &str| element(app, id).states;
    assert_eq!(states("git-window-action-working-1"), ["disabled"]);
    // Its file still opens, and the other file has its action.
    assert!(states("git-window-file-working-1").is_empty());
    assert!(states("git-window-action-working-2").is_empty());
}

#[gpui::test]
fn the_panel_s_error_is_found_by_its_id(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    assert!(!app.exists("git-window-error"));
    let failure = GitFailure::new(GitError::Timeout);
    script.then(Err(failure));
    app.update(|wb, _, cx| wb.git_sync(Some(DiskChange::Everything), cx));
    app.settle();
    let shown = says(app, "git-window-error");
    assert_eq!(shown, Some(so(Announce::Quiet, failure.message())));
}
