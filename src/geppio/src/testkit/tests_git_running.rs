//! Git while it runs: what the window shows and takes while a file's answer is on its way,
//! and the status of the whole project that follows such an answer by itself. The project is
//! real; Git's replies and its time are scripted ([`Script`]).
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use geppio_core::git::{GitError, GitFailure};
use geppui::testing::ViewTest;
use gpui::{Bounds, Pixels, TestAppContext};

use super::tests_explorer::{element, open_project};
use super::tests_git::{
    Script, alone, another_project, badge, git_run, lines, refresh, saved, with_one_change, work,
};
use crate::git_fs::{Reply, Request};
use crate::git_queue::{Asking, DiskChange};
use crate::workbench::Workbench;

/// The file `notes.txt` was saved: the window does what it does then, up to its rest.
pub(super) fn save(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, cx| wb.git_sync(saved("notes.txt"), cx));
    app.settle();
}

/// Holds each query of Git back as it starts.
pub(super) fn hold(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, _| wb.git.runs.gate = Some(Arc::default()));
    app.settle();
}

/// Lets the query held back run, and the next ones at once.
pub(super) fn release(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, _| wb.git.runs.gate.take().expect("a gate").notify());
    app.settle();
}

/// Lets the query held back run, and holds the next one back.
pub(super) fn step(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, _| wb.git.runs.gate.as_ref().expect("a gate").notify());
    app.settle();
}

/// The line of `notes.txt` in the floating Git window, and its action.
pub(super) const ROW: [&str; 2] = ["git-window-file-working-1", "git-window-action-working-1"];

/// Where the controls around Git's texts are, and the states each one has: another Git line
/// in the Explorer moves the control after it, and a line above the rows moves them.
pub(super) fn look(app: &mut ViewTest<Workbench>) -> Vec<(Bounds<Pixels>, Vec<&'static str>)> {
    ["explorer-git-refresh", "git-window-refresh", ROW[0], ROW[1]]
        .map(|id| (app.bounds(id), element(app, id).states))
        .to_vec()
}

/// Whether each control of the line takes the focus with a press: a dimmed one does not.
fn takes_the_focus(app: &mut ViewTest<Workbench>) -> [bool; 2] {
    ROW.map(|id| {
        app.click("git-window-refresh");
        app.click(id);
        app.focused_control().as_deref() == Some(id)
    })
}

#[gpui::test]
fn the_git_line_and_the_rows_keep_their_look_while_one_path_runs(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    let rest = look(app);
    // A saved file is asked about: every control stays as it was, and a press on the line or
    // on its action starts nothing, then or after the answer.
    hold(app);
    save(app);
    assert!(app.read(|wb, _| wb.git.running), "Git runs");
    assert_eq!(look(app), rest);
    for id in ROW {
        app.click(id);
        assert_eq!(
            app.focused_control().as_deref(),
            Some(id),
            "it is not dimmed"
        );
    }
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    release(app);
    let mut asked = vec![Request::Status, alone(&["notes.txt"])];
    assert_eq!(script.asked(), asked);
    // "Atualizar" is taken meanwhile, and runs when the file's answer came.
    hold(app);
    save(app);
    app.click("git-window-refresh");
    assert_eq!(takes_the_focus(app), [false, false], "the rows wait for it");
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    release(app);
    asked.extend([alone(&["notes.txt"]), Request::Status]);
    assert_eq!(script.asked(), asked);
    // The whole project is asked about: the Explorer's line stays too, but the line of the
    // Git window waits dimmed under the one that says so, and "Atualizar" is disabled.
    hold(app);
    app.update(|wb, _, cx| wb.git_sync(Some(DiskChange::Everything), cx));
    app.settle();
    let whole = look(app);
    assert_eq!(whole[0].0, rest[0].0);
    assert!(whole[2].0.top() > rest[2].0.top() && whole[3].0.top() > rest[3].0.top());
    for control in &whole {
        assert_eq!(control.1, ["disabled"]);
    }
    assert_eq!(takes_the_focus(app), [false, false]);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    release(app);
    assert_eq!(look(app), rest);
    // The status that follows by itself dims the line and moves nothing.
    script.pass(INSTANT);
    hold(app);
    app.update(|wb, _, cx| wb.git_follow(cx));
    app.settle();
    let following = look(app);
    assert_eq!(places(&following), places(&rest));
    for control in &following[1..] {
        assert_eq!(control.1, ["disabled"]);
    }
    assert_eq!(takes_the_focus(app), [false, false]);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    release(app);
    assert_eq!(look(app), rest);
}

