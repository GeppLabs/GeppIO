//! The Explorer's tree follows the disk: what it shows when another program makes, renames,
//! replaces or deletes entries of its unfolded folders, and what stays where the person left it:
//! the selection, the scroll, the name form, the open file's mark and the focus. No watch runs
//! here ([`super::tests_document_follow`] says why), so a test says itself what the watch
//! reports. When a folder is looked at, and what the person does meanwhile, is in
//! `tests_explorer_follow_orders`.
use std::path::Path;
use std::time::Duration;

use geppio_core::explorer::follow::{APART, GATHER, Millis, PROVE};
use geppio_core::explorer::write::{self, Mutation};
use geppio_core::explorer::{ExplorerError, NodeId};
use geppio_platform::watch::What;
use geppui::testing::ViewTest;
use gpui::{Pixels, SharedString, TestAppContext};

use super::Denied;
use super::tests_document_follow::{clean, reports, tab, watched};
use super::tests_explorer::{
    TR, agree, cursor, element, focus_tree, id_of, open_project, open_project_with, row_of,
};
use super::tests_explorer_saved::replace_outside;
use super::tests_said::Voice;
use crate::disk_follow::disk_now;
use crate::explorer_tree::{ID, INLINE};
use crate::workbench::Workbench;

/// From the first notice of a folder to the look at it.
pub(super) const GATHERED: Duration = Duration::from_millis(GATHER);
/// Long enough after a change of the tree for the next one.
pub(super) const NEXT: Duration = Duration::from_millis(APART);
/// The shortest time that a test takes note of.
pub(super) const MOMENT: Duration = Duration::from_millis(1);

/// `time` goes by, and each timer of the follow that ends meanwhile hears the clock at its own
/// end, as it does in the application. [`ViewTest::advance`] sets GeppUI's clock to the end of the
/// whole time first.
pub(super) fn passes(app: &mut ViewTest<Workbench>, time: Duration) {
    let now = |app: &ViewTest<Workbench>| app.read(|_, cx| disk_now(cx));
    let end = now(app) + time.as_millis() as Millis;
    loop {
        let start = now(app);
        let timer = app.read(|wb, _| wb.disk.timer());
        let next = timer.filter(|at| (start + 1..end).contains(at));
        app.advance(Duration::from_millis(next.unwrap_or(end) - start));
        if next.is_none() {
            break;
        }
    }
}

/// What the tree shows below the project's own row: each entry by its path, and a folder's own
/// line as the folder's path with `!`.
pub(super) fn rows(app: &ViewTest<Workbench>) -> Vec<String> {
    agree(app);
    app.read(|wb, _| {
        let (state, session) = (wb.explorer.tree.state(), wb.explorer.session());
        // The disk is compared with what the grant holds, so that is what shows.
        if let Some(held) = wb.explorer.held()
            && let Some(root) = session.root()
        {
            for (folder, shown) in session.listings() {
                let held = held.store.listing(root.id, folder).expect("held");
                assert!(std::ptr::eq(shown, &**held), "one listing for the two");
            }
        }
        let row = |at| {
            let (key, _) = state.row(at)?;
            let path = session.path(NodeId(key & !INLINE))?;
            let line = if key & INLINE == 0 { "" } else { "!" };
            Some(format!("{path}{line}"))
        };
        (1..state.shown()).filter_map(row).collect()
    })
}

/// The entry that is selected, by its path.
fn selected(app: &ViewTest<Workbench>) -> String {
    let id = cursor(app).expect("the tree has a cursor");
    let path = app.read(|wb, _| wb.explorer.session().path(id));
    path.expect("the cursor is on an entry")
}

/// Selects the entry named `name` as a press on it does, and opens nothing.
fn select(app: &mut ViewTest<Workbench>, name: &str) {
    let id = id_of(app, name);
    app.update(|wb, _, cx| {
        wb.explorer.tree.select(id);
        cx.notify();
    });
}

/// How many folders were looked at, and how often the tree changed for it.
pub(super) fn work(app: &ViewTest<Workbench>) -> (usize, usize) {
    app.read(|wb, _| {
        let tests = &wb.disk.tree.tests;
        (tests.looks, tests.changes)
    })
}

