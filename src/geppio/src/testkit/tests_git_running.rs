//! Git while it runs: what the window shows and takes while a file's answer is on its way,
//! and while a status of the whole project follows a save by itself. What another program
//! changes is in `tests_git_follow`. The project is real; Git's replies are scripted ([`Script`]).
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
use crate::git_queue::following::SOON;
use crate::git_queue::{AGAIN, Asking, DiskChange};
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
    // One that follows by itself changes nothing that shows, in a frame drawn while it runs.
    follow(app, &script);
    app.update(|_, _, cx| cx.notify());
    assert_eq!(look(app), rest);
    script.status(&CHANGED);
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

/// How long the last status of the whole project took, and how long none follows by itself then.
const WHOLE: Duration = Duration::from_millis(600);
const REST: Duration = Duration::from_millis(6_000);
/// How long after a change one follows otherwise.
const SECOND: Duration = Duration::from_millis(SOON);
const INSTANT: Duration = Duration::from_millis(1);

/// What a status says while nothing else changes.
const CHANGED: [(u64, &str, char, char); 1] = [(1, "notes.txt", ' ', 'M')];

/// [`with_one_change`], and one more status, asked for by "Atualizar", that took [`WHOLE`].
fn with_time(app: &mut ViewTest<Workbench>) -> Script {
    let script = with_one_change(app);
    hold(app);
    refresh(app);
    app.advance(WHOLE);
    script.status(&CHANGED);
    release(app);
    script
}

/// A file is saved, and the status that follows by itself once the last one rested is held back.
fn follow(app: &mut ViewTest<Workbench>, script: &Script) {
    script.status(&CHANGED);
    save(app);
    hold(app);
    app.advance(REST);
    let asking = app.read(|wb, _| wb.git.asking);
    assert_eq!(asking, Some(Asking::Following));
}

fn code(app: &ViewTest<Workbench>) -> Option<GitError> {
    app.read(|wb, _| wb.git.code)
}

#[gpui::test]
fn a_full_status_follows_a_save_within_its_share_of_time(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_time(app);
    let mut asked = vec![Request::Status, Request::Status];
    // Until ten times as long as it took, a save asks about its file alone.
    script.status(&CHANGED);
    save(app);
    asked.push(alone(&["notes.txt"]));
    app.advance(REST - INSTANT);
    assert_eq!(script.asked(), asked);
    // Then the whole project follows, and what another program changed shows.
    let both = [(1, "notes.txt", ' ', 'M'), (2, "README.md", ' ', 'M')];
    script.status(&both);
    app.advance(INSTANT);
    asked.push(Request::Status);
    assert_eq!(script.asked(), asked);
    assert!(app.exists(&badge(app, "README.md")));
    // Time alone starts nothing. After a quick one, the next follows a second after a save.
    app.advance(REST);
    assert_eq!(script.asked(), asked);
    script.status(&both);
    save(app);
    asked.push(alone(&["notes.txt"]));
    app.advance(SECOND - INSTANT);
    assert_eq!(script.asked(), asked);
    script.status(&both);
    app.advance(INSTANT);
    asked.push(Request::Status);
    assert_eq!(script.asked(), asked);
}

#[gpui::test]
fn a_save_stops_the_status_that_follows(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_time(app);
    // A save comes before it ends, after as long as the last one took.
    follow(app, &script);
    app.advance(WHOLE);
    let (applied, _) = git_run(app);
    script.status(&[(2, "notes.txt", ' ', 'D')]);
    save(app);
    release(app);
    // The saved file's answer shows.
    let file = || alone(&["notes.txt"]);
    let mut asked = vec![
        Request::Status,
        Request::Status,
        file(),
        Request::Status,
        file(),
    ];
    assert_eq!(script.asked(), asked);
    assert_eq!(lines(app), ["git-window-file-working-2"]);
    assert_eq!(git_run(app).0, applied + 1);
    // The time of the stopped one counts, and what it was for is told by the next one.
    app.advance(REST - INSTANT);
    assert_eq!(script.asked(), asked);
    script.status(&[(2, "notes.txt", ' ', 'D')]);
    app.advance(INSTANT);
    asked.push(Request::Status);
    assert_eq!(script.asked(), asked);
}

