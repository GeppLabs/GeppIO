//! Git's marks follow the disk: what another program does shows by itself, by one status a while
//! after it, which moves, closes and stops nothing of the person's. The project is real; a test
//! says what the watch of its folder hears, and Git's replies are scripted ([`Script`]). What a
//! real Git has to be told of is in `git_fs::tests_watched`, and when a status follows, by the
//! times alone, in `git_queue::following`.
use std::sync::atomic::Ordering;
use std::time::Duration;

use geppio_app_core::surfaces::GIT_CHANGES;
use geppio_core::apps::code::GitMode;
use geppio_core::git::status::WORKING_BASIS;
use geppio_core::git::{GitComparison, GitError, GitFailure, GitStatus};
use geppio_platform::watch::What;
use geppui::testing::ViewTest;
use gpui::{TestAppContext, WindowVisibility};

use super::tests_document_follow::{reports, watched};
use super::tests_explorer::{cursor, open_project, open_project_with, row_of};
use super::tests_git::{
    Script, alone, another_project, badge, lines, refresh, saved, snapshot, with_history,
    with_one_change, work,
};
use super::tests_git_running::{ROW, hold, look, release, save};
use super::tests_rest::{MEMORY_TICK, assert_at_rest};
use super::tests_said::Voice;
use crate::disk_watch::Watching;
use crate::git_fs::{Reply, Request};
use crate::git_queue::Asking;
use crate::git_queue::following::{OPENS, SOON};
use crate::workbench::Workbench;

/// How long after a change a status follows.
const SECOND: Duration = Duration::from_millis(SOON);
const TENTH: Duration = Duration::from_millis(100);
const INSTANT: Duration = Duration::from_millis(1);

/// What a status says before another program does anything, and after it changed `README.md`.
const BEFORE: [(u64, &str, char, char); 1] = [(1, "notes.txt", ' ', 'M')];
const AFTER: [(u64, &str, char, char); 2] =
    [(2, "README.md", ' ', 'M'), (1, "notes.txt", ' ', 'M')];

/// [`with_one_change`] with the project's folder watched. Its opening had one status follow, which
/// said the same.
fn followed(app: &mut ViewTest<Workbench>) -> Script {
    let script = with_one_change(app);
    script.says_the_same();
    watched(app);
    app.advance(SECOND);
    assert_eq!(script.asked(), [Request::Status, Request::Status]);
    script
}

/// Another program changes `README.md`.
fn edits(app: &mut ViewTest<Workbench>) {
    reports(app, &[(What::Modified, "README.md")]);
}

/// Another program changes a file, and the status that follows is held back. Nothing asks for a
/// frame here.
fn follow(app: &mut ViewTest<Workbench>) {
    edits(app);
    hold(app);
    app.elapse(SECOND);
    assert_eq!(
        app.read(|wb, _| wb.git.asking),
        Some(Asking::Following),
        "one follows"
    );
}

/// How often the whole project was asked about.
fn statuses(script: &Script) -> usize {
    let asked = script.asked();
    asked
        .iter()
        .filter(|asked| **asked == Request::Status)
        .count()
}

fn code(app: &ViewTest<Workbench>) -> Option<GitError> {
    app.read(|wb, _| wb.git.code)
}

/// The comparison of `notes.txt`.
fn comparison() -> Reply {
    Reply::Comparison(GitComparison {
        name: "notes.txt".into(),
        original: "alpha\n".into(),
        modified: "beta\n".into(),
        basis: WORKING_BASIS,
    })
}