/// Another program makes the project's file `path`, and the watch reports it.
pub(super) fn makes(app: &mut ViewTest<Workbench>, project: &Path, path: &str) {
    std::fs::write(project.join(path), "made\n").expect("another program's file");
    reports(app, &[(What::Added, path)]);
}

/// Another program deletes the project's entry `path`, with what it holds.
pub(super) fn removes(app: &mut ViewTest<Workbench>, project: &Path, path: &str) {
    let entry = project.join(path);
    let gone = if entry.is_dir() {
        std::fs::remove_dir_all(entry)
    } else {
        std::fs::remove_file(entry)
    };
    gone.expect("another program's deletion");
    reports(app, &[(What::Removed, path)]);
}

/// Another program renames the project's entry `from` to `to`, in one folder.
fn renames(app: &mut ViewTest<Workbench>, project: &Path, from: &str, to: &str) {
    std::fs::rename(project.join(from), project.join(to)).expect("another program's rename");
    reports(app, &[(What::RenamedFrom, from), (What::RenamedTo, to)]);
}

/// Another program puts another file in the place of the project's file `path`.
fn replaces(app: &mut ViewTest<Workbench>, project: &Path, path: &str) {
    replace_outside(&project.join(path), "of another program\n");
    reports(app, &[(What::Removed, path), (What::RenamedTo, path)]);
}

/// Another program puts another folder, empty, in the place of the project's folder `path`.
fn replaces_folder(app: &mut ViewTest<Workbench>, project: &Path, path: &str) {
    let (folder, away) = (project.join(path), project.join("away"));
    std::fs::rename(&folder, &away).expect("the folder goes");
    std::fs::create_dir(&folder).expect("another one comes");
    std::fs::remove_dir_all(&away).expect("and the first is deleted");
    reports(app, &[(What::RenamedFrom, path), (What::Added, path)]);
}

/// What another program does to the project's folder.
type Change = fn(&mut ViewTest<Workbench>, &Path);

/// Each change shows once its notices were gathered, and not before: every row at its place, by
/// the order of the tree, and a renamed or replaced folder folded. Nobody asked for any of it, so
/// nothing is said.
#[gpui::test]
fn what_another_program_does_shows_by_itself(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "src"));
    watched(app);
    let mut shown = vec![
        "docs",
        "src",
        "src/lib.rs",
        "src/main.rs",
        "notes.txt",
        "README.md",
    ];
    let steps: [(Change, &[&str]); 7] = [
        (
            |app, project| makes(app, project, r"src\between.rs"),
            &[
                "docs",
                "src",
                "src/between.rs",
                "src/lib.rs",
                "src/main.rs",
                "notes.txt",
                "README.md",
            ],
        ),
        (
            |app, project| renames(app, project, r"src\between.rs", r"src\Late.rs"),
            &[
                "docs",
                "src",
                "src/Late.rs",
                "src/lib.rs",
                "src/main.rs",
                "notes.txt",
                "README.md",
            ],
        ),
        (
            |app, project| removes(app, project, r"src\Late.rs"),
            &[
                "docs",
                "src",
                "src/lib.rs",
                "src/main.rs",
                "notes.txt",
                "README.md",
            ],
        ),
        (
            |app, project| replaces(app, project, "notes.txt"),
            &[
                "docs",
                "src",
                "src/lib.rs",
                "src/main.rs",
                "notes.txt",
                "README.md",
            ],
        ),
        (
            |app, project| {
                std::fs::create_dir(project.join("apps")).expect("another program's folder");
                reports(app, &[(What::Added, "apps")]);
            },
            &[
                "apps",
                "docs",
                "src",
                "src/lib.rs",
                "src/main.rs",
                "notes.txt",
                "README.md",
            ],
        ),
        (
            |app, project| renames(app, project, "src", "code"),
            &["apps", "code", "docs", "notes.txt", "README.md"],
        ),
        (
            |app, project| {
                removes(app, project, "docs");
                removes(app, project, "notes.txt");
            },
            &["apps", "code", "README.md"],
        ),
    ];
    let mut voice = Voice::of(app);
    for (at, (change, expected)) in steps.into_iter().enumerate() {
        let (_, changes) = work(app);
        change(app, &project);
        passes(app, GATHERED - MOMENT);
        assert_eq!(rows(app), shown, "step {at} is gathered");
        passes(app, MOMENT);
        assert_eq!(rows(app), expected, "step {at}");
        assert_eq!(work(app).1, changes + 1, "step {at} is one change");
        assert_eq!(voice.said(app), [], "step {at}");
        shown = expected.to_vec();
        passes(app, NEXT);
    }
}

