//! After an index action wrote the index: the window is free at once, while the rows wait for
//! the status of the whole project that the action owes, whatever is saved meanwhile, and not
//! for ever. The project is real; Git's replies and its time are scripted ([`Script`]).
use std::sync::atomic::Ordering;
use std::time::Duration;

use geppio_core::apps::code::GitMode;
use geppio_core::git::{GitError, GitFailure};
use geppui::Announce;
use geppui::testing::ViewTest;
use gpui::{Context, TestAppContext};

use super::tests_explorer::{Opened, open_project, row_of};
use super::tests_explorer_listing::pause;
use super::tests_git::{Script, alone, another_project, lines, refresh, saved, with_one_change};
use super::tests_git_running::{ROW, hold, look, places, release, save, step};
use super::tests_said::{Voice, so};
use crate::explorer_view::Closing;
use crate::git_fs::{Reply, Request};
use crate::git_queue::{AGAIN, AGAIN_FOR, Asking, DiskChange};
use crate::i18n::{Msg, Text, text};
use crate::workbench::Workbench;

const INSTANT: Duration = Duration::from_millis(1);

/// "Preparar" of `notes.txt` runs, held back before its write, as each query after it.
fn stage(app: &mut ViewTest<Workbench>, script: &Script) {
    act(app, script, ROW[1]);
}

/// The same for the action `control`.
fn act(app: &mut ViewTest<Workbench>, script: &Script, control: &str) {
    script.then(Ok(Reply::Mutated));
    hold(app);
    app.click(control);
    assert!(app.read(|wb, _| wb.git.index_writing()));
}

/// The index is written, and the status that the action owes starts, held back.
fn staged(app: &mut ViewTest<Workbench>, script: &Script) {
    stage(app, script);
    step(app);
    assert!(waits(app));
}

/// The status of the whole project runs, and the rows from before the action wait for it.
fn waits(app: &mut ViewTest<Workbench>) -> bool {
    let (asking, error) = app.read(|wb, _| (wb.git.asking, wb.git.error.is_some()));
    asking == Some(Asking::Project) && !error && lines(app) == [ROW[0]]
}

/// The window says that the index was written and that Git then failed with `kind`.
fn gave_up(app: &mut ViewTest<Workbench>, kind: GitError) -> bool {
    let (code, error) = app.read(|wb, _| (wb.git.code, wb.git.error.as_ref().map(text)));
    let said = Text::new(Msg::GitIndexRefreshFailed).arg(kind.message());
    code == Some(kind) && error == Some(text(&said)) && lines(app).is_empty()
}

/// What the window asked since the first status.
fn asked(script: &Script) -> Vec<Request> {
    script.asked().split_off(1)
}

/// The action, then the status of the whole project `statuses` times.
fn stage_and(statuses: usize) -> Vec<Request> {
    let mut asked = vec![Request::Status; statuses];
    asked.insert(0, Request::Stage(1));
    asked
}

#[gpui::test]
fn the_window_is_free_once_the_index_is_written(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    let held = |app: &ViewTest<Workbench>| {
        app.read(|wb, _| {
            [
                wb.documents_disabled(),
                wb.explorer_disabled(),
                wb.git.interactive,
                !wb.quick_open_available(),
            ]
        })
    };
    assert_eq!(held(app), [false; 4]);
    stage(app, &script);
    assert_eq!(held(app), [true; 4]);
    let writing = look(app);
    // The index is written: the status runs, and the rows and the line above them look the
    // same, dimmed and in their places.
    step(app);
    assert!(waits(app));
    assert_eq!(held(app), [false; 4]);
    assert_eq!(look(app), writing);
    assert_eq!(writing[2].1, ["disabled"]);
    assert_eq!(writing[3].1, ["disabled"]);
    // No action and no comparison starts from them, and the history can be looked at.
    app.click(ROW[1]);
    app.click(ROW[0]);
    app.click("git-window-history");
    assert_eq!(app.read(|wb, _| wb.git.mode), GitMode::History);
    app.click("git-window-changes");
    assert!(waits(app));
    script.status(&[(2, "notes.txt", 'M', ' ')]);
    release(app);
    assert_eq!(asked(&script), stage_and(1));
    assert_eq!(lines(app), ["git-window-file-index-2"]);
    assert!(app.read(|wb, _| !wb.git.hold.owes()));
    // The same for "Despreparar".
    act(app, &script, "git-window-action-index-2");
    assert_eq!(held(app), [true; 4]);
    step(app);
    assert_eq!(held(app), [false; 4]);
    app.click("git-window-action-index-2");
    script.status(&[(3, "notes.txt", ' ', 'M')]);
    release(app);
    assert_eq!(asked(&script)[2..], [Request::Unstage(2), Request::Status]);
    assert_eq!(lines(app), ["git-window-file-working-3"]);
}

