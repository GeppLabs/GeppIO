//! The Explorer and the open documents after the application's own writes. A save, or a
//! replacement in the project, puts a new file in the place of a listed one: its row opens it,
//! shows its tab and renames it, and no folder is listed for it. A renamed file keeps its row
//! and is followed by its document. A file that another program replaced stays refused until a
//! refresh, and one that has the name a write asks for shows without it.
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

use geppio_app_core::questions::test_dialogs;
use geppio_core::document::registry::{Scope, named_error};
use geppio_core::explorer::ExplorerError;
use geppui::Announce;
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::Profile;
use super::tests_document_follow::types;
use super::tests_explorer::{agree, focus_tree, id_of, open_project, row_of, verbatim};
use super::tests_explorer_listing::{pause, resume};
use super::tests_git::{Script, alone, refresh};
use super::tests_said::{Voice, so};
use crate::git_fs::Request;
use crate::i18n::{Msg, Text};
use crate::said::Notice;
use crate::workbench::Workbench;

/// The active document's name, and the message the editor shows, if any.
fn shown(app: &ViewTest<Workbench>) -> (Option<String>, Option<Msg>) {
    app.read(|wb, _| {
        let documents = &wb.documents;
        let current = documents
            .current_id()
            .and_then(|id| documents.registry.get(id));
        (
            current.map(|document| document.name.clone()),
            documents.notice.as_ref().map(Notice::msg),
        )
    })
}

/// What [`shown`] answers when `name` opened and nothing was refused.
fn opened_as(name: &str) -> (Option<String>, Option<Msg>) {
    (Some(name.to_owned()), None)
}

/// What [`shown`] answers when a file was refused as changed and nothing is open.
fn refused_as_changed() -> (Option<String>, Option<Msg>) {
    (None, Some(ExplorerError::Stale.message()))
}

/// The operations the Explorer has started: a listing is always one of them.
fn operations(app: &ViewTest<Workbench>) -> u64 {
    app.read(|wb, _| wb.explorer.epoch.load(Ordering::SeqCst))
}

/// The active document's id.
pub(super) fn current(app: &ViewTest<Workbench>) -> u64 {
    let id = app.read(|wb, _| wb.documents.current_id());
    id.expect("an open document").0
}

/// The active document's text as it was last read or saved, when it has no unsaved change.
fn saved_text(app: &ViewTest<Workbench>) -> Option<String> {
    app.read(|wb, _| {
        let id = wb.documents.current_id()?;
        let document = wb.documents.registry.get(id)?;
        (!document.dirty()).then(|| document.draft.clone())
    })
}

/// Types `x` in the active document and saves it over its file at `path`. The Explorer starts
/// no operation for it.
pub(super) fn change_and_save(app: &mut ViewTest<Workbench>, path: &Path) {
    let on_disk = || std::fs::read_to_string(path).expect("the file on disk");
    let (before, started) = (on_disk(), operations(app));
    app.click(&format!("editor-left-{}", current(app)));
    app.type_text("x");
    app.press("ctrl-s");
    let after = on_disk();
    assert_eq!(
        after.len(),
        before.len() + 1,
        "the save reached the disk: {after:?}"
    );
    assert_eq!(saved_text(app), Some(after), "nothing is left to save");
    assert_eq!(operations(app), started, "a save lists nothing");
}

/// Closes the active document's tab.
pub(super) fn close_tab(app: &mut ViewTest<Workbench>) {
    app.click(&format!("document-tab-close-{}", current(app)));
}

/// Renames the tree's current item to `name`.
pub(super) fn rename_to(app: &mut ViewTest<Workbench>, name: &str) {
    focus_tree(app);
    app.press("f2");
    app.update(|wb, _, cx| {
        let field = &wb.explorer.form_field;
        field.update(cx, |field, cx| field.set_text(name, cx));
    });
    app.click("explorer-name-submit");
}

/// Whether the active document is a file of the open project, as its tab and title say.
fn in_project(app: &ViewTest<Workbench>) -> bool {
    app.read(|wb, _| {
        let root = wb.explorer.session().root().map(|root| root.id.0);
        let id = wb.documents.current_id().expect("an open document");
        wb.documents.registry.scope(id, root) == Some(Scope::Project)
    })
}