/// What changes once the folder is followed is heard: the first status of a project waits for its
/// watch, and then one is enough, as where the drive refuses the watch. One that takes long to open
/// does not hold the status back, and what it may have missed has one more follow.
#[gpui::test]
fn the_first_status_waits_for_the_watch(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    app.update(|wb, _, _| wb.git.patience = OPENS);
    let opens_again = |app: &mut ViewTest<Workbench>| {
        app.click("explorer-release");
        let before = statuses(&script);
        app.click("explorer-pick");
        app.advance(Duration::from_millis(OPENS) - INSTANT);
        assert_eq!(statuses(&script), before, "it waits");
        script.status(&BEFORE);
        before
    };
    let says = |app: &mut ViewTest<Workbench>, word: fn(&Watching)| {
        app.update(|wb, _, _| word(wb.project_watch().expect("a watch")));
    };
    let words: [fn(&Watching); 2] = [Watching::opens, Watching::refuses];
    for (word, asked) in words.into_iter().zip([false, true]) {
        let before = opens_again(app);
        if asked {
            refresh(app);
            assert_eq!(statuses(&script), before, "the person's is that one");
        }
        says(app, word);
        assert!(app.exists(&badge(app, "notes.txt")));
        app.advance(SECOND * 5);
        assert_eq!(statuses(&script), before + 1, "one is enough");
    }
    for runs in [false, true] {
        let before = opens_again(app);
        if runs {
            hold(app);
        }
        // Nothing asks for a frame: a timer alone ends the wait.
        app.elapse(INSTANT);
        assert_eq!(app.read(|wb, _| wb.git.running), runs, "it waits no longer");
        if runs {
            says(app, Watching::opens);
            release(app);
        }
        assert_eq!(statuses(&script), before + 1);
        script.says_the_same();
        if !runs {
            says(app, Watching::opens);
        }
        app.advance(SECOND * 5);
        assert_eq!(statuses(&script), before + 2, "one more follows");
    }
    // The history that shows is asked for at once, and the status waits all the same.
    app.update(|wb, _, _| wb.git.mode = GitMode::History);
    let before = script.asked().len();
    script.then(Err(GitFailure::new(GitError::Invalid)));
    opens_again(app);
    assert_eq!(script.asked()[before..], [Request::History]);
    says(app, Watching::opens);
    app.advance(SECOND * 5);
    assert_eq!(
        script.asked()[before..],
        [Request::History, Request::Status]
    );
}

/// An edit, a stage, a commit and another branch: each shows a second later, in the tree and in the
/// panel, and nothing is said of it.
#[gpui::test]
fn what_another_program_does_shows_by_itself(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = followed(app);
    let mut voice = Voice::of(app);
    script.status(&AFTER);
    edits(app);
    app.advance(SECOND - INSTANT);
    assert!(!app.exists(&badge(app, "README.md")), "not yet");
    app.advance(INSTANT);
    assert!(app.exists(&badge(app, "README.md")));
    assert_eq!(
        lines(app),
        ["git-window-file-working-1", "git-window-file-working-2"]
    );
    let staged = [(3, "README.md", 'M', ' '), (1, "notes.txt", ' ', 'M')];
    let clean = snapshot(&[]);
    let steps = [
        (r".git\index", snapshot(&staged)),
        (r".git\refs\heads\main", clean.clone()),
        (
            r".git\HEAD",
            GitStatus {
                branch: "topic".into(),
                ..clean
            },
        ),
    ];
    let shown = [
        (vec!["git-window-file-index-3", ROW[0]], "main"),
        (vec![], "main"),
        (vec![], "topic"),
    ];
    for ((path, status), (rows, branch)) in steps.into_iter().zip(shown) {
        script.says(status);
        reports(app, &[(What::RenamedTo, path)]);
        app.advance(SECOND);
        assert_eq!(lines(app), rows, "{path}");
        assert_eq!(app.read(|wb, _| wb.trace_git())["branch"], branch, "{path}");
    }
    assert!(!app.exists(&badge(app, "notes.txt")));
    assert_eq!(statuses(&script), 6);
    assert_eq!(voice.said(app), []);
}

/// A program that goes on writing has one status follow each second; one that took longer leaves the
/// disk alone for ten times as long.
#[gpui::test]
fn a_burst_has_few_statuses_follow(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = followed(app);
    let writes = |app: &mut ViewTest<Workbench>, tenths: usize| {
        for _ in 0..tenths {
            edits(app);
            app.advance(TENTH);
        }
    };
    let before = statuses(&script);
    for _ in 0..10 {
        script.says_the_same();
    }
    writes(app, 100);
    assert_eq!(statuses(&script), before + 10);
    // The next one takes half a second, and nothing else runs meanwhile.
    follow(app);
    writes(app, 5);
    script.says_the_same();
    release(app);
    assert_eq!(statuses(&script), before + 11);
    writes(app, 49);
    assert_eq!(statuses(&script), before + 11, "it rests");
    script.says_the_same();
    writes(app, 1);
    assert_eq!(statuses(&script), before + 12);
}

