//! A project that does not fit in the time of a Git operation or in a limit, in the window: its
//! message stays, and Git is not asked about it again until something can change that. The
//! project is real; Git's replies are scripted ([`Script`]).
use geppio_core::apps::code::GitMode;
use geppio_core::git::{GitError, GitFailure};
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::tests_explorer::open_project;
use super::tests_git::{
    Script, another_project, badge, git_run, lines, refresh, saved, with_one_change,
};
use super::tests_git_running::save;
use super::tests_rest::assert_at_rest;
use crate::git_fs::Request;
use crate::git_queue::DiskChange;
use crate::i18n::{Text, text};
use crate::workbench::Workbench;

const UNFIT: [GitError; 2] = [GitError::Timeout, GitError::Limit];

/// The project's next status fails with `kind`, and "Atualizar Git" asks for it.
fn refused(app: &mut ViewTest<Workbench>, script: &Script, kind: GitError) {
    script.then(Err(GitFailure::new(kind)));
    refresh(app);
    assert!(says(app, kind));
}

/// The panel says that Git failed with `kind`, and shows no row.
fn says(app: &mut ViewTest<Workbench>, kind: GitError) -> bool {
    let (code, error) = app.read(|wb, _| (wb.git.code, wb.git.error.as_ref().map(text)));
    lines(app).is_empty()
        && !app.exists(&badge(app, "notes.txt"))
        && code == Some(kind)
        && error == Some(text(&Text::from(kind.message())))
}

fn changed(app: &mut ViewTest<Workbench>, change: Option<DiskChange>) {
    app.update(|wb, _, cx| wb.git_sync(change, cx));
    app.settle();
}

/// What the Explorer reports of a write of the files `names`.
fn written(names: &[&str]) -> Option<DiskChange> {
    let names = names.iter().map(|name| (*name).to_owned()).collect();
    DiskChange::by_explorer(Some(names), false)
}

#[gpui::test]
fn a_project_that_does_not_fit_is_not_asked_about_again(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    for kind in UNFIT {
        refused(app, &script, kind);
        let (applied, _) = git_run(app);
        let asked = script.asked().len();
        // Saves, and files that the Explorer writes: nothing starts, then or at the next
        // frames, and the message stays.
        save(app);
        save(app);
        for change in [
            saved(".gitattributes"),
            saved("a.gitignore"),
            saved(".gitignore/notes.txt"),
            written(&["docs/novo.txt"]),
            written(&["docs/outro.txt", "docs/novo.txt"]),
            written(&[]),
        ] {
            changed(app, change);
        }
        assert_eq!(script.asked().len(), asked);
        assert_eq!(git_run(app).0, applied);
        assert!(says(app, kind));
        let waits = app.read(|wb, cx| {
            let now = crate::disk_follow::disk_now(cx);
            (wb.git_wants_drain(now), wb.git.owed.is_nothing())
        });
        assert_eq!(waits, (false, true), "nothing is owed");
    }
    app.fire_timers();
    assert_at_rest(app, &[]);
}

/// Any other failure of a whole status shows too, and the next save asks about the project.
#[gpui::test]
fn a_status_that_failed_otherwise_starts_at_the_next_save(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    for kind in [
        GitError::Stale,
        GitError::Unavailable,
        GitError::Unsupported,
    ] {
        refused(app, &script, kind);
        let asked = script.asked().len();
        script.status(&[(1, "notes.txt", ' ', 'M')]);
        save(app);
        assert_eq!(script.asked()[asked..], [Request::Status], "{kind:?}");
        assert_eq!(lines(app), ["git-window-file-working-1"]);
    }
}

#[gpui::test]
fn what_can_make_a_project_fit_asks_once(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    let changes = [
        // The Explorer's "Atualizar".
        Some(DiskChange::Everything),
        // The rules of what Git leaves out, saved, created and renamed.
        saved(".gitignore"),
        saved("docs/.GitIgnore"),
        written(&["docs/.gitignore"]),
        written(&["docs/novo.txt", "docs/.gitignore"]),
        written(&["docs/.gitignore", "docs/novo.txt"]),
    ];
    for change in changes {
        for kind in UNFIT {
            refused(app, &script, kind);
            // It does not fit again: the refusal stays again.
            let asked = script.asked().len();
            script.then(Err(GitFailure::new(kind)));
            changed(app, change.clone());
            save(app);
            assert_eq!(script.asked()[asked..], [Request::Status], "{change:?}");
            assert!(says(app, kind));
            // It fits: the message goes, and a save is asked about alone.
            script.status(&[(1, "notes.txt", ' ', 'M')]);
            changed(app, change.clone());
            assert_eq!(lines(app), ["git-window-file-working-1"]);
            assert!(app.read(|wb, _| wb.git.error.is_none() && !wb.git.hold.holds()));
        }
    }
}

#[gpui::test]
fn a_refusal_of_one_project_is_not_the_next_one_s(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    refused(app, &script, GitError::Limit);
    // Another project opens: its status runs.
    let asked = script.asked().len();
    script.status(&[]);
    another_project(app);
    assert_eq!(script.asked()[asked..], [Request::Status]);
    assert_eq!(
        app.read(|wb, _| (wb.git.hold.holds(), wb.git.code)),
        (false, None)
    );
}

#[gpui::test]
fn the_history_of_a_project_that_does_not_fit_opens(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = with_one_change(app);
    refused(app, &script, GitError::Timeout);
    assert!(app.exists("git-window-error"));
    app.click("git-window-history");
    // The history was read, with an answer of its own: the test's project has no repository.
    let read = app.read(|wb, _| {
        let git = &wb.git;
        assert_eq!(git.mode, GitMode::History);
        !git.pending_history && (git.history.is_some() || git.history_error.is_some())
    });
    assert!(read);
    // The message is about the changes: back there it is shown again, and nothing was asked.
    assert!(!app.exists("git-window-error"));
    let asked = script.asked().len();
    app.click("git-window-changes");
    assert!(app.exists("git-window-error"));
    assert!(says(app, GitError::Timeout));
    assert_eq!(script.asked().len(), asked);
}
