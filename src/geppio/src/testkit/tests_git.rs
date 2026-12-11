//! Git while the disk changes through the app: the badges and the panel's lines stay until
//! the next status replaces them in one step, and what the snapshot authorizes waits for
//! that status; a root change and a failed status still clear the snapshot; and what a new
//! snapshot costs the Explorer's tree. The project is real; Git's replies are scripted
//! ([`Script`]), so each test decides what every status says.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use geppio_core::explorer::{ExplorerSession, NodeId, NodeKind};
use geppio_core::git::{GitChange, GitError, GitFailure, GitStatus};
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::tests_explorer::{Memory, id_of, node, open_project, open_project_with, row_of};
use super::tests_rest::assert_at_rest;
use crate::explorer_tree::Work;
use crate::git_fs::{Reply, Request};
use crate::git_view::DiskChange;
use crate::workbench::Workbench;
use geppui::list::OVERSCAN;

/// Git's scripted replies, in order, and the requests the window asked of them.
#[derive(Clone, Default)]
struct Script(Arc<Mutex<Scripted>>);

#[derive(Default)]
struct Scripted {
    replies: VecDeque<Result<Reply, GitFailure>>,
    asked: Vec<Request>,
}

impl Script {
    /// The script as `app`'s Git: every operation takes its next reply (none left is a
    /// failure).
    fn install(app: &mut ViewTest<Workbench>) -> Self {
        let script = Self::default();
        let held = script.clone();
        app.update(|wb, _, _| {
            wb.git.runner = Arc::new(move |_, request, _, _| held.reply(request));
        });
        script
    }

    fn reply(&self, request: Request) -> Result<Reply, GitFailure> {
        let mut script = self.0.lock().expect("the script");
        script.asked.push(request);
        script
            .replies
            .pop_front()
            .unwrap_or(Err(GitFailure::new(GitError::Unavailable)))
    }

    /// The next reply.
    fn then(&self, reply: Result<Reply, GitFailure>) {
        self.0.lock().expect("the script").replies.push_back(reply);
    }

    /// The next status: `changes` as (id, name, index column, working column).
    fn status(&self, changes: &[(u64, &str, char, char)]) {
        self.then(Ok(Reply::Status(snapshot(changes))));
    }

    /// What the window asked so far.
    fn asked(&self) -> Vec<Request> {
        self.0.lock().expect("the script").asked.clone()
    }
}

/// A snapshot of the project on `main` with `changes`, each stageable or unstageable as its
/// columns say.
fn snapshot(changes: &[(u64, &str, char, char)]) -> GitStatus {
    GitStatus {
        name: "project".into(),
        branch: "main".into(),
        detached: false,
        changes: changes
            .iter()
            .map(|&(id, name, index, working)| GitChange {
                id,
                name: name.into(),
                previous: None,
                index,
                working,
                conflict: false,
                untracked: false,
                stage: working != ' ',
                unstage: index != ' ',
                action_reason: None,
            })
            .collect(),
    }
}

/// "Atualizar Git": the next scripted status runs and the window shows it.
fn refresh(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, cx| wb.git_refresh(cx));
    app.settle();
}

/// The floating Git window, beside the Explorer: its lines are `git-window-file-…`.
fn open_git_window(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, cx| wb.floating_open(crate::floating::Kind::Git, None, cx));
    app.settle();
}

fn badge(app: &ViewTest<Workbench>, name: &str) -> String {
    format!("explorer-badge-{}", id_of(app, name).0)
}

fn work(app: &ViewTest<Workbench>) -> Work {
    app.read(|wb, _| wb.explorer.tree.take_work())
}

/// The Git lines the floating window shows, by id.
fn lines(app: &mut ViewTest<Workbench>) -> Vec<&'static str> {
    let mut lines: Vec<&str> = app
        .ids()
        .into_iter()
        .filter(|id| id.starts_with("git-window-file-"))
        .collect();
    lines.sort_unstable();
    lines
}

/// The project's Git snapshot shows `notes.txt` modified, in the Explorer and in the
/// floating Git window.
fn with_one_change(app: &mut ViewTest<Workbench>) -> Script {
    let script = Script::install(app);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    refresh(app);
    open_git_window(app);
    assert!(app.exists(&badge(app, "notes.txt")));
    assert_eq!(lines(app), ["git-window-file-working-1"]);
    script
}

/// The Git panels drawn while a status was asked for or running since the last call, and
/// those that drew the snapshot's lines.
fn waiting_panels(app: &ViewTest<Workbench>) -> (usize, usize) {
    app.read(|wb, _| wb.git.runs.take_waiting_panels())
}

