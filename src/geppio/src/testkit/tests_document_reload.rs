//! "Reload from disk" of a project's file whose folder was deleted and made again, as Git does
//! when it changes the branch: the file is resolved again as a first open does, and only when
//! the person asks for it.
use std::path::{Path, PathBuf};

use geppio_app_core::questions::test_dialogs;
use geppio_core::document::DocumentError;
use geppio_platform::watch::What;
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::tests_document_follow::{
    NEXT, QUIET, changed, clean, follow, notice, reports, tab, types, writes,
};
use super::tests_explorer::{open_project, row_of};
use super::tests_explorer_saved::change_and_save;
use super::{Profile, run_command};
use crate::i18n::Msg;
use crate::workbench::Workbench;

const KNOWN: &str = "fn main() {}\n";

/// The project's `src/main.rs` is open, and its folder is deleted. Returns the folder's path.
fn without_its_folder(app: &mut ViewTest<Workbench>, project: &Path) -> PathBuf {
    app.click(&row_of(app, "src"));
    follow(app, "main.rs");
    let src = project.join("src");
    std::fs::remove_dir_all(&src).expect("another program's deletion");
    src
}

/// The watch reports the folder that took the place of the deleted one.
fn made_again(app: &mut ViewTest<Workbench>) {
    reports(app, &[(What::Removed, "src"), (What::Added, "src")]);
    app.advance(QUIET);
}

/// The folder comes back with the file, on another branch.
fn on_another_branch(app: &mut ViewTest<Workbench>, src: &Path) {
    std::fs::create_dir(src).expect("the folder, made again");
    std::fs::write(src.join("main.rs"), "// another branch\n").expect("its file");
    made_again(app);
}

/// The folder comes back with the file: the tab says that something changed and takes nothing by
/// itself; the person's reload brings the new text. From then on the file is like any other.
#[gpui::test]
fn a_folder_made_again_with_the_file_reloads(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let src = without_its_folder(app, &project);
    on_another_branch(app, &src);
    let marked = clean(KNOWN).saying(DocumentError::Conflict);
    assert_eq!(tab(app, "main.rs"), marked);
    app.click("code-editor-reload");
    assert_eq!(tab(app, "main.rs"), clean("// another branch\n"));
    assert_eq!(notice(app), Some(Msg::DocumentsReloaded));
    change_and_save(app, &src.join("main.rs"));
    writes(app, &project, r"src\main.rs", "// from outside\n");
    app.advance(NEXT);
    assert_eq!(tab(app, "main.rs"), clean("// from outside\n"));
}

/// The same with a draft: it stays until the person says that it may go.
#[gpui::test]
fn a_draft_of_a_folder_made_again_waits_for_the_question(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let src = without_its_folder(app, &project);
    types(app, "x");
    on_another_branch(app, &src);
    let marked = || changed("xfn main() {}\n").saying(DocumentError::Conflict);
    assert_eq!(tab(app, "main.rs"), marked());
    assert!(!app.exists("document-conflict-left"), "no text to choose");
    app.click("code-editor-reload");
    assert_eq!(tab(app, "main.rs"), marked(), "the person cancelled");
    test_dialogs::answer_with(Some(1));
    app.click("code-editor-reload");
    test_dialogs::answer_with(None);
    assert_eq!(test_dialogs::asked().len(), 2);
    assert_eq!(tab(app, "main.rs"), clean("// another branch\n"));
}

/// The folder comes back without the file: the tab says that the file is gone.
#[gpui::test]
fn a_folder_made_again_without_the_file_says_it_is_missing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let src = without_its_folder(app, &project);
    std::fs::create_dir(&src).expect("the folder, made again");
    app.click("code-editor-reload");
    let missing = clean(KNOWN).saying(DocumentError::Missing);
    assert_eq!(tab(app, "main.rs"), missing);
    assert_eq!(notice(app), Some(Msg::DocumentsErrorMissing));
}

/// A junction in the place of the folder is never followed, whatever the person asks.
#[gpui::test]
fn a_folder_made_again_as_a_link_is_refused(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let src = without_its_folder(app, &project);
    let other = Profile::create();
    std::fs::write(other.0.join("main.rs"), "// elsewhere\n").expect("a file elsewhere");
    run_command(&["mklink", "/J"], &[&src, &other.0]);
    made_again(app);
    app.click("code-editor-reload");
    let refused = clean(KNOWN).saying(DocumentError::Unsupported);
    assert_eq!(tab(app, "main.rs"), refused);
    std::fs::remove_dir(&src).expect("the junction");
}