/// What was found shows by itself, without anything else that draws the window.
#[gpui::test]
fn what_a_look_finds_asks_for_a_frame(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    watched(app);
    // The project's memory has written what is open.
    app.fire_timers();
    let frames = app.frames_requested();
    app.elapse(NEXT);
    assert_eq!(app.frames_requested(), frames, "the control");
    makes(app, &project, "made.txt");
    app.elapse(GATHERED);
    assert!(app.frames_requested() > frames);
    let row = row_of(app, "made.txt");
    assert!(app.exists(&row));
}

/// The row of a file that another program replaced opens the file that is there, at once: the
/// grant knows it, with no refresh.
#[gpui::test]
fn a_file_that_was_replaced_opens_at_once(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    watched(app);
    replaces(app, &project, "notes.txt");
    app.advance(GATHERED);
    app.click(&row_of(app, "notes.txt"));
    assert_eq!(tab(app, "notes.txt"), clean("of another program\n"));
}

/// The selection goes on with the entry that stands for the one it was on: the one with its
/// name, else the same one under another name. When there is none it is on the row that comes to
/// its place. The keyboard goes on from there, and nothing opens.
#[gpui::test]
fn the_selection_goes_on_or_takes_the_next_row(cx: &mut TestAppContext) {
    let cases: [(&str, &str, Change, &str); 11] = [
        (
            "replaced",
            "notes.txt",
            |app, p| replaces(app, p, "notes.txt"),
            "notes.txt",
        ),
        (
            "renamed",
            "notes.txt",
            |app, p| renames(app, p, "notes.txt", "zebra.txt"),
            "zebra.txt",
        ),
        (
            "a folder took its name",
            "notes.txt",
            |app, p| {
                std::fs::remove_file(p.join("notes.txt")).expect("the file goes");
                std::fs::create_dir(p.join("notes.txt")).expect("a folder comes");
                reports(
                    app,
                    &[(What::Removed, "notes.txt"), (What::Added, "notes.txt")],
                );
            },
            "notes.txt",
        ),
        (
            "deleted",
            "notes.txt",
            |app, p| removes(app, p, "notes.txt"),
            "README.md",
        ),
        (
            "deleted with the next one",
            "lib.rs",
            |app, p| {
                removes(app, p, r"src\lib.rs");
                removes(app, p, r"src\main.rs");
            },
            "notes.txt",
        ),
        (
            "the last one deleted",
            "README.md",
            |app, p| removes(app, p, "README.md"),
            "notes.txt",
        ),
        (
            "its folder deleted",
            "main.rs",
            |app, p| removes(app, p, "src"),
            "notes.txt",
        ),
        (
            "its folder deleted with all that follows",
            "main.rs",
            |app, p| {
                for path in ["src", "notes.txt", "README.md"] {
                    removes(app, p, path);
                }
            },
            "docs",
        ),
        (
            "its folder renamed",
            "main.rs",
            |app, p| renames(app, p, "src", "code"),
            "code",
        ),
        (
            "its folder replaced",
            "main.rs",
            |app, p| replaces_folder(app, p, "src"),
            "src",
        ),
        (
            "another one deleted",
            "main.rs",
            |app, p| removes(app, p, r"src\lib.rs"),
            "src/main.rs",
        ),
    ];
    for (why, name, change, expected) in cases {
        let mut opened = open_project(cx);
        let (app, project) = opened.parts();
        app.click(&row_of(app, "src"));
        select(app, name);
        focus_tree(app);
        watched(app);
        change(app, &project);
        app.advance(GATHERED);
        assert_eq!(selected(app), expected, "{why}");
        assert_eq!(
            app.read(|wb, _| wb.documents.registry.documents().len()),
            0,
            "{why}"
        );
        // The tree still has the keyboard: Up and Down come back to the same row.
        app.press("up");
        assert_ne!(selected(app), expected, "{why}");
        app.press("down");
        assert_eq!(selected(app), expected, "{why}");
    }
}