/// The test-only state of the status queries (`gitRun`), checked to hold numbers only (and
/// a failure's code): the results the window took and the last one.
fn git_run(app: &ViewTest<Workbench>) -> (u64, serde_json::Value) {
    let state = app.read(|wb, _| wb.trace_git_runs());
    let last = state["last"].clone();
    for (key, value) in last.as_object().into_iter().flatten() {
        match key.as_str() {
            "error" => assert!(value.is_null() || value.is_string(), "{last}"),
            "phasesUs" => {
                let phases = value.as_object().expect("the phases");
                assert_eq!(phases.len(), 11, "{last}");
                assert!(phases.values().all(serde_json::Value::is_u64), "{last}");
            }
            _ => assert!(value.is_u64() || value.is_null(), "{key} in {last}"),
        }
    }
    (state["applied"].as_u64().expect("a count"), last)
}

/// The active document's length.
fn text_length(app: &ViewTest<Workbench>) -> Option<u64> {
    app.read(|wb, cx| wb.trace_documents(cx)["textLength"].as_u64())
}

#[gpui::test]
fn a_save_keeps_the_badges_until_the_next_status(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let script = Script::install(app);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    refresh(app);
    // `notes.txt` opened and changed (the floating window would cover the editor), then the
    // Git window opened beside the Explorer.
    app.click(&row_of(app, "notes.txt"));
    app.click("editor-left-1");
    app.type_text("x");
    assert_eq!(text_length(app), Some(7));
    open_git_window(app);
    assert!(app.exists(&badge(app, "notes.txt")));
    assert_eq!(lines(app), ["git-window-file-working-1"]);
    // Saved; the status after the save adds `README.md`.
    script.status(&[(2, "notes.txt", ' ', 'M'), (3, "README.md", ' ', 'M')]);
    work(app);
    waiting_panels(app);
    let (applied, _) = git_run(app);
    app.press("ctrl-s");
    let saved = std::fs::read_to_string(project.join("notes.txt")).expect("the saved file");
    assert!(
        saved.len() == 7 && saved.contains('x'),
        "the save reached the disk: {saved:?}"
    );
    // Every frame from the keystroke to the new snapshot drew the Explorer with its badges,
    // and the new snapshot replaced the old one in one step. The Git window drew frames while
    // the status waited and ran, each with the snapshot's line.
    let work = work(app);
    assert!(work.renders > 1, "{work:?}");
    assert_eq!((work.bare, work.decorated), (0, 1), "{work:?}");
    let (drawn, with_lines) = waiting_panels(app);
    assert!(drawn > 0, "no panel drawn while the status waited or ran");
    assert_eq!(with_lines, drawn, "a panel drawn without its lines");
    let (now, last) = git_run(app);
    assert_eq!(
        (now, &last["changes"]),
        (applied + 1, &serde_json::json!(2))
    );
    assert_eq!(script.asked(), [Request::Status, Request::Status]);
    assert!(app.exists(&badge(app, "README.md")));
    assert_eq!(
        lines(app),
        ["git-window-file-working-2", "git-window-file-working-3"]
    );
}

#[gpui::test]
fn stage_waits_for_the_pending_status(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    // A save is written: the status that follows waits while the documents hold the disk.
    app.update(|wb, _, cx| {
        wb.documents.busy = true;
        wb.git_sync(Some(DiskChange::Saved), cx);
    });
    app.settle();
    assert!(app.read(|wb, _| wb.git.pending));
    assert!(app.exists(&badge(app, "notes.txt")), "the badge stays");
    assert_eq!(lines(app), ["git-window-file-working-1"], "the line stays");
    // Neither its action nor its comparison starts from the snapshot about to be replaced.
    app.click("git-window-action-working-1");
    app.click("git-window-file-working-1");
    assert_eq!(script.asked(), [Request::Status]);
    // The save ends; its status replaces the snapshot, whose action then runs.
    script.status(&[(2, "notes.txt", ' ', 'M')]);
    app.update(|wb, _, cx| wb.document_end(cx));
    app.settle();
    assert!(!app.read(|wb, _| wb.git.pending));
    assert_eq!(lines(app), ["git-window-file-working-2"]);
    script.then(Ok(Reply::Mutated));
    script.status(&[(3, "notes.txt", 'M', ' ')]);
    app.click("git-window-action-working-2");
    assert_eq!(
        script.asked(),
        [
            Request::Status,
            Request::Status,
            Request::Stage(2),
            Request::Status
        ]
    );
    assert_eq!(lines(app), ["git-window-file-index-3"]);
}