/// "Save as" to `path`, which the system's dialog answers.
pub(super) fn save_as(app: &mut ViewTest<Workbench>, path: &Path) {
    let path = path.to_owned();
    app.click("code-editor-save-as");
    app.cx().simulate_new_path_selection(|_| Some(path));
    app.settle();
}

/// Another program puts a new file with `text` in the place of the one at `path`.
pub(super) fn replace_outside(path: &Path, text: &str) {
    let incoming = path.with_extension("incoming");
    std::fs::write(&incoming, text).expect("a file of another program");
    std::fs::rename(&incoming, path).expect("put in the place of the listed one");
}

/// Searches the project for `text` in the Search activity.
fn search(app: &mut ViewTest<Workbench>, text: &str) {
    app.click("code-activity-search");
    app.click("code-search-query");
    app.type_text(text);
    app.press("enter");
    // The results come in batches, a millisecond apart.
    app.advance(Duration::from_millis(5));
}

#[gpui::test]
fn a_saved_file_opens_again_from_the_tree(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let (path, row) = (project.join("notes.txt"), row_of(app, "notes.txt"));
    app.click(&row);
    // Twice: the second save replaces the file the first one wrote.
    for _ in 0..2 {
        change_and_save(app, &path);
        close_tab(app);
        assert_eq!(shown(app).0, None);
        let before = operations(app);
        app.click(&row);
        assert_eq!(shown(app), opened_as("notes.txt"));
        let text = std::fs::read_to_string(&path).expect("the saved file");
        assert_eq!(saved_text(app), Some(text));
        assert_eq!(operations(app), before + 1, "the opening, and no listing");
        assert_eq!(row_of(app, "notes.txt"), row, "the same row");
    }
}

#[gpui::test]
fn the_row_of_a_saved_file_shows_its_open_tab(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "notes.txt"));
    change_and_save(app, &project.join("notes.txt"));
    app.click(&row_of(app, "README.md"));
    assert_eq!(shown(app), opened_as("README.md"));
    app.click(&row_of(app, "notes.txt"));
    assert_eq!(shown(app), opened_as("notes.txt"));
    let tabs = app.read(|wb, _| wb.documents.registry.documents().len());
    assert_eq!(tabs, 2, "the tab it had");
}

#[gpui::test]
fn a_saved_file_is_renamed_from_the_tree(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "notes.txt"));
    change_and_save(app, &project.join("notes.txt"));
    rename_to(app, "zz.txt");
    assert_eq!(shown(app), opened_as("zz.txt"));
    assert!(project.join("zz.txt").exists() && !project.join("notes.txt").exists());
}

/// The open file, renamed from the tree: the same row under its new name, still the one marked
/// as open.
#[gpui::test]
fn the_row_of_a_renamed_open_file_is_the_same_and_stays_marked(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let (file, row) = (id_of(app, "notes.txt"), row_of(app, "notes.txt"));
    app.click(&row);
    let started = operations(app);
    rename_to(app, "zz.txt");
    assert_eq!(operations(app), started + 1, "the rename, and no refresh");
    assert_eq!(row_of(app, "zz.txt"), row);
    let marked = app.read(|wb, _| wb.explorer.session().active());
    assert_eq!(marked, Some(file));
    app.click(&row);
    assert_eq!(shown(app), opened_as("zz.txt"));
}

/// Another program took the name of the new file a moment ago: nothing is written, and its file
/// shows without a refresh.
#[gpui::test]
fn a_refused_name_shows_the_file_that_has_it(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    // Twice: the root, folded and unfolded again, has the cursor.
    app.click(&row_of(app, "<root>"));
    app.click(&row_of(app, "<root>"));
    let taken = project.join("NEW.txt");
    std::fs::write(&taken, "outside\n").expect("another program's file");
    app.click("explorer-new-file");
    app.type_text("new.txt");
    app.click("explorer-name-submit");
    let notice = app.read(|wb, _| wb.explorer.session().mutation_notice().map(Text::msg));
    assert_eq!(notice, Some(Msg::ExplorerNameExists));
    assert!(app.exists(&row_of(app, "NEW.txt")));
    let text = std::fs::read_to_string(&taken).expect("the other program's file");
    assert_eq!(text, "outside\n");
    agree(app);
}