#[gpui::test]
fn text_is_typed_and_saved_while_the_status_of_an_index_action_runs(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let script = Script::install(app);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    refresh(app);
    app.click(&row_of(app, "notes.txt"));
    app.click("editor-left-1");
    let on_disk = || std::fs::read_to_string(project.join("notes.txt")).expect("the file");
    let before = on_disk();
    // An operation of the documents ends while the index is written: the text is read-only.
    script.then(Ok(Reply::Mutated));
    hold(app);
    app.update(|wb, _, cx| {
        wb.git_query(Request::Stage(1), cx);
        wb.document_end(cx);
    });
    app.settle();
    app.type_text("x");
    app.press("ctrl-s");
    assert_eq!(on_disk(), before);
    // Once it is written the text takes keys again, and a save reaches the disk.
    step(app);
    app.type_text("y");
    app.press("ctrl-s");
    let after = on_disk();
    assert_eq!(after.len(), before.len() + 1);
    assert!(after.contains('y'), "{after:?}");
    // The save stopped the status; it starts again, about the whole project: the file alone
    // would be put among rows from before the action.
    step(app);
    script.status(&[(2, "notes.txt", 'M', 'M')]);
    release(app);
    assert_eq!(asked(&script), stage_and(2));
    assert!(app.read(|wb, _| wb.git.error.is_none() && wb.git.status.is_some()));
}

#[gpui::test]
fn the_rows_wait_in_their_places_until_the_status_can_start(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    stage(app, &script);
    let writing = look(app);
    // The documents hold the disk as the index is written: the status waits for them.
    app.update(|wb, _, _| wb.documents.busy = true);
    step(app);
    assert!(app.read(|wb, _| !wb.git.running));
    let waiting = look(app);
    assert_eq!(places(&waiting), places(&writing));
    assert_eq!(waiting[3].1, ["disabled"]);
    app.click(ROW[1]);
    script.status(&[(2, "notes.txt", 'M', ' ')]);
    app.update(|wb, _, cx| wb.document_end(cx));
    release(app);
    assert_eq!(asked(&script), stage_and(1));
    assert_eq!(lines(app), ["git-window-file-index-2"]);
}

#[gpui::test]
fn a_close_waits_for_the_index_and_not_for_the_status(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    stage(app, &script);
    pause(app);
    let closes = app.update(|wb, window, cx| wb.close_requested(window, cx));
    assert!(!closes);
    assert_eq!(app.read(|wb, _| wb.explorer.closing), Closing::Waiting);
    // The index is written: the close goes on to remembering the project (held back), and no
    // status starts, then or at the next frames.
    step(app);
    app.update(|_, _, cx| cx.notify());
    app.settle();
    assert_eq!(app.read(|wb, _| wb.explorer.closing), Closing::Saving);
    assert!(app.read(|wb, cx| {
        let now = crate::disk_follow::disk_now(cx);
        !wb.git.running && !wb.git_wants_drain(now)
    }));
    assert_eq!(asked(&script), stage_and(0));
}

