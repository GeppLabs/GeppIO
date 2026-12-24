//! Git while the disk changes through the app: a file the app wrote is asked about alone, and
//! what asks about everything, or nothing; the badges and the panel's lines stay until the
//! next answer replaces them in one step, and what the snapshot authorizes waits for it; a
//! root change and a failed status still clear the snapshot; and what a new snapshot costs
//! the Explorer's tree. The project is real; Git's replies are scripted
//! ([`Script`]), so each test decides what every status says.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use geppio_core::explorer::{ExplorerSession, NodeId, NodeKind};
use geppio_core::git::history::Page;
use geppio_core::git::{GitChange, GitError, GitFailure, GitSnapshot, GitStatus};
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::tests_explorer::{
    Memory, focus_tree, id_of, node, open_project, open_project_with, row_of,
};
use super::tests_rest::assert_at_rest;
use crate::explorer_tree::Work;
use crate::git_fs::{Reply, Request};
use crate::git_queue::DiskChange;
use crate::workbench::Workbench;
use geppui::list::OVERSCAN;

/// Git's scripted replies, in order, and the requests the window asked of them. The window's
/// time for Git passes only as the script says ([`Self::pass`]).
#[derive(Clone, Default)]
pub(super) struct Script(Arc<Mutex<Scripted>>);

#[derive(Default)]
struct Scripted {
    replies: VecDeque<Result<Reply, GitFailure>>,
    /// The snapshot of the last scripted status.
    last: Option<Arc<GitSnapshot>>,
    asked: Vec<Request>,
    /// The time since the script was installed, and what each status of the whole project adds.
    passed: Duration,
    whole: Duration,
    /// A stopped operation takes its reply too: Git had ended when it was stopped.
    late: bool,
}

impl Script {
    /// The script as `app`'s Git: every operation takes its next reply (none left is a
    /// failure), but for one that was stopped, which ends as Git's does.
    pub(super) fn install(app: &mut ViewTest<Workbench>) -> Self {
        let script = Self::default();
        let (held, clock, start) = (script.clone(), script.clone(), Instant::now());
        app.update(|wb, _, _| {
            wb.git.runner = Arc::new(move |_, request, _, stop| held.reply(request, stop));
            wb.git.clock = Arc::new(move || start + clock.0.lock().expect("the script").passed);
        });
        script
    }

    /// Time passes.
    pub(super) fn pass(&self, time: Duration) {
        self.0.lock().expect("the script").passed += time;
    }

    /// Each status of the whole project takes `time` from now on, also a stopped one.
    pub(super) fn whole_takes(&self, time: Duration) {
        self.0.lock().expect("the script").whole = time;
    }

    fn reply(&self, request: Request, stop: &AtomicBool) -> Result<Reply, GitFailure> {
        let mut script = self.0.lock().expect("the script");
        if request == Request::Status {
            let whole = script.whole;
            script.passed += whole;
        }
        script.asked.push(request);
        if stop.load(Ordering::SeqCst) && !script.late {
            return Err(GitFailure::stale());
        }
        script
            .replies
            .pop_front()
            .unwrap_or(Err(GitFailure::new(GitError::Unavailable)))
    }

    /// From now on Git ends just before it is stopped.
    pub(super) fn ends_first(&self) {
        self.0.lock().expect("the script").late = true;
    }

    /// The next reply.
    pub(super) fn then(&self, reply: Result<Reply, GitFailure>) {
        self.0.lock().expect("the script").replies.push_back(reply);
    }

    /// The next status: `changes` as (id, name, index column, working column).
    pub(super) fn status(&self, changes: &[(u64, &str, char, char)]) {
        self.says(snapshot(changes));
    }

    /// The next status, in a snapshot of its own.
    pub(super) fn says(&self, status: GitStatus) {
        let shared = Arc::new(GitSnapshot::new(status));
        self.0.lock().expect("the script").last = Some(shared.clone());
        self.then(Ok(Reply::Status(shared)));
    }

    /// The next status is the snapshot of the last one: Git said the same.
    pub(super) fn says_the_same(&self) {
        let last = self.0.lock().expect("the script").last.clone();
        self.then(Ok(Reply::Status(last.expect("a status before"))));
    }