#[gpui::test]
fn a_file_saved_from_a_search_result_opens_from_the_tree(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "src"));
    let row = row_of(app, "main.rs");
    search(app, "fn main");
    app.click("code-search-result-0");
    assert_eq!(shown(app), opened_as("main.rs"));
    change_and_save(app, &project.join("src").join("main.rs"));
    close_tab(app);
    app.click("code-activity-explorer");
    app.click(&row);
    assert_eq!(shown(app), opened_as("main.rs"));
}

/// "Save as" over a file of the tree: its row opens what was saved there.
#[gpui::test]
fn a_file_another_document_was_saved_over_opens_from_the_tree(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "notes.txt"));
    test_dialogs::answer_with(Some(1));
    let started = operations(app);
    save_as(app, &project.join("README.md"));
    assert_eq!(test_dialogs::asked(), [Msg::DocumentsReplaceFileTitle]);
    test_dialogs::answer_with(None);
    assert_eq!(shown(app), opened_as("README.md"));
    assert_eq!(operations(app), started, "a save lists nothing");
    close_tab(app);
    app.click(&row_of(app, "README.md"));
    assert_eq!(shown(app), opened_as("README.md"));
    assert_eq!(saved_text(app).as_deref(), Some("alpha\n"));
}

/// Saves that end while an operation holds the grant are told to it when it is back, in
/// order: the listing held back here is of another folder, and never sees the file.
#[gpui::test]
fn saves_during_an_explorer_operation_reach_the_tree_after_it(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let (path, row) = (project.join("notes.txt"), row_of(app, "notes.txt"));
    app.click(&row);
    pause(app);
    app.click(&row_of(app, "src"));
    assert!(app.read(|wb, _| wb.explorer.held().is_none()));
    change_and_save(app, &path);
    change_and_save(app, &path);
    resume(app);
    assert!(app.exists(&row_of(app, "main.rs")), "the folder listed");
    close_tab(app);
    app.click(&row);
    assert_eq!(shown(app), opened_as("notes.txt"));
}

/// A refresh that lists the file a save just wrote already holds it: the save's word changes
/// nothing, and the file opens.
#[gpui::test]
fn a_refresh_that_saw_the_saved_file_keeps_what_it_found(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let first = id_of(app, "notes.txt");
    app.click(&row_of(app, "notes.txt"));
    pause(app);
    app.click("explorer-refresh");
    assert!(app.read(|wb, _| wb.explorer.held().is_none()));
    change_and_save(app, &project.join("notes.txt"));
    resume(app);
    assert_ne!(
        id_of(app, "notes.txt"),
        first,
        "the refresh found a new file"
    );
    close_tab(app);
    app.click(&row_of(app, "notes.txt"));
    assert_eq!(shown(app), opened_as("notes.txt"));
}

/// "Save as" while an operation holds the grant: a document saved to a new file of the project
/// is a file of the project all the same, and one saved elsewhere is not.
#[gpui::test]
fn a_document_saved_into_the_project_during_a_listing_belongs_to_it(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "notes.txt"));
    pause(app);
    app.click(&row_of(app, "src"));
    assert!(app.read(|wb, _| wb.explorer.held().is_none()));
    let elsewhere = Profile::create();
    save_as(app, &elsewhere.0.join("away.txt"));
    assert_eq!(shown(app), opened_as("away.txt"));
    assert!(!in_project(app));
    let copy = project.join("copy.txt");
    save_as(app, &copy);
    assert_eq!(shown(app), opened_as("copy.txt"));
    assert!(copy.exists(), "the copy is on disk");
    assert!(in_project(app));
    resume(app);
    assert!(in_project(app));
}

#[gpui::test]
fn an_open_document_renamed_in_the_explorer_stays_in_the_project(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click(&row_of(app, "src"));
    app.click(&row_of(app, "main.rs"));
    assert!(in_project(app), "opened from the tree");
    rename_to(app, "other.rs");
    assert_eq!(shown(app), opened_as("other.rs"));
    assert!(in_project(app), "renamed in the project");
}