/// What is heard while a status runs has one more follow after its rest, whoever asked for the one
/// that runs, with no frame drawn for it; what was heard before it has none. An answer about one
/// file tells nothing of the others.
#[gpui::test]
fn what_is_heard_during_a_status_has_one_more_follow(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = followed(app);
    for follows in [true, false] {
        if follows {
            follow(app);
        } else {
            edits(app);
            hold(app);
            app.click("git-window-refresh");
        }
        let before = statuses(&script);
        edits(app);
        edits(app);
        // It runs longer than what was heard waits.
        app.elapse(SECOND * 2);
        script.says_the_same();
        release(app);
        assert_eq!(statuses(&script), before + 1);
        app.elapse(SECOND * 20 - INSTANT);
        assert_eq!(statuses(&script), before + 1, "it rests");
        script.says_the_same();
        app.elapse(INSTANT);
        assert_eq!(statuses(&script), before + 2);
        app.elapse(SECOND * 10);
        assert_eq!(statuses(&script), before + 2, "and not twice");
    }
    // A file is saved after another program changed another one.
    edits(app);
    script.says_the_same();
    app.update(|wb, _, cx| wb.git_sync(saved("notes.txt"), cx));
    app.settle();
    assert_eq!(script.asked().last(), Some(&alone(&["notes.txt"])));
    script.status(&AFTER);
    app.advance(SECOND);
    assert_eq!(script.asked().last(), Some(&Request::Status));
    assert!(app.exists(&badge(app, "README.md")));
}

/// The comparison that is open stays, and the status waits for its end. The window of the panel
/// knows that a dialog of the panel is open.
#[gpui::test]
fn an_open_comparison_stays(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = followed(app);
    script.then(Ok(comparison()));
    app.click(ROW[0]);
    let compared = |app: &ViewTest<Workbench>| {
        app.read(|wb, _| {
            let git = wb.surfaces.get(&GIT_CHANGES).expect("registered");
            assert_eq!((git.dialog)(wb), wb.git.comparison.is_some());
            wb.git.comparison.is_some()
        })
    };
    assert!(compared(app));
    let before = statuses(&script);
    edits(app);
    app.advance(SECOND * 5);
    assert!(compared(app));
    assert_eq!(statuses(&script), before);
    script.status(&AFTER);
    app.update(|wb, window, cx| wb.git_close_comparison(window, cx));
    app.settle();
    assert!(!compared(app));
    assert_eq!(statuses(&script), before + 1);
    assert!(app.exists(&badge(app, "README.md")));
}

/// A comparison that closes when the line it was opened from is gone gives the focus to its window.
#[gpui::test]
fn a_comparison_whose_line_is_gone_gives_the_focus_to_the_window(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = followed(app);
    for (gone, control) in [(false, ROW[0]), (true, "git-window-close")] {
        script.then(Ok(comparison()));
        app.click(ROW[0]);
        app.update(|wb, window, cx| {
            assert!(wb.git.comparison.is_some());
            if gone {
                wb.git.mode = GitMode::History;
            }
            wb.git_close_comparison(window, cx);
            wb.git.mode = GitMode::Changes;
        });
        app.settle();
        let focused = app.focused_control().map(|id| id.to_string());
        assert_eq!(focused.as_deref(), Some(control));
    }
}