    /// What the window asked so far.
    pub(super) fn asked(&self) -> Vec<Request> {
        self.0.lock().expect("the script").asked.clone()
    }
}

/// A snapshot of the project on `main` with `changes`, each stageable or unstageable as its
/// columns say.
pub(super) fn snapshot(changes: &[(u64, &str, char, char)]) -> GitStatus {
    GitStatus {
        name: "project".into(),
        branch: "main".into(),
        detached: false,
        more: false,
        changes: changes
            .iter()
            .map(|&(id, name, index, working)| GitChange {
                id,
                name: name.into(),
                previous: None,
                index,
                working,
                conflict: false,
                untracked: index == '?',
                stage: working != ' ',
                unstage: !matches!(index, ' ' | '?'),
                action_reason: None,
            })
            .collect(),
    }
}

/// The file `name` of the project was saved.
pub(super) fn saved(name: &str) -> Option<DiskChange> {
    Some(DiskChange::Paths {
        names: vec![name.into()],
        written: false,
    })
}

/// The question about the files `names` alone.
pub(super) fn alone(names: &[&str]) -> Request {
    Request::Paths(names.iter().map(|name| (*name).to_owned()).collect())
}

/// "Atualizar Git": the next scripted status runs and the window shows it.
pub(super) fn refresh(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, cx| wb.git_refresh(cx));
    app.settle();
}

/// The floating Git window, beside the Explorer: its lines are `git-window-file-…`.
pub(super) fn open_git_window(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, cx| wb.floating_open(crate::floating::Kind::Git, None, cx));
    app.settle();
}

pub(super) fn badge(app: &ViewTest<Workbench>, name: &str) -> String {
    format!("explorer-badge-{}", id_of(app, name).0)
}

pub(super) fn work(app: &ViewTest<Workbench>) -> Work {
    app.read(|wb, _| wb.explorer.tree.take_work())
}