/// A rename to a name that another file left moments before gives the renamed file the other's
/// creation time; the open document still follows its file, keeps its unsaved change and saves
/// it under the new name.
#[cfg(windows)]
#[gpui::test]
fn an_open_document_follows_such_a_rename(cx: &mut TestAppContext) {
    super::until_a_freed_name_gives_its_time(|| follows_such_a_rename(cx));
}

/// The rename of the test above, in a project of its own: whether the new name gave the file the
/// creation time of the file that had it.
#[cfg(windows)]
fn follows_such_a_rename(cx: &mut TestAppContext) -> bool {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let freed = project.join("README.md");
    super::set_created(&freed);
    let created = |path: &Path| std::fs::metadata(path).and_then(|file| file.created()).ok();
    let time = created(&freed);
    std::fs::rename(&freed, project.join("old.md")).expect("the name is free");
    app.click("explorer-refresh");
    app.click(&row_of(app, "notes.txt"));
    app.click(&format!("editor-left-{}", current(app)));
    app.type_text("x");
    let started = operations(app);
    rename_to(app, "README.md");
    let given = created(&freed) == time;
    assert_eq!(operations(app), started + 1, "the rename, and no refresh");
    assert_eq!(shown(app), opened_as("README.md"));
    assert_eq!(saved_text(app), None, "the change is still unsaved");
    app.click(&format!("editor-left-{}", current(app)));
    app.press("ctrl-s");
    let text = std::fs::read_to_string(&freed).expect("the renamed file");
    assert_eq!(text.len(), "xalpha\n".len(), "saved there: {text:?}");
    assert_eq!(saved_text(app), Some(text));
    given
}

/// A rename is not enough for the document to follow: what is in the file must be what the
/// document last read or saved. Otherwise nothing is saved until the file is read again.
#[gpui::test]
fn a_document_changed_outside_before_its_rename_is_not_followed(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "notes.txt"));
    // Written in place: it is still the file the tree listed.
    std::fs::write(project.join("notes.txt"), "outside\n").expect("another program's change");
    let mut voice = Voice::of(app);
    rename_to(app, "zz.txt");
    let unconfirmed = Msg::ExplorerRenameUnconfirmed;
    let refusal = so(Announce::Alert, unconfirmed);
    let renamed = so(Announce::Status, Msg::ExplorerFileRenamed);
    assert_eq!(voice.said(app), [refusal, renamed]);
    assert_eq!(
        shown(app),
        (Some("notes.txt".to_owned()), Some(unconfirmed))
    );
    app.click(&format!("editor-left-{}", current(app)));
    app.type_text("x");
    app.press("ctrl-s");
    assert!(
        !project.join("notes.txt").exists(),
        "nothing is written there"
    );
    let text = std::fs::read_to_string(project.join("zz.txt")).expect("the renamed file");
    assert_eq!(text, "outside\n");
}

/// The control of the tests above: the same steps, with the file replaced by another program.
#[gpui::test]
fn a_file_replaced_by_another_program_still_refuses(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let path = project.join("notes.txt");
    // Before the application ever opened it.
    replace_outside(&path, "outside\n");
    let started = operations(app);
    app.click(&row_of(app, "notes.txt"));
    assert_eq!(shown(app), refused_as_changed());
    assert_eq!(operations(app), started + 1, "the refusal, and no listing");
    // A refresh lists the new file, which opens.
    app.click("explorer-refresh");
    app.click(&row_of(app, "notes.txt"));
    assert_eq!(shown(app), opened_as("notes.txt"));
    assert_eq!(saved_text(app).as_deref(), Some("outside\n"));
    // After a save of the application's own: what the save put there is the file the tree may
    // open, and not what another program puts there next.
    change_and_save(app, &path);
    replace_outside(&path, "outside again\n");
    close_tab(app);
    app.click(&row_of(app, "notes.txt"));
    assert_eq!(shown(app), refused_as_changed());
}