/// A folder goes with everything in it, the selected file too: the row that takes the selection is
/// found without asking about any row that goes.
#[gpui::test]
fn the_rows_that_go_are_not_asked_about(cx: &mut TestAppContext) {
    for files in [3, 300] {
        let mut opened = open_project(cx);
        let (app, project) = opened.parts();
        let folder = project.join("many");
        std::fs::create_dir(&folder).expect("a folder of the project");
        for n in 0..files {
            std::fs::write(folder.join(format!("{n:03}.txt")), "").expect("a file in it");
        }
        app.click("explorer-refresh");
        app.click(&row_of(app, "many"));
        select(app, "001.txt");
        watched(app);
        let asked = |app: &ViewTest<Workbench>| {
            let work = app.read(|wb, _| wb.explorer.tree.take_work());
            work.aside
        };
        asked(app);
        removes(app, &project, "many");
        app.advance(GATHERED);
        assert_eq!(selected(app), "src");
        assert_eq!(asked(app), 1, "{files} files");
    }
}

/// An entry that moves to another folder goes from the one and comes in the other, which shows its
/// entries: one change of the tree. The selection takes the next row, as after a deletion.
#[gpui::test]
fn an_entry_that_moved_shows_in_its_new_folder(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "src"));
    select(app, "notes.txt");
    watched(app);
    let (from, to) = ("notes.txt", r"src\notes.txt");
    std::fs::rename(project.join(from), project.join(to)).expect("another program moves it");
    reports(app, &[(What::Removed, from), (What::Added, to)]);
    app.advance(GATHERED);
    let shown = [
        "docs",
        "src",
        "src/lib.rs",
        "src/main.rs",
        "src/notes.txt",
        "README.md",
    ];
    assert_eq!(rows(app), shown);
    assert_eq!((selected(app).as_str(), work(app).1), ("README.md", 1));
}

/// The selection is two folders below the one that another program renames: it goes to that one,
/// under its new name.
#[gpui::test]
fn the_selection_goes_up_to_the_folder_that_was_renamed(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let ui = project.join("src").join("ui");
    std::fs::create_dir(&ui).expect("a folder of the project");
    std::fs::write(ui.join("deep.rs"), "").expect("a file in it");
    app.click(&row_of(app, "src"));
    app.click(&row_of(app, "ui"));
    select(app, "deep.rs");
    watched(app);
    renames(app, &project, "src", "code");
    app.advance(GATHERED);
    assert_eq!(selected(app), "code");
}

/// Where the row of `name` is on screen.
fn place(app: &mut ViewTest<Workbench>, name: &str) -> Pixels {
    let row = row_of(app, name);
    app.bounds(&row).top()
}

/// Scrolls the tree until the row of `name` is the first in view.
fn scroll_to(app: &mut ViewTest<Workbench>, name: &str) {
    let top = id_of(app, name);
    app.update(|wb, _, cx| {
        let state = wb.explorer.tree.state();
        let at = state.index_of(top.0).expect("a row");
        state.list().scroll_to(at, geppui::ScrollTo::Top);
        cx.notify();
    });
    app.settle();
}