#[gpui::test]
fn a_close_does_not_wait_for_the_status_and_stops_it(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    staged(app, &script);
    // The close goes on at once, to remembering the project (held back).
    pause(app);
    let stop = app.read(|wb, _| wb.git.stop_flag());
    let closes = app.update(|wb, window, cx| wb.close_requested(window, cx));
    assert!(!closes);
    assert_eq!(app.read(|wb, _| wb.explorer.closing), Closing::Saving);
    assert!(!stop.load(Ordering::SeqCst));
    // The window goes, and the status with it. No frame can be drawn after it, so this does not
    // settle.
    let view = app.view().clone();
    let cx = app.cx();
    cx.update(|_, cx| view.update(cx, |wb, cx| wb.explorer_close_now(cx)));
    assert!(stop.load(Ordering::SeqCst));
    assert!(cx.windows().is_empty());
}

#[gpui::test]
fn no_action_starts_in_a_window_that_closes(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    // The drafts are being decided.
    app.update(|wb, _, _| wb.documents.closing = true);
    app.click(ROW[1]);
    assert_eq!(asked(&script), []);
    app.update(|wb, _, _| wb.documents.closing = false);
    // They were, and the project is being remembered (held back).
    pause(app);
    let closes = app.update(|wb, window, cx| wb.close_requested(window, cx));
    assert!(!closes);
    assert_eq!(app.read(|wb, _| wb.explorer.closing), Closing::Saving);
    app.click(ROW[1]);
    assert_eq!(asked(&script), []);
    assert!(app.read(|wb, _| !wb.git.running));
}

#[gpui::test]
fn no_status_starts_in_a_window_that_closes(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    // The drafts are being decided, and one is saved.
    app.update(|wb, _, _| wb.documents.closing = true);
    save(app);
    assert_eq!(asked(&script), []);
    // The window stays: the question starts.
    script.status(&[(2, "notes.txt", ' ', 'M')]);
    app.update(|wb, _, cx| {
        wb.documents.closing = false;
        cx.notify();
    });
    app.settle();
    assert_eq!(asked(&script), [alone(&["notes.txt"])]);
    assert_eq!(lines(app), ["git-window-file-working-2"]);
}

#[gpui::test]
fn saves_put_the_status_off_for_a_time_only(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    staged(app, &script);
    // Each save stops the status that runs, and another starts: the last one just in time.
    let saves = 20;
    for _ in 0..saves {
        script.pass(AGAIN_FOR / saves);
        save(app);
        step(app);
        assert!(waits(app));
    }
    let statuses = usize::try_from(saves).expect("a small number");
    assert_eq!(asked(&script), stage_and(statuses));
    // The next one is not followed by another: the window says why the rows are gone, and
    // waits for "Atualizar".
    script.pass(INSTANT);
    save(app);
    release(app);
    assert_eq!(asked(&script), stage_and(statuses + 1));
    assert!(gave_up(app, GitError::Stale));
    save(app);
    assert_eq!(asked(&script).len(), statuses + 2, "a save asks nothing");
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    app.click("git-window-refresh");
    assert_eq!(lines(app), [ROW[0]]);
    // The same when Git had answered just before the save: its answer is from before the save.
    staged(app, &script);
    script.pass(AGAIN_FOR + INSTANT);
    script.ends_first();
    script.status(&[(9, "notes.txt", 'M', ' ')]);
    save(app);
    release(app);
    assert!(gave_up(app, GitError::Stale));
}

/// The time counts from the first status on: what holds it back before does not use it up.
#[gpui::test]
fn the_time_counts_once_a_status_can_start(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    stage(app, &script);
    app.update(|wb, _, _| wb.documents.busy = true);
    step(app);
    script.pass(AGAIN_FOR * 2);
    app.update(|wb, _, cx| wb.document_end(cx));
    app.settle();
    assert!(waits(app));
    script.pass(AGAIN_FOR);
    save(app);
    step(app);
    assert!(waits(app));
}