/// A save that is refused because another program replaced the file tells the tree nothing.
#[gpui::test]
fn a_refused_save_leaves_the_replaced_file_refused(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let path = project.join("notes.txt");
    app.click(&row_of(app, "notes.txt"));
    app.click(&format!("editor-left-{}", current(app)));
    app.type_text("x");
    replace_outside(&path, "outside\n");
    app.press("ctrl-s");
    assert_eq!(saved_text(app), None, "the change is still unsaved");
    let text = std::fs::read_to_string(&path).expect("the other program's file");
    assert_eq!(text, "outside\n");
    app.click(&row_of(app, "notes.txt"));
    assert_eq!(shown(app).1, Some(ExplorerError::Stale.message()));
}

/// A save tells the tree of the file it replaced, never of the path alone: where the tree still
/// holds an older file, which another program replaced, its row stays refused.
#[gpui::test]
fn the_row_of_an_older_file_stays_refused_after_a_save(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let path = project.join("notes.txt");
    replace_outside(&path, "outside\n");
    search(app, "outside");
    app.click("code-search-result-0");
    assert_eq!(shown(app), opened_as("notes.txt"));
    change_and_save(app, &path);
    close_tab(app);
    app.click("code-activity-explorer");
    app.click(&row_of(app, "notes.txt"));
    assert_eq!(shown(app), refused_as_changed());
}

/// Another file with the same text took the place of the one that the tree holds. "Save file" goes
/// over it, with something to write or not, and tells the tree of that file and not of the one the
/// tab knew: the row stays refused, unless the folder was listed before the save.
#[gpui::test]
fn the_row_of_a_file_with_the_same_text_knows_what_a_save_replaced(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let path = project.join("notes.txt");
    app.click(&row_of(app, "notes.txt"));
    let mut text = "alpha\n".to_owned();
    for (typed, listed) in [("", false), ("x", false), ("x", true)] {
        assert_eq!(shown(app), opened_as("notes.txt"));
        app.click(&format!("editor-left-{}", current(app)));
        app.press("ctrl-home");
        app.type_text(typed);
        replace_outside(&path, &text);
        if listed {
            app.click("explorer-refresh");
        }
        app.press("ctrl-s");
        text.insert_str(0, typed);
        assert_eq!(
            saved_text(app),
            Some(text.clone()),
            "nothing is left to save"
        );
        close_tab(app);
        app.click(&row_of(app, "notes.txt"));
        if !listed {
            assert_eq!(shown(app), refused_as_changed(), "{typed:?}");
            app.click("explorer-refresh");
            app.click(&row_of(app, "notes.txt"));
        }
        assert_eq!(shown(app), opened_as("notes.txt"));
    }
}

/// A scripted Git that shows no change: its next answers are to have none either.
fn with_a_status(app: &mut ViewTest<Workbench>) -> Script {
    let git = Script::install(app);
    for _ in 0..3 {
        git.status(&[]);
    }
    refresh(app);
    git
}

/// Replaces `from` with `to` in the one place of the project that has it.
pub(super) fn replace_in_project(app: &mut ViewTest<Workbench>, from: &str, to: &str) {
    preview_a_replacement(app, from, to);
    app.click("code-search-replace-confirm");
    app.click("code-activity-explorer");
}

/// The same, up to its preview.
fn preview_a_replacement(app: &mut ViewTest<Workbench>, from: &str, to: &str) {
    search(app, from);
    app.click("code-search-replace");
    app.click("code-search-replacement");
    app.type_text(to);
    app.click("code-search-include-0");
    app.click("code-search-replace-preview");
}

#[gpui::test]
fn a_replaced_file_in_project_opens_again(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let (row, started) = (row_of(app, "notes.txt"), operations(app));
    let git = with_a_status(app);
    let mut voice = Voice::of(app);
    replace_in_project(app, "alpha", "omega");
    let done = so(Announce::Status, Msg::SearchReplaceDone);
    assert_eq!(voice.said(app).last(), Some(&done));
    let text = std::fs::read_to_string(project.join("notes.txt")).expect("the replaced file");
    assert_eq!(text, "omega\n", "the replacement reached the disk");
    assert_eq!(operations(app), started, "a replacement lists nothing");
    assert_eq!(git.asked(), [Request::Status, alone(&["notes.txt"])]);
    assert_eq!(row_of(app, "notes.txt"), row, "the same row");
    app.click(&row);
    assert_eq!(shown(app), opened_as("notes.txt"));
    assert_eq!(saved_text(app).as_deref(), Some("omega\n"));
}