/// The rows on screen stay where they are, whatever comes or goes out of view or above them, and
/// whatever becomes of the selected one.
#[gpui::test]
fn the_view_stays_where_it_is(cx: &mut TestAppContext) {
    /// Each case: what is selected, what another program does, and a row on screen that stays.
    const CASES: [(&str, &str, Change, &str); 7] = [
        (
            "one more above",
            "f30.txt",
            |app, p| makes(app, p, "a.txt"),
            "f30.txt",
        ),
        (
            "one less above",
            "f30.txt",
            |app, p| removes(app, p, "f02.txt"),
            "f30.txt",
        ),
        (
            "one more below",
            "f30.txt",
            |app, p| makes(app, p, "zebra.txt"),
            "f30.txt",
        ),
        (
            "the selected one went",
            "f30.txt",
            |app, p| removes(app, p, "f30.txt"),
            "f29.txt",
        ),
        (
            "the selected one was renamed far away",
            "f30.txt",
            |app, p| renames(app, p, "f30.txt", "zebra.txt"),
            "f29.txt",
        ),
        (
            "one that is selected and out of view went",
            "f02.txt",
            |app, p| removes(app, p, "f02.txt"),
            "f30.txt",
        ),
        (
            "one that is selected and out of view was renamed",
            "f02.txt",
            |app, p| renames(app, p, "f02.txt", "zebra.txt"),
            "f30.txt",
        ),
    ];
    for (why, name, change, stays) in CASES {
        let mut opened = open_project_with(cx, true, 60);
        let (app, project) = opened.parts();
        select(app, name);
        scroll_to(app, "f20.txt");
        watched(app);
        let before = place(app, stays);
        change(app, &project);
        app.advance(GATHERED);
        assert_eq!(work(app).1, 1, "{why}");
        assert_eq!(place(app, stays), before, "{why}");
        // Another frame scrolls nothing either.
        app.advance(NEXT);
        assert_eq!(place(app, stays), before, "{why}");
    }
}

/// The first row in view goes: the next one that stays keeps its own place.
#[gpui::test]
fn the_next_row_holds_the_view_when_the_first_goes(cx: &mut TestAppContext) {
    let mut opened = open_project_with(cx, true, 60);
    let (app, project) = opened.parts();
    scroll_to(app, "f20.txt");
    watched(app);
    let before = place(app, "f22.txt");
    for gone in ["f10.txt", "f20.txt", "f21.txt"] {
        std::fs::remove_file(project.join(gone)).expect("another program's deletion");
        reports(app, &[(What::Removed, gone)]);
    }
    app.advance(GATHERED);
    assert_eq!(place(app, "f22.txt"), before);
}

/// Writes `name` in the open form.
fn names(app: &mut ViewTest<Workbench>, name: &str) {
    app.update(|wb, _, cx| {
        let field = &wb.explorer.form_field;
        field.update(cx, |field, cx| field.set_text(name, cx));
    });
}

/// An open rename form keeps its text and its focus. It goes on for the file that has the name it
/// was opened for; when that file is gone, was renamed or is a folder by now, it says what a
/// form says today, and nothing is written.
#[gpui::test]
fn an_open_form_goes_on_for_the_name_it_was_opened_for(cx: &mut TestAppContext) {
    let cases: [(&str, Change, Option<&str>); 4] = [
        (
            "replaced",
            |app, p| replaces(app, p, "notes.txt"),
            Some("of another program\n"),
        ),
        ("deleted", |app, p| removes(app, p, "notes.txt"), None),
        (
            "renamed",
            |app, p| renames(app, p, "notes.txt", "other.txt"),
            None,
        ),
        (
            "a folder took its name",
            |app, p| {
                std::fs::remove_file(p.join("notes.txt")).expect("the file goes");
                std::fs::create_dir(p.join("notes.txt")).expect("a folder comes");
                reports(
                    app,
                    &[(What::Removed, "notes.txt"), (What::Added, "notes.txt")],
                );
            },
            None,
        ),
    ];
    for (why, change, written) in cases {
        let mut opened = open_project(cx);
        let (app, project) = opened.parts();
        select(app, "notes.txt");
        focus_tree(app);
        watched(app);
        app.press("f2");
        names(app, "mine.txt");
        let focused = app.focused_control();
        change(app, &project);
        app.advance(GATHERED);
        assert_eq!(work(app).1, 1, "{why}");
        assert_eq!(app.focused_control(), focused, "{why}");
        let text = app.read(|wb, cx| wb.explorer.form_field.read(cx).text().to_owned());
        assert_eq!(text, "mine.txt", "{why}");
        let before = rows(app);
        app.click("explorer-name-submit");
        let mine = std::fs::read_to_string(project.join("mine.txt")).ok();
        assert_eq!(mine.as_deref(), written, "{why}");
        let notice = app.read(|wb, _| {
            let notice = wb.explorer.session().mutation_notice();
            notice.map(|text| text.msg())
        });
        match written {
            Some(_) => assert_eq!(selected(app), "mine.txt", "{why}"),
            None => {
                assert_eq!(notice, Some(write::CHECK_NAME), "{why}");
                assert_eq!(rows(app), before, "{why}");
            }
        }
    }
}