/// A replacement in many files writes them one after the other, each a document operation of
/// its own: the status that an action owes waits for the last one.
#[gpui::test]
fn a_replacement_in_many_files_starts_one_status(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    one_status_after(&mut opened, |wb, _| wb.search.review.finish_apply());
}

/// The same for one that something else in the project cuts short.
#[gpui::test]
fn a_replacement_that_is_cut_short_starts_one_status(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    one_status_after(&mut opened, |wb, cx| wb.search_sync(true, cx));
}

/// Three files of a replacement are written after an index action, and then it ends as `ends`.
fn one_status_after(
    opened: &mut Opened,
    ends: impl FnOnce(&mut Workbench, &mut Context<Workbench>),
) {
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    script.then(Ok(Reply::Mutated));
    hold(app);
    app.click(ROW[1]);
    app.update(|wb, _, _| wb.search.review.applying = true);
    step(app);
    for file in ["notes.txt", "README.md", "src/lib.rs"] {
        app.update(|wb, _, cx| {
            wb.document_begin(cx);
            wb.git_sync(saved(file), cx);
            wb.document_end(cx);
        });
        app.settle();
        assert!(app.read(|wb, _| !wb.git.running), "{file}");
    }
    script.status(&[(2, "notes.txt", 'M', ' ')]);
    app.update(|wb, _, cx| {
        ends(wb, cx);
        cx.notify();
    });
    release(app);
    assert_eq!(asked(&script), stage_and(1));
    assert_eq!(lines(app), ["git-window-file-index-2"]);
}

#[gpui::test]
fn a_status_asked_for_again_counts_the_time_anew(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    staged(app, &script);
    // "Atualizar", while the status waits for the documents after a save stopped it.
    script.pass(AGAIN_FOR);
    save(app);
    app.update(|wb, _, _| wb.documents.busy = true);
    step(app);
    assert!(app.read(|wb, _| !wb.git.running && wb.git.hold.owes()));
    app.click("git-window-refresh");
    app.update(|wb, _, cx| wb.document_end(cx));
    app.settle();
    for refreshed in [false, true] {
        assert!(waits(app));
        script.pass(AGAIN_FOR);
        save(app);
        step(app);
        assert!(waits(app));
        if !refreshed {
            // The Explorer's.
            app.update(|wb, _, cx| wb.git_sync(Some(DiskChange::Everything), cx));
            step(app);
        }
    }
    script.status(&[(2, "notes.txt", 'M', ' ')]);
    release(app);
    assert_eq!(lines(app), ["git-window-file-index-2"]);
}

#[gpui::test]
fn a_status_that_fails_by_itself_starts_again_a_few_times(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    let again = usize::from(AGAIN);
    for kind in [GitError::Stale, GitError::Unavailable] {
        // Another program changes files, and the last status that may start is complete.
        let before = script.asked().len();
        script.then(Ok(Reply::Mutated));
        for _ in 0..again {
            script.then(Err(GitFailure::new(kind)));
        }
        script.status(&[(1, "notes.txt", ' ', 'M')]);
        app.click(ROW[1]);
        assert_eq!(script.asked()[before..], stage_and(again + 1));
        assert_eq!(lines(app), [ROW[0]]);
        assert!(app.read(|wb, _| wb.git.error.is_none()));
        // It fails too: the window says so and stops asking.
        let before = script.asked().len();
        script.then(Ok(Reply::Mutated));
        for _ in 0..=again {
            script.then(Err(GitFailure::new(kind)));
        }
        app.click(ROW[1]);
        save(app);
        assert_eq!(script.asked()[before..], stage_and(again + 1));
        assert!(gave_up(app, kind));
        script.status(&[(1, "notes.txt", ' ', 'M')]);
        refresh(app);
        assert_eq!(lines(app), [ROW[0]]);
    }
}