/// The Git lines the floating window shows, by id.
pub(super) fn lines(app: &mut ViewTest<Workbench>) -> Vec<&'static str> {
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
pub(super) fn with_one_change(app: &mut ViewTest<Workbench>) -> Script {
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
/// a failure's code and what was asked about): the results the window took and the last one.
pub(super) fn git_run(app: &ViewTest<Workbench>) -> (u64, serde_json::Value) {
    let state = app.read(|wb, _| wb.trace_git_runs());
    let last = state["last"].clone();
    for (key, value) in last.as_object().into_iter().flatten() {
        match key.as_str() {
            "error" => assert!(value.is_null() || value.is_string(), "{last}"),
            "scope" => assert!(value == "paths" || value == "full", "{last}"),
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
    assert_eq!(
        (work.renders, work.bare, work.decorated),
        (6, 0, 1),
        "{work:?}"
    );
    let (drawn, with_lines) = waiting_panels(app);
    assert!(drawn > 0, "no panel drawn while the status waited or ran");
    assert_eq!(with_lines, drawn, "a panel drawn without its lines");
    let (now, last) = git_run(app);
    assert_eq!(
        (now, &last["changes"]),
        (applied + 1, &serde_json::json!(2))
    );
    assert_eq!(script.asked(), [Request::Status, alone(&["notes.txt"])]);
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
        wb.git_sync(saved("notes.txt"), cx);
    });
    app.settle();
    assert!(!app.read(|wb, _| wb.git.owed.is_nothing()));
    assert!(app.exists(&badge(app, "notes.txt")), "the badge stays");
    assert_eq!(lines(app), ["git-window-file-working-1"], "the line stays");
    // Neither its action nor its comparison starts from the snapshot about to be replaced.
    app.click("git-window-action-working-1");
    app.click("git-window-file-working-1");
    assert_eq!(script.asked(), [Request::Status]);
    // The save ends; its status replaces the snapshot, whose action then runs.
    script.status(&[(2, "notes.txt", ' ', 'M')]);
    app.update(|wb, _, cx| {
        wb.document_end(cx);
        assert!(wb.git.running, "at the save's end, not at the next frame");
    });
    app.settle();
    assert!(app.read(|wb, _| wb.git.owed.is_nothing()));
    assert_eq!(lines(app), ["git-window-file-working-2"]);
    script.then(Ok(Reply::Mutated));
    script.status(&[(3, "notes.txt", 'M', ' ')]);
    app.click("git-window-action-working-2");
    assert_eq!(
        script.asked(),
        [
            Request::Status,
            alone(&["notes.txt"]),
            Request::Stage(2),
            Request::Status
        ]
    );
    assert_eq!(lines(app), ["git-window-file-index-3"]);
}

/// Another project opens, with a `notes.txt` of its own: its first status is the next reply.
pub(super) fn another_project(app: &mut ViewTest<Workbench>) {
    let root = node(999, "other".into(), NodeKind::Directory);
    let notes = node(1000, "notes.txt".into(), NodeKind::File);
    let mut memory = Memory {
        root,
        listings: [(NodeId(999), vec![notes])].into_iter().collect(),
    };
    let mut session = ExplorerSession::new();
    session.select(&mut memory);
    app.update(|wb, _, cx| {
        wb.explorer.update(None, |s| s.replace_with(session));
        wb.git_sync(None, cx);
    });
    app.settle();
}

#[gpui::test]
fn a_root_change_still_clears_the_badges(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    // Another project, with a `notes.txt` of its own, whose status fails: the previous
    // project's snapshot never shows for it.
    script.then(Err(GitFailure::new(GitError::NotRepository)));
    work(app);
    another_project(app);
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
    app.update(|wb, _, cx| wb.git_sync(Some(DiskChange::Everything), cx));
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
    // The same when Git fails about one file; the next save then asks about everything.
    script.status(&[(2, "notes.txt", ' ', 'M')]);
    refresh(app);
    for change in [(3, "notes.txt", ' ', 'M'), (4, "notes.txt", ' ', 'M')] {
        script.then(Err(failure));
        script.status(&[change]);
        app.update(|wb, _, cx| wb.git_sync(saved("notes.txt"), cx));
        app.settle();
        assert!(!app.exists(&badge(app, "notes.txt")));
        assert_eq!(app.read(|wb, _| wb.git.code), Some(GitError::Timeout));
        app.update(|wb, _, cx| wb.git_sync(saved("notes.txt"), cx));
        app.settle();
        assert!(app.exists(&badge(app, "notes.txt")));
    }
    let last = [alone(&["notes.txt"]), Request::Status];
    assert_eq!(script.asked()[3..], [&last[..], &last].concat());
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
    // Two frames: the query running, under the same Git line, and its snapshot. Each builds
    // the rows it lays out and reads their names and descriptions, with the old badge
    // (`notes.txt`) then the new ones (`notes.txt`, `f00.txt`). The badges are made once, from
    // the new snapshot; the hierarchy is not asked about and the tree is not synced.
    let built = 2 * laid;
    assert_eq!(
        work,
        Work {
            asked: 0,
            renders: 2,
            built,
            names: built,
            described: built,
            syncs: 0,
            decorated: 1,
            badged: 1 + 2,
            bare: 0,
            folded: 0,
            recomputed: 0,
            relisted: 0,
            aside: 0,
        }
    );
    assert!(app.exists(&badge(app, "f00.txt")));
    // Nothing is left running: once the opening's clicks lapse (a tooltip's delay that
    // nothing waits for), only the project memory's tick stays armed.
    app.fire_timers();
    assert_at_rest(app, &[]);
}

#[gpui::test]
fn a_save_runs_one_scoped_status(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let script = Script::install(app);
    script.status(&[]);
    refresh(app);
    let (applied, last) = git_run(app);
    assert_eq!(last["scope"], "full");
    app.click(&row_of(app, "src"));
    app.click(&row_of(app, "lib.rs"));
    app.click("editor-left-1");
    app.type_text("x");
    script.status(&[(1, "src/lib.rs", ' ', 'M')]);
    app.press("ctrl-s");
    let text = std::fs::read_to_string(project.join("src/lib.rs")).expect("the saved file");
    assert!(text.contains('x'), "the save reached the disk: {text:?}");
    let (now, last) = git_run(app);
    assert_eq!((now, &last["scope"]), (applied + 1, &"paths".into()));
    assert!(app.exists(&badge(app, "lib.rs")));
    // "Atualizar" asks about everything, in the Explorer too.
    script.status(&[]);
    app.click("explorer-refresh");
    assert_eq!(git_run(app).1["scope"], "full");
    let expected = [Request::Status, alone(&["src/lib.rs"]), Request::Status];
    assert_eq!(script.asked(), expected);
}

#[gpui::test]
fn a_save_outside_the_project_runs_no_status(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = Script::install(app);
    script.status(&[]);
    refresh(app);
    let folder = app
        .read(|wb, _| wb.explorer.root_folder())
        .expect("a project");
    let changed =
        |app: &ViewTest<Workbench>, path: String| app.read(|wb, _| wb.git_changed_file(&path));
    for outside in [format!("{folder}-2\\notes.txt"), "C:\\notes.txt".to_owned()] {
        let change = changed(app, outside);
        assert_eq!(change, None);
        app.update(|wb, _, cx| wb.git_sync(change, cx));
        app.settle();
    }
    assert_eq!(script.asked(), [Request::Status]);
    let inside = format!("{folder}\\src\\lib.rs");
    assert_eq!(changed(app, inside.clone()), saved("src/lib.rs"));
    // The same while an operation holds the project's folder.
    script.status(&[]);
    let change = app.update(|wb, _, cx| {
        wb.explorer_refresh(cx);
        assert!(
            wb.explorer.root_descriptor().is_none(),
            "the folder is held"
        );
        wb.git_changed_file(&inside)
    });
    assert_eq!(change, saved("src/lib.rs"));
}

/// The history shown, which a write of the Explorer renews.
fn with_history(app: &mut ViewTest<Workbench>) {
    let page = Page {
        snapshot: 1,
        commits: Vec::new(),
        cursor: None,
        detached: false,
        unborn: false,
        limited: false,
    };
    app.update(|wb, _, _| wb.git.history = Some(page));
}

/// Names a new item in the project's folder `docs`, from the control `id`.
fn create(app: &mut ViewTest<Workbench>, id: &str, name: &str) {
    app.click(id);
    app.type_text(name);
    app.click("explorer-name-submit");
}

#[gpui::test]
fn a_refused_explorer_write_runs_no_status(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    std::fs::write(project.join("docs/novo.txt"), "").expect("a file of the test project");
    let script = Script::install(app);
    script.status(&[]);
    refresh(app);
    with_history(app);
    app.click(&row_of(app, "docs"));
    create(app, "explorer-new-file", "novo.txt");
    let notice = app.read(|wb, _| wb.explorer.session().mutation_notice().cloned());
    assert!(notice.is_some(), "the refusal is shown");
    assert_eq!(script.asked(), [Request::Status]);
    assert!(
        app.read(|wb, _| wb.git.history.is_some()),
        "the history stays"
    );
}

#[gpui::test]
fn a_created_folder_runs_no_status(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let script = Script::install(app);
    script.status(&[]);
    refresh(app);
    with_history(app);
    app.click(&row_of(app, "docs"));
    create(app, "explorer-new-folder", "pasta");
    assert!(project.join("docs/pasta").is_dir());
    assert_eq!(script.asked(), [Request::Status]);
    assert!(
        app.read(|wb, _| wb.git.history.is_some()),
        "the history stays"
    );
}

#[gpui::test]
fn an_explorer_write_asks_about_the_files_it_changed(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let script = Script::install(app);
    script.status(&[]);
    refresh(app);
    with_history(app);
    app.click(&row_of(app, "docs"));
    script.status(&[(1, "docs/novo.txt", '?', '?')]);
    create(app, "explorer-new-file", "novo.txt");
    assert!(app.exists(&badge(app, "novo.txt")));
    assert!(
        app.read(|wb, _| wb.git.history.is_none()),
        "the history goes"
    );
    // Renamed: both names.
    script.status(&[(2, "docs/outro.txt", '?', '?')]);
    focus_tree(app);
    app.press("f2");
    app.update(|wb, _, cx| {
        let field = wb.explorer.form_field.clone();
        field.update(cx, |field, cx| field.set_text("outro.txt", cx));
    });
    app.click("explorer-name-submit");
    assert!(project.join("docs/outro.txt").is_file());
    assert!(app.exists(&badge(app, "outro.txt")));
    let expected = [
        Request::Status,
        alone(&["docs/novo.txt"]),
        alone(&["docs/novo.txt", "docs/outro.txt"]),
    ];
    assert_eq!(script.asked(), expected);
}

#[gpui::test]
fn a_save_during_a_status_is_answered_first(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    // A status of everything starts, and a save comes before it ends: the status is stopped,
    // the saved file's answer shows, and the status runs again.
    script.status(&[(2, "notes.txt", ' ', 'M')]);
    script.status(&[(4, "notes.txt", ' ', 'M'), (5, "README.md", ' ', 'M')]);
    let (applied, _) = git_run(app);
    work(app);
    app.update(|wb, _, cx| {
        wb.git_refresh(cx);
        wb.git_sync(saved("notes.txt"), cx);
    });
    app.settle();
    let expected = [
        Request::Status,
        Request::Status,
        alone(&["notes.txt"]),
        Request::Status,
    ];
    assert_eq!(script.asked(), expected);
    // Each of the two snapshots replaced the one before in one step, and the stopped status
    // showed nothing, not even that it ended.
    let work = work(app);
    assert_eq!((work.bare, work.decorated), (0, 2), "{work:?}");
    assert_eq!(
        lines(app),
        ["git-window-file-working-4", "git-window-file-working-5"]
    );
    assert_eq!(git_run(app).0, applied + 2);
    assert!(app.read(|wb, _| wb.git.error.is_none()));
}

#[gpui::test]
fn a_save_during_an_index_action_stops_nothing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    script.then(Ok(Reply::Mutated));
    script.status(&[(3, "notes.txt", 'M', 'M')]);
    let stop = app.update(|wb, _, cx| {
        wb.git_query(Request::Stage(1), cx);
        let stop = wb.git.stop_flag();
        wb.git_sync(saved("notes.txt"), cx);
        stop
    });
    app.settle();
    // The action ran to its end, and the status that it owes has the saved file too.
    assert!(!stop.load(Ordering::SeqCst));
    let expected = [Request::Status, Request::Stage(1), Request::Status];
    assert_eq!(script.asked(), expected);
    assert_eq!(
        lines(app),
        ["git-window-file-index-3", "git-window-file-working-3"]
    );
}