/// The folder of the form's file is another one by now, and it holds a file of the same name: the
/// form was not opened for that one. It says what a form says today, and nothing is written.
#[gpui::test]
fn a_form_does_not_outlive_the_folder_of_its_file(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "src"));
    select(app, "main.rs");
    focus_tree(app);
    watched(app);
    app.press("f2");
    names(app, "mine.rs");
    replaces_folder(app, &project, "src");
    let folder = project.join("src");
    std::fs::write(folder.join("main.rs"), "other\n").expect("another program's file");
    app.advance(GATHERED);
    app.click("explorer-name-submit");
    let notice = app.read(|wb, _| {
        let notice = wb.explorer.session().mutation_notice();
        notice.map(|text| text.msg())
    });
    assert_eq!(notice, Some(write::CHECK_NAME));
    assert!(folder.join("main.rs").exists() && !folder.join("mine.rs").exists());
}

/// The form that makes a file in a folder goes on for the folder that took that one's name.
#[gpui::test]
fn a_form_that_makes_a_file_goes_on_for_a_replaced_folder(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "src"));
    let folder = id_of(app, "src");
    watched(app);
    app.update(|wb, window, cx| {
        wb.explorer_prompt(Mutation::CreateFile, Some(folder), window, cx);
    });
    names(app, "new.rs");
    replaces_folder(app, &project, "src");
    app.advance(GATHERED);
    assert_ne!(id_of(app, "src"), folder, "it is another folder");
    app.click("explorer-name-submit");
    assert!(project.join(r"src\new.rs").exists());
    assert_eq!(selected(app), "src/new.rs");
}

/// The mark of the open file goes on with the file that took its name, and not with the file
/// under another name.
#[gpui::test]
fn the_open_files_mark_goes_on_with_its_name(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "notes.txt"));
    watched(app);
    let marked = |app: &ViewTest<Workbench>| {
        app.read(|wb, _| {
            let session = wb.explorer.session();
            session.active().and_then(|id| session.path(id))
        })
    };
    let first = id_of(app, "notes.txt");
    replaces(app, &project, "notes.txt");
    app.advance(NEXT);
    assert_ne!(id_of(app, "notes.txt"), first);
    assert_eq!(marked(app).as_deref(), Some("notes.txt"));
    renames(app, &project, "notes.txt", "other.txt");
    app.advance(NEXT);
    assert_eq!(marked(app), None);
}

/// The words of the line that folder `name` shows above its rows.
fn line(app: &mut ViewTest<Workbench>, name: &str) -> SharedString {
    let id = id_of(app, name).0 | INLINE;
    let line = element(app, &format!("{ID}-row-{id}"));
    line.name.expect("the row is named by its line")
}

/// Another program makes the entry `path` of the project, whose name the Explorer refuses, or
/// deletes it: while it is there, its folder cannot be listed.
pub(super) fn refused_name(app: &mut ViewTest<Workbench>, project: &Path, path: &str, there: bool) {
    // Only a verbatim path names it.
    let entry = format!(r"\\?\{}", project.join(path).display());
    let (done, what) = if there {
        (std::fs::write(entry, ""), What::Added)
    } else {
        (std::fs::remove_file(entry), What::Removed)
    };
    done.expect("a name the Explorer refuses");
    reports(app, &[(what, path)]);
}