/// Who stands on a row of the panel or of the tree stays there when another row comes before it, and
/// a form that is open keeps its text and the focus. The history that shows stays too.
#[gpui::test]
fn the_focus_a_form_and_the_history_stay(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let script = followed(app);
    app.click(&row_of(app, "src"));
    let row = cursor(app);
    assert!(row.is_some());
    app.update(|wb, window, cx| {
        let handle = wb.controls.handle(ROW[0], cx);
        window.focus(&handle, cx);
    });
    app.settle();
    let focused = |app: &mut ViewTest<Workbench>| app.focused_control().map(|id| id.to_string());
    assert_eq!(focused(app).as_deref(), Some(ROW[0]));
    script.status(&AFTER);
    edits(app);
    app.advance(SECOND);
    assert!(app.exists(&badge(app, "README.md")));
    assert_eq!(focused(app).as_deref(), Some(ROW[0]));
    assert_eq!(cursor(app), row);
    // The form of a new file, whose name is being typed.
    app.click("explorer-new-file");
    app.type_text("ma");
    script.status(&BEFORE);
    edits(app);
    app.advance(SECOND);
    assert!(!app.exists(&badge(app, "README.md")), "it followed");
    app.type_text("de.rs");
    script.says_the_same();
    app.click("explorer-name-submit");
    assert!(project.join("src/made.rs").exists());
    script.says_the_same();
    app.advance(SECOND);
    // The history, until its own next question.
    script.then(Err(GitFailure::new(GitError::Unavailable)));
    app.click("git-window-history");
    with_history(app);
    script.status(&AFTER);
    edits(app);
    app.advance(SECOND);
    assert!(app.exists(&badge(app, "README.md")));
    assert!(app.read(|wb, _| wb.git.history.is_some()));
}

/// One that follows changes nothing that shows while it runs, and nothing at all when it says what
/// the last one did.
#[gpui::test]
fn one_that_follows_shows_only_what_changed(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = followed(app);
    let rest = look(app);
    work(app);
    follow(app);
    script.says_the_same();
    release(app);
    assert_eq!(work(app).renders, 0, "it said the same");
    follow(app);
    script.then(Err(GitFailure::stale()));
    release(app);
    assert_eq!(work(app).renders, 0, "files changed meanwhile");
    follow(app);
    app.update(|_, _, cx| cx.notify());
    assert_eq!(look(app), rest, "a frame drawn while it runs");
    script.status(&AFTER);
    release(app);
    assert_eq!((work(app).decorated, lines(app).len()), (1, 2));
    // The message of a failure stays until an answer comes, and is not drawn again for the same.
    let refused = || Err(GitFailure::new(GitError::Invalid));
    script.then(refused());
    refresh(app);
    work(app);
    follow(app);
    assert_eq!(code(app), Some(GitError::Invalid));
    script.then(refused());
    release(app);
    assert_eq!(code(app), Some(GitError::Invalid));
    assert_eq!(work(app).renders, 0, "it failed the same way");
    script.status(&BEFORE);
    edits(app);
    app.elapse(SECOND);
    assert_eq!((code(app), lines(app).len()), (None, 1));
    // One that nobody asked for is shown and not said.
    let mut voice = Voice::of(app);
    script.then(refused());
    edits(app);
    app.advance(SECOND);
    assert_eq!(code(app), Some(GitError::Invalid));
    assert_eq!(voice.said(app), []);
}

/// The state of the window, which an application case waits by, has the status that follows from the
/// change on, and leaves it out of what the person waits for: until a question waits for its end.
#[gpui::test]
fn the_state_says_what_follows(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = followed(app);
    let state = |app: &ViewTest<Workbench>| {
        app.read(|wb, cx| {
            let busy = wb.trace_git()["busy"].clone();
            let pending = wb.trace_git_runs(cx)["pending"].clone();
            (busy.as_bool(), pending.as_bool())
        })
    };
    let runs = |app: &ViewTest<Workbench>| {
        app.read(|wb, cx| {
            let runs = wb.trace_git_runs(cx);
            (runs["begun"].as_u64(), runs["rests"].as_bool())
        })
    };
    let (yes, no) = (Some(true), Some(false));
    assert_eq!(state(app), (no, no));
    edits(app);
    assert_eq!(state(app), (no, yes), "it waits");
    follow(app);
    assert_eq!(state(app), (no, yes), "it runs");
    app.click(ROW[0]);
    assert_eq!(state(app), (yes, yes), "the person waits");
    script.then(Ok(comparison()));
    release(app);
    assert_eq!(state(app), (no, yes), "what it was for");
    script.says_the_same();
    app.update(|wb, window, cx| wb.git_close_comparison(window, cx));
    app.advance(SECOND);
    assert_eq!(state(app), (no, no));
    // How many statuses began, one that ended without a word among them, and until when none
    // follows the last one.
    let begun = runs(app).0.expect("a count");
    follow(app);
    app.elapse(SECOND);
    script.then(Err(GitFailure::stale()));
    release(app);
    assert_eq!(runs(app), (Some(begun + 1), yes));
    script.says_the_same();
    app.elapse(SECOND * 10);
    assert_eq!(runs(app), (Some(begun + 2), no));
}