#[gpui::test]
fn files_that_change_during_the_status_that_follows_change_nothing_shown(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_time(app);
    let rest = look(app);
    let (applied, _) = git_run(app);
    // Files change under each status that follows a save: the rows stay, the next one comes a
    // second later, then two, then four, and after these it gives up.
    script.status(&CHANGED);
    save(app);
    let mut asked = vec![Request::Status, Request::Status, alone(&["notes.txt"])];
    let rests = [REST, SECOND, SECOND * 2, SECOND * 4];
    assert_eq!(rests.len(), 1 + usize::from(AGAIN));
    for rest_before in rests {
        app.advance(rest_before - INSTANT);
        assert_eq!(script.asked(), asked, "it rests");
        script.then(Err(GitFailure::stale()));
        app.advance(INSTANT);
        asked.push(Request::Status);
        assert_eq!(script.asked(), asked);
        assert_eq!(look(app), rest);
        assert!(app.exists(&badge(app, "notes.txt")));
    }
    app.advance(SECOND * 30);
    assert_eq!(script.asked(), asked);
    assert_eq!(git_run(app).0, applied + 1, "the file's answer alone");
    script.status(&CHANGED);
    refresh(app);
    // What could not be read, or not in time, as when the machine is busy, may be the next time.
    // What still cannot shows, files that change in between or not; after a complete status it is
    // new again.
    let (unread, late) = (GitError::Unavailable, GitError::Timeout);
    for failures in [
        [unread, unread].as_slice(),
        &[unread, GitError::Stale, unread],
        &[late, late],
    ] {
        script.status(&CHANGED);
        save(app);
        for (failure, rests) in failures.iter().zip([1, 1, 2]) {
            assert_eq!((code(app), look(app)), (None, rest.clone()));
            script.then(Err(GitFailure::new(*failure)));
            app.advance(SECOND * rests);
        }
        assert_eq!(code(app), failures.last().copied());
        assert!(lines(app).is_empty());
        script.status(&CHANGED);
        refresh(app);
    }
    // Any other failure shows at once, and so does a passing one when the user asked.
    script.status(&CHANGED);
    save(app);
    script.then(Err(GitFailure::new(GitError::Limit)));
    app.advance(SECOND);
    assert_eq!(code(app), Some(GitError::Limit));
    assert!(lines(app).is_empty());
    script.status(&CHANGED);
    refresh(app);
    script.then(Err(GitFailure::stale()));
    refresh(app);
    assert_eq!(code(app), Some(GitError::Stale));
    assert!(lines(app).is_empty());
}

#[gpui::test]
fn a_stopped_status_moves_no_row(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_time(app);
    let rest = look(app);
    // One that follows by itself, stopped by a save: each frame has the line as it was, up to
    // the file's answer.
    follow(app, &script);
    save(app);
    assert_eq!(look(app), rest);
    step(app);
    assert_eq!(look(app), rest, "the file is asked about");
    script.status(&CHANGED);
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
    script.status(&CHANGED);
    step(app);
    assert_eq!(look(app), whole, "the whole project again");
    script.status(&CHANGED);
    release(app);
    assert_eq!(look(app), rest);
}

#[gpui::test]
fn what_the_user_asks_for_does_not_wait_for_a_status_already_old(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_time(app);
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
    follow(app, &script);
    let stop = app.read(|wb, _| wb.git.stop_flag());
    app.click("git-window-history");
    assert!(stop.load(Ordering::SeqCst), "it is stopped");
    release(app);
    assert_eq!(app.read(|wb, _| wb.git.asking), None);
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
    app.advance(REST);
    hold(app);
    save(app);
    save(app);
    app.click("git-window-refresh");
    app.advance(SECOND);
    script.status(&CHANGED);
    script.then(Err(GitFailure::stale()));
    release(app);
    assert_eq!(
        script.asked()[2..],
        [alone(&["notes.txt"]), Request::Status]
    );
    assert_eq!(code(app), Some(GitError::Stale));
}

#[gpui::test]
fn the_status_after_an_index_action_counts_as_the_last_one(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_time(app);
    // The index is written, and the status that this owes takes as long as the last one.
    let staged = [(2, "notes.txt", 'M', ' ')];
    script.then(Ok(Reply::Mutated));
    hold(app);
    app.click("git-window-action-working-1");
    step(app);
    app.advance(WHOLE);
    script.status(&staged);
    release(app);
    assert_eq!(lines(app), ["git-window-file-index-2"]);
    script.status(&staged);
    save(app);
    app.advance(REST - INSTANT);
    let last = || script.asked().last().cloned();
    assert_eq!(last(), Some(alone(&["notes.txt"])), "none follows");
    script.status(&staged);
    app.advance(INSTANT);
    assert_eq!(last(), Some(Request::Status));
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