#[gpui::test]
fn a_root_change_still_clears_the_badges(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    with_one_change(app);
    // Another project, with a `notes.txt` of its own and no grant behind it: its status
    // never starts, and the previous project's snapshot never shows for it.
    let root = node(999, "other".into(), NodeKind::Directory);
    let notes = node(1000, "notes.txt".into(), NodeKind::File);
    let mut memory = Memory {
        root,
        listings: [(NodeId(999), vec![notes])].into_iter().collect(),
    };
    let mut session = ExplorerSession::new();
    session.select(&mut memory);
    work(app);
    app.update(|wb, _, cx| {
        wb.explorer.update(None, |s| s.replace_with(session));
        wb.git_sync(None, cx);
    });
    app.settle();
    assert!(app.exists(&row_of(app, "notes.txt")));
    assert!(!app.exists(&badge(app, "notes.txt")));
    assert!(lines(app).is_empty());
    assert!(app.read(|wb, _| wb.git.status.is_none()));
    let work = work(app);
    assert_eq!((work.badged, work.decorated), (0, 1), "{work:?}");
}

#[gpui::test]
fn a_failed_status_still_shows_its_message(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    let failure = GitFailure::new(GitError::Timeout);
    script.then(Err(failure));
    app.update(|wb, _, cx| wb.git_sync(Some(DiskChange::Saved), cx));
    app.settle();
    assert!(!app.exists(&badge(app, "notes.txt")));
    assert!(lines(app).is_empty());
    let (status, code, error) = app.read(|wb, _| {
        let error = wb.git.error.as_ref().map(crate::i18n::text);
        (wb.git.status.is_some(), wb.git.code, error)
    });
    assert_eq!((status, code), (false, Some(GitError::Timeout)));
    let message = crate::i18n::Text::from(failure.message());
    assert_eq!(error, Some(crate::i18n::text(&message)));
    // What the cases read: the failure's code, and the status result the window took.
    assert_eq!(app.read(|wb, _| wb.trace_git())["error"], "timeout");
    let (_, last) = git_run(app);
    assert_eq!(last["error"], "timeout");
    assert!(last["changes"].is_null());
}

#[gpui::test]
fn a_snapshot_that_differs_in_one_path_rebuilds_only_the_shown_rows(cx: &mut TestAppContext) {
    // 65 rows: the project, `docs`, `src`, `notes.txt`, `README.md` and 60 files, more than
    // the tree shows.
    let mut opened = open_project_with(cx, true, 60);
    let (app, _) = opened.parts();
    let script = Script::install(app);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    refresh(app);
    let (rows, laid, shown) = app.read(|wb, _| {
        let state = wb.explorer.tree.state();
        let list = state.list();
        (
            state.shown(),
            list.rendered_range().len(),
            list.visible_range().len(),
        )
    });
    assert_eq!(rows, 65);
    assert!(
        shown <= laid && laid <= shown + 2 * OVERSCAN && laid < rows,
        "{laid} {shown}"
    );
    // The next snapshot adds `f00.txt`, the first file below the folders.
    script.status(&[(2, "notes.txt", ' ', 'M'), (3, "f00.txt", ' ', 'M')]);
    work(app);
    refresh(app);
    let work = work(app);
    // Three frames: the query running, whose Git line above the tree is shorter, so the tree
    // lays out one row more; its snapshot, the line back to its height; and the frame the
    // tree's list draws once more after its height changed. Each builds the rows it lays out
    // and reads their names and descriptions, with the old badge (`notes.txt`) then the new
    // ones (`notes.txt`, `f00.txt`). The badges are made once, from the new snapshot; the
    // hierarchy is not asked about and the tree is not synced.
    let built = (laid + 1) + 2 * laid;
    assert_eq!(
        work,
        Work {
            asked: 0,
            renders: 3,
            built,
            names: built,
            described: built,
            syncs: 0,
            decorated: 1,
            badged: 1 + 2 + 2,
            bare: 0,
            folded: 0,
            recomputed: 0,
        }
    );
    assert!(app.exists(&badge(app, "f00.txt")));
    // Nothing is left running: once the opening's clicks lapse (a tooltip's delay that
    // nothing waits for), only the project memory's tick stays armed.
    app.fire_timers();
    assert_at_rest(app, &[]);
}

#[gpui::test]
fn a_save_during_a_status_keeps_the_shown_snapshot_until_its_own(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    // A status starts, and a save comes before it ends: its reply is outdated by the save
    // and never shows; the status after the save replaces the shown snapshot.
    script.status(&[(2, "notes.txt", ' ', 'M'), (3, "f00.txt", ' ', 'M')]);
    script.status(&[(4, "notes.txt", ' ', 'M'), (5, "README.md", ' ', 'M')]);
    let (applied, _) = git_run(app);
    work(app);
    app.update(|wb, _, cx| {
        wb.git_refresh(cx);
        wb.git_sync(Some(DiskChange::Saved), cx);
    });
    app.settle();
    assert_eq!(script.asked(), [Request::Status; 3]);
    let work = work(app);
    assert_eq!((work.bare, work.decorated), (0, 1), "{work:?}");
    assert_eq!(
        lines(app),
        ["git-window-file-working-4", "git-window-file-working-5"]
    );
    assert_eq!(
        git_run(app).0,
        applied + 1,
        "only the save's status was taken"
    );
}