/// What a comparison showed of a file holds for its Stage until somebody has Git asked: one that
/// follows renews nothing (`git_fs::compare`).
#[gpui::test]
fn what_a_comparison_showed_holds_until_somebody_asks(cx: &mut TestAppContext) {
    type Ask = fn(&mut ViewTest<Workbench>);

    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = followed(app);
    let asks: [(Ask, bool, &str); 3] = [
        (edits, true, "another program changed a file"),
        (refresh, false, "the person asked"),
        (
            |app| app.click("explorer-refresh"),
            false,
            "the application asked",
        ),
    ];
    for (asks, holds, who) in asks {
        app.update(|wb, _, _| wb.git.store.as_mut().expect("no question").compares());
        let before = statuses(&script);
        script.says_the_same();
        asks(app);
        app.advance(SECOND);
        assert_eq!(statuses(&script), before + 1, "{who}");
        let still = app.read(|wb, _| {
            let store = wb.git.store.as_ref();
            store.expect("no question").still_compares()
        });
        assert_eq!(still, holds, "{who}");
    }
}

/// What the person asks for while one follows does not wait for its answer, and what that one was
/// for is told by the next. A press on another control while the first one waits does nothing, as
/// when it runs.
#[gpui::test]
fn what_the_person_asks_for_goes_first(cx: &mut TestAppContext) {
    let refused = || Err(GitFailure::new(GitError::Invalid));
    let cases = [
        (ROW[0], Request::Compare(1), Ok(comparison())),
        (ROW[1], Request::Stage(1), Ok(Reply::Mutated)),
        ("git-window-refresh", Request::Status, refused()),
        ("git-window-history", Request::History, refused()),
    ];
    for (control, request, reply) in cases {
        let mut opened = open_project(cx);
        let (app, _) = opened.parts();
        let script = followed(app);
        follow(app);
        let before = script.asked().len();
        let stop = app.read(|wb, _| wb.git.stop_flag());
        app.click(control);
        assert!(stop.load(Ordering::SeqCst), "{control}: it is stopped");
        for other in ROW {
            if app.exists(other) {
                app.click(other);
            }
        }
        script.then(reply);
        script.says_the_same();
        release(app);
        let first = [Request::Status, request];
        assert_eq!(script.asked()[before..][..2], first, "{control}");
        app.update(|wb, window, cx| wb.git_close_comparison(window, cx));
        app.settle();
        if control == ROW[0] {
            let focused = app.focused_control();
            assert_eq!(focused.as_deref(), Some(control), "back on its row");
        }
        app.advance(SECOND);
        let after = &script.asked()[before + 1..];
        // Its own status tells what was heard, where it has one, or else the next one does.
        let told = after.iter().filter(|asked| **asked == Request::Status);
        assert_eq!(told.count(), 1, "{control}: {after:?}");
        let press = |asked: &&Request| matches!(asked, Request::Compare(_) | Request::Stage(_));
        assert!(
            after.iter().filter(press).count() <= 1,
            "{control}: {after:?}"
        );
    }
}

/// A press that waits for the end of one that follows goes next, whether that one ended with its
/// answer or without. It does not once its row asks about its file or shows no more, nor in a window
/// that closes: what was to be asked in its place is.
#[gpui::test]
fn a_press_that_waits_goes_with_its_row(cx: &mut TestAppContext) {
    type Act = fn(&mut ViewTest<Workbench>);
    let closes: Act = |app| app.update(|wb, _, _| wb.documents.closing = true);
    let cases: [(&str, Act, Option<Request>); 6] = [
        ("nothing else", |_| {}, Some(Request::Stage(1))),
        ("a save", save, Some(alone(&["notes.txt"]))),
        (
            "the history",
            |app| app.click("git-window-history"),
            Some(Request::History),
        ),
        ("the window closes", closes, None),
        ("another project", another_project, Some(Request::Status)),
        ("no project", |app| app.click("explorer-release"), None),
    ];
    for (why, act, next) in cases {
        for ends_first in [false, true] {
            let mut opened = open_project(cx);
            let (app, _) = opened.parts();
            let script = followed(app);
            follow(app);
            let before = script.asked().len();
            app.click(ROW[1]);
            act(app);
            if ends_first {
                script.ends_first();
                script.status(&AFTER);
            }
            release(app);
            let asked = script.asked();
            assert_eq!(asked.get(before), Some(&Request::Status), "{why}");
            assert_eq!(asked.get(before + 1), next.as_ref(), "{why}, {ends_first}");
            let staged = asked.contains(&Request::Stage(1));
            assert_eq!(staged, next == Some(Request::Stage(1)), "{why}");
        }
    }
}