#[gpui::test]
fn any_other_failure_after_the_write_shows_at_once(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    let mut voice = Voice::of(app);
    // A project that did not fit may fit after another `.gitignore`; the rest waits for
    // "Atualizar".
    for (kind, fits) in [
        (GitError::Timeout, true),
        (GitError::Limit, true),
        (GitError::Unsupported, false),
        (GitError::Uncertain, false),
    ] {
        let before = script.asked().len();
        script.then(Ok(Reply::Mutated));
        script.then(Err(GitFailure::new(kind)));
        app.click(ROW[1]);
        assert!(gave_up(app, kind), "{kind:?}");
        let why = Text::new(Msg::GitIndexRefreshFailed).arg(kind.message());
        assert_eq!(voice.said(app), [so(Announce::Alert, why)]);
        save(app);
        assert_eq!(script.asked()[before..], stage_and(1));
        script.status(&[(1, "notes.txt", ' ', 'M')]);
        app.update(|wb, _, cx| wb.git_sync(saved(".gitignore"), cx));
        app.settle();
        let asks = script.asked()[before..] == stage_and(2);
        assert_eq!((asks, gave_up(app, kind)), (fits, !fits), "{kind:?}");
        if !fits {
            refresh(app);
        }
        assert_eq!(lines(app), [ROW[0]]);
        assert!(app.read(|wb, _| wb.git.error.is_none()));
    }
}

#[gpui::test]
fn an_action_that_wrote_nothing_leaves_the_rows(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    let mut voice = Voice::of(app);
    for kind in [GitError::Timeout, GitError::Limit, GitError::Unsupported] {
        // Its words are its own, the row can start another, and a save asks about its file.
        let before = script.asked().len();
        script.then(Err(GitFailure::new(kind)));
        app.click(ROW[1]);
        let (code, error) = app.read(|wb, _| (wb.git.code, wb.git.error.as_ref().map(text)));
        assert_eq!(code, Some(kind));
        assert_eq!(error, Some(text(&Text::from(kind.message()))));
        assert_eq!(voice.said(app), [so(Announce::Alert, kind.message())]);
        assert_eq!(lines(app), [ROW[0]]);
        assert!(look(app)[3].1.is_empty(), "the action is enabled");
        script.status(&[(1, "notes.txt", ' ', 'M')]);
        save(app);
        let asked = [Request::Stage(1), alone(&["notes.txt"])];
        assert_eq!(script.asked()[before..], asked);
    }
    // Neither does a comparison that fails, which says so.
    let kind = GitError::Timeout;
    script.then(Err(GitFailure::new(kind)));
    app.click(ROW[0]);
    assert_eq!(voice.said(app), [so(Announce::Alert, kind.message())]);
    assert_eq!(lines(app), [ROW[0]]);
}

#[gpui::test]
fn an_action_of_uncertain_outcome_waits_for_refresh(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    script.then(Err(GitFailure::new(GitError::Uncertain)));
    app.click(ROW[1]);
    assert_eq!(app.read(|wb, _| wb.git.code), Some(GitError::Uncertain));
    assert!(lines(app).is_empty());
    save(app);
    app.update(|wb, _, cx| wb.git_sync(saved(".gitignore"), cx));
    app.settle();
    assert_eq!(asked(&script), stage_and(0), "nothing is asked");
    // The history's panel says so too: what it shows is of the same repository.
    app.click("git-window-history");
    assert!(app.exists("git-window-error"));
    app.click("git-window-changes");
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    app.click("git-window-refresh");
    assert_eq!(lines(app), [ROW[0]]);
}

#[gpui::test]
fn another_project_owes_nothing_to_an_index_action(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    staged(app, &script);
    another_project(app);
    assert!(app.read(|wb, _| !wb.git.hold.owes()));
    // Its own status fails, once and with its own words.
    script.then(Err(GitFailure::new(GitError::Unsupported)));
    release(app);
    assert_eq!(asked(&script), stage_and(2));
    let error = app.read(|wb, _| wb.git.error.as_ref().map(text));
    let words = Text::from(GitError::Unsupported.message());
    assert_eq!(error, Some(text(&words)));
}