pub(super) fn places(look: &[(Bounds<Pixels>, Vec<&'static str>)]) -> Vec<Bounds<Pixels>> {
    look.iter().map(|l| l.0).collect()
}

#[gpui::test]
fn a_save_that_changes_no_row_builds_no_row(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    // The answer is the snapshot that is shown: nothing is drawn. Then it is another: its
    // badges are taken once, in one frame.
    for (other, drawn) in [(false, (0, 0)), (true, (1, 1))] {
        hold(app);
        save(app);
        work(app);
        if other {
            script.status(&[(2, "notes.txt", ' ', 'D')]);
        } else {
            script.says_the_same();
        }
        let (applied, _) = git_run(app);
        release(app);
        assert_eq!(git_run(app).0, applied + 1, "the answer was taken");
        let work = work(app);
        assert_eq!((work.renders, work.decorated), drawn, "{work:?}");
    }
    assert_eq!(lines(app), ["git-window-file-working-2"]);
}

/// The first status of the whole project took this long, and so does each one after it.
const WHOLE: Duration = Duration::from_millis(600);
const INSTANT: Duration = Duration::from_millis(1);

/// [`with_one_change`], `WHOLE` for each status of the whole project, and the last one asked
/// for by "Atualizar".
fn with_time(app: &mut ViewTest<Workbench>) -> Script {
    let script = with_one_change(app);
    script.whole_takes(WHOLE);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    refresh(app);
    script
}

#[gpui::test]
fn a_full_status_follows_a_save_within_its_share_of_time(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_time(app);
    let mut asked = vec![Request::Status, Request::Status];
    // Until ten times as long as it took, a save asks about its file alone.
    script.pass(WHOLE * 10);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    save(app);
    asked.push(alone(&["notes.txt"]));
    assert_eq!(script.asked(), asked);
    // Then the whole project follows, and what another program changed shows.
    script.pass(INSTANT);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    script.status(&[(1, "notes.txt", ' ', 'M'), (2, "README.md", ' ', 'M')]);
    save(app);
    asked.extend([alone(&["notes.txt"]), Request::Status]);
    assert_eq!(script.asked(), asked);
    assert!(app.exists(&badge(app, "README.md")));
    // That one rests as long: time alone starts nothing, and the save that ends the rest does.
    script.pass(WHOLE * 10);
    script.status(&[(1, "notes.txt", ' ', 'M'), (2, "README.md", ' ', 'M')]);
    save(app);
    asked.push(alone(&["notes.txt"]));
    script.pass(INSTANT);
    app.advance(WHOLE * 10);
    assert_eq!(script.asked(), asked);
}

#[gpui::test]
fn a_save_stops_the_status_that_follows(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_time(app);
    script.pass(WHOLE * 10 + INSTANT);
    // The status that follows starts, and a save comes before it ends.
    let (applied, _) = git_run(app);
    script.status(&[(2, "notes.txt", ' ', 'D')]);
    app.update(|wb, _, cx| {
        wb.git_follow(cx);
        assert!(wb.git.running, "it follows");
        wb.git_sync(saved("notes.txt"), cx);
    });
    app.settle();
    // The saved file's answer shows. The stopped one is not owed, and its time counts: none
    // follows this save, nor the next ones for as long.
    let mut asked = vec![
        Request::Status,
        Request::Status,
        Request::Status,
        alone(&["notes.txt"]),
    ];
    assert_eq!(script.asked(), asked);
    assert_eq!(lines(app), ["git-window-file-working-2"]);
    assert_eq!(git_run(app).0, applied + 1);
    script.pass(WHOLE * 10);
    script.status(&[(2, "notes.txt", ' ', 'D')]);
    save(app);
    asked.push(alone(&["notes.txt"]));
    assert_eq!(script.asked(), asked);
}

#[gpui::test]
fn files_that_change_during_the_status_that_follows_change_nothing_shown(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_time(app);
    let rest = look(app);
    script.pass(WHOLE * 10 + INSTANT);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    script.then(Err(GitFailure::stale()));
    let (applied, _) = git_run(app);
    save(app);
    assert_eq!(
        script.asked()[2..],
        [alone(&["notes.txt"]), Request::Status]
    );
    assert_eq!(look(app), rest);
    assert!(app.exists(&badge(app, "notes.txt")));
    assert_eq!(git_run(app).0, applied + 1, "the file's answer alone");
    // The same for a file that went between two looks.
    script.pass(WHOLE * 10 + INSTANT);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    script.then(Err(GitFailure::new(GitError::Unavailable)));
    save(app);
    assert_eq!((look(app), git_run(app).0), (rest, applied + 2));
    assert_eq!(app.read(|wb, _| wb.git.code), None);
    // What still cannot be read the next time shows, files that change in between or not; after
    // a complete status it is new again.
    let (unread, late) = (Some(GitError::Unavailable), Some(GitError::Timeout));
    for (failure, shown) in [
        (GitError::Stale, None),
        (GitError::Unavailable, unread),
        (GitError::Unavailable, None),
        (GitError::Unavailable, unread),
        // The same for one that did not end in time, as when the machine is busy.
        (GitError::Timeout, None),
        (GitError::Timeout, late),
    ] {
        script.pass(WHOLE * 10 + INSTANT);
        script.status(&[(1, "notes.txt", ' ', 'M')]);
        script.then(Err(GitFailure::new(failure)));
        save(app);
        assert_eq!(app.read(|wb, _| wb.git.code), shown);
        if shown.is_some() {
            script.status(&[(1, "notes.txt", ' ', 'M')]);
            refresh(app);
        }
    }
    // Any other failure shows at once, and so does a passing one when the user asked.
    script.pass(WHOLE * 10 + INSTANT);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    script.then(Err(GitFailure::new(GitError::Limit)));
    save(app);
    assert_eq!(app.read(|wb, _| wb.git.code), Some(GitError::Limit));
    assert!(lines(app).is_empty());
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    refresh(app);
    script.then(Err(GitFailure::stale()));
    refresh(app);
    assert_eq!(app.read(|wb, _| wb.git.code), Some(GitError::Stale));
    assert!(lines(app).is_empty());
}

#[gpui::test]
fn a_stopped_status_moves_no_row(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_time(app);
    let rest = look(app);
    let row = [(1, "notes.txt", ' ', 'M')];
    // One that follows by itself, stopped by a save: each frame has the line in its place, up
    // to the file's answer.
    script.pass(WHOLE * 10 + INSTANT);
    hold(app);
    app.update(|wb, _, cx| wb.git_follow(cx));
    app.settle();
    save(app);
    assert_eq!(places(&look(app)), places(&rest));
    step(app);
    assert_eq!(look(app), rest, "the file is asked about");
    script.status(&row);
    release(app);
    // One that was asked for: the line above the rows stays until its answer, which the
    // file's comes before.
    hold(app);
    app.click("git-window-refresh");
    let whole = look(app);
    assert_ne!(places(&whole), places(&rest));
    save(app);
    assert_eq!(places(&look(app)), places(&whole));
    step(app);
    assert_eq!(
        places(&look(app)),
        places(&whole),
        "the file is asked about"
    );
    script.status(&row);
    step(app);
    assert_eq!(look(app), whole, "the whole project again");
    script.status(&row);
    release(app);
    assert_eq!(look(app), rest);
}

#[gpui::test]
fn what_the_user_asks_for_does_not_wait_for_a_status_already_old(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_time(app);
    let whole = |app: &mut ViewTest<Workbench>| app.read(|wb, _| wb.git.asking);
    // The Explorer's "Atualizar" while the whole project is asked about: that one is stopped,
    // so it takes no reply.
    script.status(&[(2, "notes.txt", ' ', 'D')]);
    app.update(|wb, _, cx| {
        wb.git_refresh(cx);
        wb.git_sync(Some(DiskChange::Everything), cx);
    });
    app.settle();
    assert_eq!(script.asked()[2..], [Request::Status, Request::Status]);
    assert_eq!(lines(app), ["git-window-file-working-2"]);
    // The history, while a status follows by itself.
    script.pass(WHOLE * 10 + INSTANT);
    hold(app);
    app.update(|wb, _, cx| wb.git_follow(cx));
    app.settle();
    assert_eq!(whole(app), Some(Asking::Following));
    let stop = app.read(|wb, _| wb.git.stop_flag());
    app.click("git-window-history");
    assert!(stop.load(Ordering::SeqCst), "it is stopped");
    release(app);
    assert_eq!(whole(app), None);
    assert!(app.exists(&badge(app, "notes.txt")), "the snapshot stays");
}

#[gpui::test]
fn a_status_asked_for_is_never_taken_for_one_that_follows(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_time(app);
    // Two saves, and "Atualizar" before the first one's answer, when a status could follow by
    // itself: the one that runs is the user's, it is asked about the second save too, and its
    // failure shows.
    script.pass(WHOLE * 10 + INSTANT);
    hold(app);
    save(app);
    save(app);
    app.click("git-window-refresh");
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    script.then(Err(GitFailure::stale()));
    release(app);
    assert_eq!(
        script.asked()[2..],
        [alone(&["notes.txt"]), Request::Status]
    );
    assert_eq!(app.read(|wb, _| wb.git.code), Some(GitError::Stale));
}

#[gpui::test]
fn the_status_after_an_index_action_counts_as_the_last_one(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_time(app);
    script.pass(WHOLE * 10 + INSTANT);
    script.then(Ok(Reply::Mutated));
    script.status(&[(2, "notes.txt", 'M', ' ')]);
    app.click("git-window-action-working-1");
    assert_eq!(lines(app), ["git-window-file-index-2"]);
    script.status(&[(2, "notes.txt", 'M', ' ')]);
    save(app);
    let asked = script.asked();
    assert_eq!(asked.last(), Some(&alone(&["notes.txt"])), "none follows");
}

#[gpui::test]
fn an_answer_about_the_last_project_is_dropped(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    // The file's question runs when another project opens; Git ended just before the stop.
    script.ends_first();
    let (applied, _) = git_run(app);
    hold(app);
    save(app);
    another_project(app);
    script.status(&[(2, "notes.txt", ' ', 'D')]);
    script.status(&[]);
    release(app);
    // The other project's own status follows, and its answer alone is taken.
    let asked = [Request::Status, alone(&["notes.txt"]), Request::Status];
    assert_eq!(script.asked(), asked);
    let (now, last) = git_run(app);
    assert_eq!((now, &last["changes"]), (applied + 1, &0.into()));
    assert!(!app.exists(&badge(app, "notes.txt")));
}