/// While the Explorer or a document uses the disk and while the person edits the layout nothing
/// follows; then one does at once. One that runs already goes on to its answer.
#[gpui::test]
fn nothing_follows_while_something_else_goes_on(cx: &mut TestAppContext) {
    let mut opened = open_project_with(cx, false, 0);
    let (app, _) = opened.parts();
    let script = followed(app);
    app.click("git-window-close");
    type Act = fn(&mut ViewTest<Workbench>, bool);
    let busy: [(&str, Act); 3] = [
        ("an operation of the Explorer", |app, begins| {
            app.update(|wb, _, cx| {
                wb.explorer.busy = begins;
                cx.notify();
            });
        }),
        ("one of the documents", |app, begins| {
            app.update(|wb, _, cx| {
                wb.documents.busy = begins;
                cx.notify();
            });
        }),
        ("Edit", |app, begins| {
            app.click(if begins {
                "edit-layout"
            } else {
                "edit-conclude"
            });
        }),
    ];
    for ((why, act), says) in busy.into_iter().zip([&AFTER[..], &BEFORE, &AFTER]) {
        act(app, true);
        app.settle();
        let before = statuses(&script);
        edits(app);
        app.advance(SECOND * 5);
        assert_eq!(statuses(&script), before, "{why}");
        script.says_the_same();
        act(app, false);
        app.settle();
        assert_eq!(statuses(&script), before + 1, "{why} ended");
        follow(app);
        act(app, true);
        script.status(says);
        release(app);
        let shown = app.read(|wb, _| {
            let status = wb.git.status.as_ref().expect("a snapshot");
            status.status().changes.len()
        });
        assert_eq!(shown, says.len(), "{why} began while one ran");
        act(app, false);
        app.settle();
    }
}

/// Nobody sees what a minimised window says: one waits until the window shows again, and then begins
/// at once.
#[gpui::test]
fn one_waits_until_somebody_can_see_it(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = followed(app);
    app.cx()
        .simulate_visibility_change(WindowVisibility::Hidden);
    let before = statuses(&script);
    edits(app);
    app.elapse(SECOND * 5);
    assert_eq!(statuses(&script), before);
    script.status(&AFTER);
    app.cx()
        .simulate_visibility_change(WindowVisibility::Visible);
    app.settle();
    assert_eq!(statuses(&script), before + 1);
    assert!(app.exists(&badge(app, "README.md")));
}

/// Names that were lost may be of anything. Where the watch ended, the window's activation has one
/// follow; while it goes on, it does not.
#[gpui::test]
fn a_lost_watch_has_one_follow(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = followed(app);
    let asks = |app: &mut ViewTest<Workbench>, times: usize, why: &str| {
        let before = statuses(&script);
        for _ in 0..times {
            script.says_the_same();
        }
        app.advance(SECOND * 5);
        assert_eq!(statuses(&script) - before, times, "{why}");
    };
    let comes_back = |app: &mut ViewTest<Workbench>| {
        app.deactivate();
        app.activate();
    };
    comes_back(app);
    asks(app, 0, "it is watched");
    app.update(|wb, _, _| wb.project_watch().expect("a watch").loses());
    asks(app, 1, "names were lost");
    app.update(|wb, _, _| wb.project_watch().expect("a watch").ends());
    asks(app, 1, "the watch ended");
    comes_back(app);
    asks(app, 1, "nothing is heard any more");
    watched(app);
    asks(app, 1, "another watch opened");
    comes_back(app);
    asks(app, 0, "it is watched again");
}

