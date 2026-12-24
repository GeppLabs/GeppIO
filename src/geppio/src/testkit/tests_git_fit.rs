//! The row of a file in Git's lists is one line whatever its path. The project is real;
//! Git's replies are scripted ([`Script`]).
use geppio_core::apps::code::GitMode;
use geppio_core::git::history::{Detail, File, Page, Summary};
use geppui::testing::ViewTest;
use gpui::{Bounds, Pixels, TestAppContext};

use super::tests_explorer::{element, open_project};
use super::tests_git::{Script, open_git_window, refresh};
use crate::workbench::Workbench;

/// Where `label` is and where its row is, which is named by the whole `path`.
fn place(
    app: &mut ViewTest<Workbench>,
    label: &'static str,
    path: &str,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let row = label.strip_prefix("label-").expect("a label's name");
    assert_eq!(element(app, row).name.as_deref(), Some(path));
    let label = app.cx().debug_bounds(label).expect("the file's label");
    (label, app.bounds(row))
}

/// The file at `path` changed, and is the one file of a commit: where it shows in the Git
/// window, in the panel of the Sidebar, which is much narrower, and in the window's history.
fn places(
    app: &mut ViewTest<Workbench>,
    script: &Script,
    path: &str,
) -> [(Bounds<Pixels>, Bounds<Pixels>); 3] {
    script.status(&[(1, path, ' ', 'M')]);
    refresh(app);
    let window = place(app, "label-git-window-file-working-1", path);
    let panel = place(app, "label-git-code-file-working-1", path);
    let (hash, author) = ("0123456789ab".to_owned(), "Author".to_owned());
    let (date, subject) = ("2026-01-01".to_owned(), "A change".to_owned());
    let detail = Detail {
        id: 3,
        hash: hash.clone(),
        author: author.clone(),
        date: date.clone(),
        subject: subject.clone(),
        message: subject.clone(),
        parents: Vec::new(),
        files: vec![File {
            id: 7,
            name: path.to_owned(),
            status: 'M',
        }],
    };
    let entry = Summary {
        id: 3,
        hash,
        author,
        date,
        subject,
    };
    app.update(|wb, _, cx| {
        wb.git.mode = GitMode::History;
        wb.git.history = Some(Page {
            snapshot: 1,
            commits: vec![entry],
            cursor: None,
            detached: false,
            unborn: false,
            limited: false,
        });
        wb.git.commit = Some(detail);
        cx.notify();
    });
    app.settle();
    let history = place(app, "label-git-window-history-file-7", path);
    app.update(|wb, _, cx| {
        wb.git.mode = GitMode::Changes;
        cx.notify();
    });
    app.settle();
    [window, panel, history]
}

/// A label begins with the file's name (the module's own test), so what does not fit in its
/// room is the end of the folder, or of a name that is longer than the room.
#[gpui::test]
fn a_file_s_row_is_one_line_whatever_its_path(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = Script::install(app);
    script.status(&[(1, "tests_shown.rs", ' ', 'M')]);
    refresh(app);
    app.click("code-activity-git");
    open_git_window(app);
    let short = places(app, &script, "tests_shown.rs");
    for (label, row) in &short {
        assert!(label.left() >= row.left() && label.right() < row.right());
    }
    let deep = format!("{}/tests_shown.rs", ["folder"; 30].join("/"));
    let long = format!("src/{}.rs", "name".repeat(60));
    for path in [deep, long] {
        assert_eq!(places(app, &script, &path), short, "{path}");
    }
}