/// A folder that another program left unreadable keeps its rows below the reason. When it can be
/// read again, the reason goes. Nobody asked for any of it, so nothing is said; what the person
/// asks for is.
#[gpui::test]
fn a_folder_that_cannot_be_listed_says_why_above_its_rows(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "src"));
    watched(app);
    let bad = r"src\bad.";
    let mut voice = Voice::of(app);
    let why = TR.text(&ExplorerError::Unsupported.text());
    let whole = [
        "docs",
        "src",
        "src/lib.rs",
        "src/main.rs",
        "notes.txt",
        "README.md",
    ];
    let refused = [
        "docs",
        "src",
        "src!",
        "src/lib.rs",
        "src/main.rs",
        "notes.txt",
        "README.md",
    ];
    select(app, "main.rs");
    for _ in 0..2 {
        refused_name(app, &project, bad, true);
        app.advance(NEXT);
        assert_eq!(rows(app), refused);
        assert_eq!(line(app, "src"), why);
        assert_eq!(voice.said(app), []);
        assert_eq!(selected(app), "src/main.rs");
        // The same reason, found again, changes nothing.
        let (looks, changes) = work(app);
        makes(app, &project, r"src\more.rs");
        app.advance(NEXT);
        assert_eq!(work(app), (looks + 1, changes));
        std::fs::remove_file(project.join(r"src\more.rs")).expect("it goes again");
        refused_name(app, &project, bad, false);
        app.advance(NEXT);
        assert_eq!(rows(app), whole);
        assert_eq!(voice.said(app), []);
        assert_eq!(selected(app), "src/main.rs");
    }
    refused_name(app, &project, bad, true);
    app.advance(NEXT);
    assert_eq!(voice.said(app), []);
    app.click("explorer-refresh");
    assert_eq!(voice.said(app).len(), 1);
}

/// The selection is on the line that says why a folder is refused, both out of view. When the
/// folder can be read again its line goes: the selection is on the folder, and nothing scrolls.
#[gpui::test]
fn the_selection_goes_from_a_line_to_its_folder(cx: &mut TestAppContext) {
    let mut opened = open_project_with(cx, true, 60);
    let (app, project) = opened.parts();
    watched(app);
    refused_name(app, &project, "bad.", true);
    app.advance(NEXT);
    select(app, "<root>");
    focus_tree(app);
    app.press("down");
    let folder = id_of(app, "<root>");
    assert_eq!(cursor(app), Some(NodeId(folder.0 | INLINE)));
    scroll_to(app, "f20.txt");
    let before = place(app, "f30.txt");
    refused_name(app, &project, "bad.", false);
    app.advance(NEXT);
    assert_eq!(cursor(app), Some(folder));
    assert_eq!(rows(app)[0], "docs", "the line went");
    assert_eq!(place(app, "f30.txt"), before);
}

/// A refusal that passes, as while a program holds the folder, never shows. One that is found
/// again a second later does, and its line goes by itself when the person comes back to the window
/// and the folder can be read.
#[gpui::test]
fn a_refusal_that_passes_is_not_shown(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "src"));
    watched(app);
    let prove = Duration::from_millis(PROVE);
    let (before, mut voice) = (rows(app), Voice::of(app));
    let denied = Denied::new(&project.join("src"));
    reports(app, &[(What::Added, r"src\x.rs")]);
    passes(app, GATHERED);
    let (looks, _) = work(app);
    passes(app, prove - MOMENT);
    assert_eq!((rows(app), work(app)), (before.clone(), (looks, 0)));
    drop(denied);
    passes(app, MOMENT);
    assert_eq!((rows(app), work(app)), (before.clone(), (looks + 1, 0)));

    let denied = Denied::new(&project.join("src"));
    reports(app, &[(What::Added, r"src\x.rs")]);
    passes(app, GATHERED);
    passes(app, prove);
    let line = "src!".to_owned();
    assert!(rows(app).contains(&line), "{:?}", rows(app));
    assert_eq!(voice.said(app), []);
    passes(app, prove * 5);
    assert_eq!(work(app).0, looks + 3, "it is not looked at again unasked");
    // Whoever gave the folder back did so in another window.
    drop(denied);
    app.deactivate();
    app.activate();
    assert_eq!(rows(app), before);
    assert_eq!(work(app).0, looks + 5, "with the project's own folder");
}