/// At rest there is no timer, no frame and no question, whatever a build writes in a folder that
/// Git ignores and whichever locks and objects come and go. The status brings the folders with it.
#[gpui::test]
fn what_no_status_tells_leaves_the_window_at_rest(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = followed(app);
    let ignores = |app: &mut ViewTest<Workbench>, folders: &[&str]| {
        app.update(|wb, _, _| wb.git.store.as_mut().expect("no question").ignores(folders));
        script.says_the_same();
        edits(app);
        app.advance(SECOND);
    };
    ignores(app, &["target"]);
    app.fire_timers();
    let (before, frames) = (statuses(&script), app.frames_requested());
    work(app);
    for n in 0..100 {
        let object = format!(r"target\debug\{n}.o");
        reports(
            app,
            &[
                (What::Added, object.as_str()),
                (What::Modified, "target"),
                (What::Added, r".git\index.lock"),
                (What::Removed, r".git\index.lock"),
                (What::Added, r".git\objects\ab\cdef"),
            ],
        );
    }
    // Whole rounds of the project memory's timers, which are due then as after any tick.
    app.elapse(MEMORY_TICK[1] * 4);
    assert_eq!((work(app).renders, app.frames_requested()), (0, frames));
    assert_at_rest(app, &[]);
    assert_eq!(statuses(&script), before);
    // A failure says nothing of the folders: the last ones stay.
    script.then(Err(GitFailure::new(GitError::Invalid)));
    refresh(app);
    let builds = |app: &mut ViewTest<Workbench>| {
        reports(app, &[(What::Added, r"target\debug\main.o")]);
        app.advance(SECOND * 5);
    };
    builds(app);
    assert_eq!(statuses(&script), before + 1);
    // Git ignores it no more: what happened there since that status has one more follow.
    ignores(app, &[]);
    assert_eq!(statuses(&script), before + 2);
    script.says_the_same();
    app.advance(SECOND);
    assert_eq!(statuses(&script), before + 3);
    script.says_the_same();
    builds(app);
    assert_eq!(statuses(&script), before + 4);
}

/// A project that did not fit in a status is not asked about for what changes in it, but for other
/// rules of what Git ignores. One without a repository is asked about when one comes.
#[gpui::test]
fn a_project_that_cannot_be_asked_about_waits_for_what_can_change_that(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = followed(app);
    for (failure, still, comes, more) in [
        (GitError::Limit, "notes.txt", r"src\.gitignore", 0),
        (GitError::NotRepository, ".gitignore", ".git", 1),
    ] {
        script.then(Err(GitFailure::new(failure)));
        refresh(app);
        assert_eq!(code(app), Some(failure));
        let before = statuses(&script);
        reports(app, &[(What::Modified, still), (What::Added, r"src\x.rs")]);
        app.elapse(INSTANT);
        assert_eq!(app.read(|wb, _| wb.git.due()), None, "nothing is awaited");
        app.advance(SECOND * 5);
        assert_eq!(statuses(&script), before, "{failure:?}");
        script.status(&BEFORE);
        reports(app, &[(What::Added, comes)]);
        app.advance(SECOND);
        assert_eq!(statuses(&script), before + 1, "{failure:?}");
        assert!(app.exists(&badge(app, "notes.txt")));
        // Nothing was heard of the repository before that status.
        script.says_the_same();
        app.advance(SECOND * 5);
        assert_eq!(statuses(&script), before + 1 + more, "{failure:?}");
        if more == 0 {
            // The reply that nothing took.
            refresh(app);
        }
    }
    // Rules that come while the status runs which then does not fit lift its hold too.
    hold(app);
    app.click("git-window-refresh");
    reports(app, &[(What::Modified, ".gitignore")]);
    script.then(Err(GitFailure::new(GitError::Limit)));
    release(app);
    assert_eq!(code(app), Some(GitError::Limit));
    let before = statuses(&script);
    script.status(&BEFORE);
    app.advance(SECOND);
    assert_eq!(statuses(&script), before + 1);
    assert_eq!(code(app), None);
}