/// Another program writes the file after the preview: the replacement leaves it as it is, and says
/// its end at once.
#[gpui::test]
fn a_replacement_that_refused_a_file_is_said_at_once(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let mut voice = Voice::of(app);
    preview_a_replacement(app, "alpha", "omega");
    replace_outside(&project.join("notes.txt"), "alpha again\n");
    app.click("code-search-replace-confirm");
    let text = std::fs::read_to_string(project.join("notes.txt")).expect("the other's file");
    assert_eq!(text, "alpha again\n");
    let (said, end) = (voice.said(app), so(Announce::Alert, Msg::SearchReplaceDone));
    assert_eq!(said.last(), Some(&end), "{said:?}");
}

/// The open tab of a file whose replacement is in doubt says so, with the file's name.
#[gpui::test]
fn a_replacement_in_doubt_is_said_of_its_tab(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click(&row_of(app, "notes.txt"));
    let mut voice = Voice::of(app);
    preview_a_replacement(app, "alpha", "omega");
    crate::document_fs::FAIL_AFTER_RENAME.set(true);
    app.click("code-search-replace-confirm");
    let lost = named_error("notes.txt", Msg::SearchReplaceLost);
    let (said, lost) = (voice.said(app), so(Announce::Status, lost));
    assert!(said.contains(&lost), "{said:?}");
}

/// A preview that the person gives up, a result whose place a draft no longer shows, and results
/// that go because the project changed are said as results.
#[gpui::test]
fn what_the_search_gives_up_is_said(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let mut voice = Voice::of(app);
    let mut says = |app: &mut ViewTest<Workbench>, message: Msg| {
        let (said, own) = (voice.said(app), so(Announce::Status, message));
        assert!(said.contains(&own), "{said:?}");
    };
    preview_a_replacement(app, "alpha", "omega");
    app.click("code-search-replace-cancel");
    says(app, Msg::SearchReplaceCanceled);
    app.click("code-search-result-0");
    types(app, "x");
    app.click("code-search-result-0");
    says(app, Msg::SearchPreserved);
    app.click("code-activity-explorer");
    app.click(&row_of(app, "README.md"));
    rename_to(app, "other.md");
    says(app, Msg::SearchTreeChanged);
}

/// A replacement whose file could not be confirmed tells the tree nothing: the project is listed
/// again instead.
#[gpui::test]
fn a_replacement_in_doubt_lists_the_tree_again(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "docs"));
    let mut voice = Voice::of(app);
    let started = operations(app);
    let git = with_a_status(app);
    preview_a_replacement(app, "alpha", "omega");
    // A folder that the project is then listed with again, and refused: nobody asked for it.
    let bad = verbatim(&project.join("docs").join("bad."));
    std::fs::write(bad, "").expect("a name the Explorer refuses");
    crate::document_fs::FAIL_AFTER_RENAME.set(true);
    app.click("code-search-replace-confirm");
    app.click("code-activity-explorer");
    let text = std::fs::read_to_string(project.join("notes.txt")).expect("the replaced file");
    assert_eq!(text, "omega\n", "the replacement reached the disk");
    assert_eq!(operations(app), started + 1, "the refresh");
    let docs = id_of(app, "docs");
    assert!(app.read(|wb, _| wb.explorer.session().error_of(docs).is_some()));
    let said = voice.said(app);
    let end = so(Announce::Alert, Msg::SearchReplaceDone);
    assert_eq!(said.last(), Some(&end), "{said:?}");
    let asked = git.asked();
    assert_eq!(asked[..2], [Request::Status, alone(&["notes.txt"])]);
    app.click(&row_of(app, "notes.txt"));
    assert_eq!(shown(app), opened_as("notes.txt"));
}