#[gpui::test]
fn three_saves_during_a_run_ask_once_more(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    script.status(&[(2, "notes.txt", ' ', 'M')]);
    script.status(&[(3, "notes.txt", ' ', 'M'), (4, "README.md", ' ', 'M')]);
    let (applied, _) = git_run(app);
    app.update(|wb, _, cx| {
        for name in ["notes.txt", "notes.txt", "README.md", "notes.txt"] {
            wb.git_sync(saved(name), cx);
        }
    });
    app.settle();
    let expected = [
        Request::Status,
        alone(&["notes.txt"]),
        alone(&["README.md", "notes.txt"]),
    ];
    assert_eq!(script.asked(), expected);
    assert_eq!(git_run(app).0, applied + 2, "both answers were taken");
    assert_eq!(
        lines(app),
        ["git-window-file-working-3", "git-window-file-working-4"]
    );
}

#[gpui::test]
fn one_path_that_is_not_enough_runs_the_full_status(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    script.then(Ok(Reply::Everything));
    script.status(&[(2, "notes.txt", ' ', 'M'), (3, "README.md", ' ', 'M')]);
    let (applied, _) = git_run(app);
    work(app);
    app.update(|wb, _, cx| wb.git_sync(saved("notes.txt"), cx));
    app.settle();
    let expected = [Request::Status, alone(&["notes.txt"]), Request::Status];
    assert_eq!(script.asked(), expected);
    // The last snapshot stayed until the whole status replaced it, the one result taken.
    let work = work(app);
    assert_eq!((work.bare, work.decorated), (0, 1), "{work:?}");
    let (now, last) = git_run(app);
    assert_eq!((now, &last["scope"]), (applied + 1, &"full".into()));
    assert_eq!(
        lines(app),
        ["git-window-file-working-2", "git-window-file-working-3"]
    );
}
