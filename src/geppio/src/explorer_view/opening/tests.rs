//! A window registers the folders that it opens, on the real disk. The rules of the list and of
//! its file are in `projects_fs/tests/`.

use std::path::{Path, PathBuf};
use std::slice::from_ref;
use std::time::Duration;

use geppio_app_core::notifications::Notification;
use geppio_app_core::questions::test_dialogs;
use geppio_core::explorer::NodeId;
use geppio_core::projects::{Index, Inspected, Project, Trust};
use geppio_core::workspace::{FILES, Missing, RememberedFile, Selection};
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::super::CLOSE_DEADLINE;
use super::*;
use crate::options::Options;
use crate::projects_fs::{FILE, Taking, Working};
use crate::testkit::{self, Profile};

const MOMENT: u64 = 1_766_275_200_000;
/// Where the session's file is written before it takes its name.
const STAGING: &str = geppio_fs::ProfileFile::WorkspaceSessionStaging.name();

/// A folder with a file and a folder in it.
pub(in crate::explorer_view) fn folder() -> Profile {
    let folder = Profile::create();
    std::fs::create_dir(folder.0.join("src")).expect("a folder of the test project");
    write(&folder, "notes.txt", "alpha\n");
    folder
}

pub(in crate::explorer_view) fn write(folder: &Profile, name: &str, text: &str) {
    std::fs::write(folder.0.join(name), text).expect("a file of the test");
}

/// A window of GeppIO Code with the data folder `profile`.
pub(in crate::explorer_view) fn window(
    cx: &mut TestAppContext,
    profile: &Profile,
) -> ViewTest<Workbench> {
    let options = Options {
        profile: Some(testkit::real_profile(&profile.0)),
        ..testkit::options()
    };
    let mut app = testkit::open_with(cx, options);
    app.activate();
    app.click("app-geppio-code");
    app
}

/// The person picks the folder at `path`.
pub(in crate::explorer_view) fn choose(app: &mut ViewTest<Workbench>, path: &Path) {
    app.update(|wb, _, cx| {
        wb.automation.hooks.project = Some(path.to_owned());
        wb.open_project_folder(cx);
    });
}

pub(in crate::explorer_view) fn open(app: &mut ViewTest<Workbench>, path: &Path) {
    choose(app, path);
    assert!(is_open(app), "the folder opens");
}

fn is_open(app: &ViewTest<Workbench>) -> bool {
    app.read(|wb, _| wb.explorer.session.root().is_some())
}

pub(in crate::explorer_view) fn close(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, cx| wb.release_project(cx));
    assert!(!is_open(app));
}

/// The list as the window's run knows it.
fn list(app: &ViewTest<Workbench>) -> Option<Index> {
    app.read(|wb, _| wb.explorer.projects().readable())
}

fn file(profile: &Profile) -> PathBuf {
    profile.0.join(FILE)
}

/// The list as the file has it, which is the one that the run knows.
fn saved(app: &ViewTest<Workbench>, profile: &Profile) -> Index {
    let bytes = std::fs::read(file(profile)).expect("the list's file");
    let index = Index::read(&bytes).expect("a list");
    assert_eq!(list(app).as_ref(), Some(&index));
    index
}

fn paths(index: &Index) -> Vec<PathBuf> {
    let path = |project: &Project| PathBuf::from(project.folder().path());
    index.projects().iter().map(path).collect()
}

#[gpui::test]
fn opening_a_folder_registers_it_once_by_identity(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    open(&mut app, &project.0);
    let first = saved(&app, &profile);
    assert_eq!(paths(&first), from_ref(&project.0));
    close(&mut app);
    open(&mut app, &project.0);
    close(&mut app);
    let mut name = project.0.clone().into_os_string();
    name.push("-renamed");
    let renamed = Profile(name.into());
    std::fs::rename(&project.0, &renamed.0).expect("a renamed folder");
    open(&mut app, &renamed.0);
    let again = saved(&app, &profile);
    assert_eq!(paths(&again), from_ref(&renamed.0));
    assert_eq!(again.projects()[0].id(), first.projects()[0].id());
}

/// The person trusted the project, and its folder has another name by now: the path it had is
/// looked at on the disk before the trust stays.
#[gpui::test]
fn a_trusted_folder_with_another_name_has_its_old_path_looked_at(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    open(&mut app, &project.0);
    close(&mut app);
    trust(&profile);
    let mut name = project.0.clone().into_os_string();
    name.push("-renamed");
    let renamed = Profile(name.into());
    std::fs::rename(&project.0, &renamed.0).expect("a renamed folder");
    host_fs::asked::note();
    open(&mut app, &renamed.0);
    let asked = host_fs::asked::noted();
    let old = project.0.to_str().expect("a Unicode path");
    assert!(asked.iter().any(|path| path == old), "{asked:?}");
    let list = saved(&app, &profile);
    assert_eq!(paths(&list), from_ref(&renamed.0));
    let now = renamed.0.to_str().expect("a Unicode path");
    let now = Inspected::inspect(now, &mut HostFs).expect("the folder is there");
    let trust = app.read(|wb, _| wb.explorer.projects().trust(&now));
    assert_eq!(trust, Some(Trust::Trusted));
}

/// The file says that the person trusts its projects.
fn trust(profile: &Profile) {
    let list = std::fs::read_to_string(file(profile)).expect("the list's file");
    let trusting = list.replace(r#""trust":"restricted""#, r#""trust":"trusted""#);
    assert_ne!(trusting, list);
    write(profile, FILE, &trusting);
}

/// The project that a window has open never leaves the list, and one it closed may.
#[gpui::test]
fn the_project_is_open_until_its_folder_closes(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    // As the list says it, and as the window's project does.
    let held = |app: &ViewTest<Workbench>| {
        app.read(|wb, _| {
            let open = wb.explorer.projects().open();
            assert_eq!(wb.project.id(), open.first());
            open
        })
    };
    open(&mut app, &project.0);
    let id = saved(&app, &profile).projects()[0].id().clone();
    assert_eq!(held(&app), from_ref(&id));
    app.update(|wb, _, cx| wb.explorer_refresh(cx));
    assert_eq!(held(&app), [id], "a refresh closes nothing");
    close(&mut app);
    assert_eq!(held(&app), []);
}

#[gpui::test]
fn a_replaced_folder_is_a_new_project(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    open(&mut app, &project.0);
    let first = saved(&app, &profile);
    close(&mut app);
    std::fs::remove_dir_all(&project.0).expect("the folder goes");
    std::fs::create_dir(&project.0).expect("another folder at its path");
    open(&mut app, &project.0);
    let replaced = saved(&app, &profile);
    assert_eq!(paths(&replaced), from_ref(&project.0));
    assert_ne!(replaced.projects()[0].id(), first.projects()[0].id());
}

/// The data folder, a folder inside it and one that has it never open.
#[gpui::test]
fn the_data_folder_is_refused(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let inside = profile.0.join("inside");
    std::fs::create_dir(&inside).expect("a folder in the data folder");
    let mut app = window(cx, &profile);
    for refused in [&profile.0, &inside, &testkit::temp_folder()] {
        choose(&mut app, refused);
        assert!(!is_open(&app));
        assert_eq!(list(&app), None);
        assert!(!file(&profile).exists());
    }
}

/// The restoration goes on from the consent, which is a window of the system.
pub(in crate::explorer_view) fn restore(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, cx| {
        let project = {
            let memory = crate::explorer_fs::lock(&wb.explorer.memory);
            memory.state.record.project.clone()
        };
        (wb.explorer.restoring, wb.explorer.busy) = (true, true);
        wb.explorer_consented(true, project.expect("a remembered project"), cx);
    });
}

/// The next run restores the project: it counts as an opening.
#[gpui::test]
fn a_restored_project_finds_its_entry(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    staged::at(MOMENT);
    open(&mut app, &project.0);
    let first = saved(&app, &profile);
    assert_eq!(first.projects()[0].opened_ms(), Some(MOMENT));
    staged::at(MOMENT + 1);
    let mut next = window(later, &profile);
    assert_eq!(list(&next), None);
    restore(&mut next);
    assert!(is_open(&next));
    let restored = saved(&next, &profile);
    assert_eq!(paths(&restored), from_ref(&project.0));
    assert_eq!(restored.projects()[0].id(), first.projects()[0].id());
    assert_eq!(restored.projects()[0].opened_ms(), Some(MOMENT + 1));
}

/// The file `name` of the open folder.
pub(in crate::explorer_view) fn file_of(app: &ViewTest<Workbench>, name: &str) -> NodeId {
    app.read(|wb, _| {
        let mut nodes = wb.explorer.session.listings().flat_map(|(_, nodes)| nodes);
        let node = nodes.find(|node| node.name == name);
        node.map(|node| node.id).expect("the file is listed")
    })
}

/// A data folder that remembers a project with an open file, which changed since; and the
/// project's folder.
pub(in crate::explorer_view) fn remembers_a_changed_file(
    cx: &mut TestAppContext,
) -> (Profile, Profile) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    open(&mut app, &project.0);
    let notes = file_of(&app, "notes.txt");
    app.update(|wb, _, cx| wb.explorer_open_file(notes, cx));
    // The periodic check, and what it waits for.
    for _ in 0..2 {
        app.advance(Duration::from_secs(2));
    }
    write(&project, "notes.txt", "another text\n");
    (profile, project)
}

/// A file changed meanwhile, and the person cancels at the question about it.
#[gpui::test]
fn a_canceled_restoration_registers_nothing(cx: &mut TestAppContext, later: &mut TestAppContext) {
    let (profile, _project) = remembers_a_changed_file(cx);
    let bytes = std::fs::read(file(&profile)).expect("the list's file");
    let mut next = window(later, &profile);
    test_dialogs::asked();
    test_dialogs::answer_with(None);
    restore(&mut next);
    assert_eq!(test_dialogs::asked().len(), 1, "the file is asked about");
    assert!(!is_open(&next));
    assert_eq!(list(&next), None);
    assert_eq!(std::fs::read(file(&profile)).ok(), Some(bytes));
}

/// The folder shows while its registration did not begin.
#[gpui::test]
fn opening_does_not_wait_for_the_list(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    let held = staged::hold();
    open(&mut app, &project.0);
    let shows = app.read(|wb, _| {
        let session = &wb.explorer.session;
        let root = session.root().map(|root| root.id);
        root.and_then(|root| session.children(root)).map(<[_]>::len)
    });
    assert_eq!(shows, Some(2));
    assert!(!app.read(|wb, _| wb.explorer.busy));
    assert_eq!(list(&app), None);
    assert!(app.read(|wb, _| wb.writing()), "a case waits for it");
    // The window goes on: the folder closes, and what was opened is registered all the same.
    close(&mut app);
    drop(held);
    app.settle();
    assert_eq!(paths(&saved(&app, &profile)), from_ref(&project.0));
    assert!(!app.read(|wb, _| wb.writing()));
    assert!(app.read(|wb, _| wb.project.id().is_none()));
}

/// The person closes the window, which waits for the list: no frame is drawn of one that is gone.
fn closes(app: &mut ViewTest<Workbench>) {
    test_dialogs::asked();
    let view = app.view().clone();
    let cx = app.cx();
    let closes = cx.update(|window, cx| view.update(cx, |wb, cx| wb.close_requested(window, cx)));
    assert!(!closes);
    cx.run_until_parked();
    let closing = app.read(|wb, _| wb.explorer.closing);
    assert_eq!(closing, Closing::Listing);
}

/// The project is remembered by then, and the window goes when the list has its folder.
#[gpui::test]
fn a_window_that_closes_waits_for_its_folder_to_be_registered(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    let held = staged::hold();
    open(&mut app, &project.0);
    closes(&mut app);
    assert!(!file(&profile).exists());
    drop(held);
    app.cx().run_until_parked();
    assert!(app.cx().windows().is_empty());
    assert_eq!(test_dialogs::asked(), []);
    assert_eq!(paths(&saved(&app, &profile)), from_ref(&project.0));
}

/// It does not wait for ever. A folder that is only slow to be registered is no loss: nobody is told.
#[gpui::test]
fn a_window_does_not_wait_for_ever_for_its_folder_to_be_registered(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    let held = staged::hold();
    open(&mut app, &project.0);
    closes(&mut app);
    let cx = app.cx();
    cx.executor().advance_clock(CLOSE_DEADLINE);
    cx.run_until_parked();
    assert_eq!(test_dialogs::asked(), []);
    assert!(cx.windows().is_empty());
    drop(held);
}

/// The person takes the project, whose folder is closed, out of the list, and the write hangs until
/// what this gives is dropped.
fn leaves_the_list(app: &mut ViewTest<Workbench>) -> Working {
    let list = list(app).expect("a list");
    let id = list.projects()[0].id().clone();
    app.update(|wb, _, _| {
        let projects = wb.explorer.projects();
        let writing = projects.writes();
        assert_eq!(projects.takes(&id, Taking::Place), Ok(()));
        writing
    })
}

/// What was taken away is told in words of its own, and nothing is told of the session, which is
/// saved; so it is too when the window waits for an operation of the Explorer.
#[gpui::test]
fn a_window_that_waited_too_long_says_what_was_taken_away(
    cx: &mut TestAppContext,
    other: &mut TestAppContext,
) {
    for (cx, busy) in [(cx, false), (other, true)] {
        let (profile, project, more) = (Profile::create(), folder(), folder());
        let mut app = window(cx, &profile);
        open(&mut app, &project.0);
        close(&mut app);
        if !busy {
            open(&mut app, &more.0);
        }
        let writing = leaves_the_list(&mut app);
        if busy {
            test_dialogs::asked();
            app.update(|wb, window, cx| {
                wb.explorer.busy = true;
                assert!(!wb.close_requested(window, cx));
            });
            let closing = app.read(|wb, _| wb.explorer.closing);
            assert_eq!(closing, Closing::Waiting);
        } else {
            closes(&mut app);
            assert!(app.read(|wb, _| wb.close_save_needed()));
        }
        let cx = app.cx();
        cx.executor().advance_clock(CLOSE_DEADLINE);
        cx.run_until_parked();
        assert_eq!(test_dialogs::asked(), [Msg::ProjectsTitle], "{busy}");
        assert!(cx.windows().is_empty());
        drop(writing);
    }
}

/// Of both there is a message, the session's first; also when nothing is being written.
#[gpui::test]
fn a_window_that_closes_tells_of_the_session_and_then_of_the_list(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    open(&mut app, &project.0);
    close(&mut app);
    drop(leaves_the_list(&mut app));
    test_dialogs::asked();
    let view = app.view().clone();
    let cx = app.cx();
    cx.update(|window, cx| {
        view.update(cx, |wb, cx| {
            wb.explorer.profile_warning = true;
            assert!(!wb.explorer.projects().writing());
            assert!(!wb.close_requested(window, cx));
        });
    });
    cx.run_until_parked();
    let both = [Msg::DraftsProfileTitle, Msg::ProjectsTitle];
    assert_eq!(test_dialogs::asked(), both);
    assert!(cx.windows().is_empty());
}

/// The folder is at another path as its registration comes to it, so the file is not read for it: what
/// "Projects" says of the list is still true.
#[gpui::test]
fn a_registration_that_read_nothing_leaves_what_the_window_says(cx: &mut TestAppContext) {
    use std::os::windows::fs::OpenOptionsExt;
    let (profile, project, above) = (Profile::create(), folder(), Profile::create());
    let mut app = window(cx, &profile);
    let app = &mut app;
    open(app, &project.0);
    close(app);
    let held = staged::hold();
    open(app, &project.0);
    close(app);
    // Shared with nobody, so the window cannot read it.
    let taken = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(file(&profile))
        .expect("the file of the test");
    app.update(|wb, _, cx| wb.manage_projects(cx));
    let says = |app: &mut ViewTest<Workbench>| {
        let elements = app.elements().into_iter().map(|one| one.id);
        elements
            .filter(|id| id.starts_with("projects-note-"))
            .count()
    };
    let words = says(app);
    assert!(words > 0);
    drop(taken);
    let moved = above.0.join("moved");
    std::fs::rename(&project.0, &moved).expect("a moved folder");
    drop(held);
    app.settle();
    assert!(!app.read(|wb, _| wb.writing()));
    assert_eq!(says(app), words);
    open(app, &moved);
    assert_eq!(says(app), 0);
}

/// An operation that another one took the place of leaves no folder open.
#[gpui::test]
fn a_superseded_opening_registers_nothing(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    app.update(|wb, _, _| wb.explorer.listing.pause());
    choose(&mut app, &project.0);
    app.update(|wb, _, _| {
        wb.explorer.ticket += 1;
        wb.explorer.listing.resume();
    });
    assert!(!is_open(&app));
    assert_eq!(list(&app), None);
    assert!(!file(&profile).exists());
}

#[gpui::test]
fn no_folder_open_reads_and_writes_nothing(cx: &mut TestAppContext) {
    let profile = Profile::create();
    write(&profile, FILE, "damaged");
    let mut app = window(cx, &profile);
    app.advance(Duration::from_secs(10));
    assert_eq!(list(&app), None);
    assert_eq!(told(&app), [], "nobody looked at it");
    let text = std::fs::read_to_string(file(&profile)).ok();
    assert_eq!(text.as_deref(), Some("damaged"));
}

/// "Remember project and saved tabs" goes with the folder.
#[gpui::test]
fn the_preference_of_the_window_decides_what_is_written(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    app.update(|wb, _, cx| wb.workspace_configure(false, cx));
    open(&mut app, &project.0);
    assert_eq!(
        list(&app).map(|list| paths(&list)),
        Some(vec![project.0.clone()])
    );
    assert!(!file(&profile).exists());
    close(&mut app);
    app.update(|wb, _, cx| wb.workspace_configure(true, cx));
    assert!(!file(&profile).exists(), "until its next opening");
    open(&mut app, &project.0);
    assert_eq!(paths(&saved(&app, &profile)), from_ref(&project.0));
    // "Forget local recovery" is about the copies of the drafts and the remembered project.
    let bytes = std::fs::read(file(&profile)).ok();
    app.update(|wb, _, cx| wb.workspace_forget(cx));
    let remembers = app.read(|wb, _| wb.explorer.workspace.as_ref().map(|it| it.remember));
    assert_eq!(remembers, Some(false));
    assert_eq!(std::fs::read(file(&profile)).ok(), bytes);
}

/// What is remembered cannot be written, so the window has the preference in error, which the file
/// does not say.
#[gpui::test]
fn a_session_in_error_keeps_the_folder_out_of_the_file(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    write(&profile, STAGING, "left by an interrupted write");
    open(&mut app, &project.0);
    let status = app.read(|wb, _| wb.explorer.workspace.clone());
    assert!(status.expect("the session was read").error.is_some());
    let known = list(&app).map(|list| paths(&list));
    assert_eq!(known, Some(vec![project.0.clone()]), "for this run");
    assert!(!file(&profile).exists());
}

/// Another running copy turned the preference off, and this one does not know it yet: its write
/// of the remembered project finds the file changed. A restoration writes nothing before it.
#[gpui::test]
fn a_preference_that_another_copy_turned_off_holds_here(
    cx: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    let (profile, one, two) = (Profile::create(), folder(), folder());
    let mut app = window(cx, &profile);
    let mut other = window(second, &profile);
    other.update(|wb, _, cx| wb.workspace_configure(false, cx));
    open(&mut app, &one.0);
    let known = list(&app).map(|list| paths(&list));
    assert_eq!(known, Some(vec![one.0.clone()]), "for this run");
    open(&mut other, &two.0);
    assert!(!file(&profile).exists());

    let profile = Profile::create();
    let mut app = window(cx, &profile);
    open(&mut app, &one.0);
    let bytes = std::fs::read(file(&profile)).expect("the list's file");
    let mut next = window(second, &profile);
    app.update(|wb, _, cx| wb.workspace_configure(false, cx));
    restore(&mut next);
    assert!(is_open(&next));
    let known = list(&next).map(|list| paths(&list));
    assert_eq!(known, Some(vec![one.0.clone()]), "for this run");
    assert_eq!(std::fs::read(file(&profile)).ok(), Some(bytes));
}

/// The same, as a folder opens and what is remembered of it no longer fits: nothing is written
/// and nothing fails, so only the file tells that the preference is off.
#[gpui::test]
fn a_preference_turned_off_elsewhere_holds_when_nothing_is_remembered(
    cx: &mut TestAppContext,
    second: &mut TestAppContext,
) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    open(&mut app, &project.0);
    close(&mut app);
    let mut other = window(second, &profile);
    other.update(|wb, _, cx| wb.workspace_configure(false, cx));
    let bytes = std::fs::read(file(&profile)).expect("the list's file");
    app.update(|wb, _, _| {
        let mut memory = crate::explorer_fs::lock(&wb.explorer.memory);
        let mut source = memory.state.record.clone();
        let missing = |number: usize| RememberedFile {
            names: vec![format!("{number}.txt")],
            hash: String::new(),
            dirty: false,
            language: None,
            selection: Selection::default(),
        };
        source.files = (0..=FILES).map(missing).collect();
        let indices = (0..=FILES).collect();
        memory.missing = Some(Missing { source, indices });
    });
    open(&mut app, &project.0);
    let status = app.read(|wb, _| wb.explorer.workspace.clone());
    let status = status.expect("the session was read");
    assert!(status.remember && status.error.is_none() && status.notice.is_some());
    let known = list(&app).map(|list| paths(&list));
    assert_eq!(known, Some(vec![project.0.clone()]), "for this run");
    assert_eq!(std::fs::read(file(&profile)).ok(), Some(bytes));
}

/// Windows of one data folder have one list, and another data folder has its own.
#[gpui::test]
fn every_window_of_a_data_folder_has_the_same_list(cx: &mut TestAppContext) {
    let (profile, other) = (Profile::create(), Profile::create());
    let (one, two) = (folder(), folder());
    let mut first = window(cx, &profile);
    open(&mut first, &one.0);
    // It reads the remembered project as it opens.
    let mut second = window(cx, &profile);
    open(&mut second, &two.0);
    assert_eq!(
        paths(&saved(&first, &profile)),
        [one.0.clone(), two.0.clone()]
    );
    let mut third = window(cx, &other);
    assert_eq!(list(&third), None);
    open(&mut third, &one.0);
    assert_eq!(paths(&saved(&third, &other)), from_ref(&one.0));
    assert_eq!(saved(&second, &profile).projects().len(), 2);
}

/// The entries in the bell, newest first.
fn told(app: &ViewTest<Workbench>) -> Vec<Notification> {
    app.read(|wb, _| wb.panels.notifications.items().to_vec())
}

/// The list cannot be read, and then the end of a trust cannot be written: each is told once, in
/// the bell.
#[gpui::test]
fn the_bell_tells_each_problem_once(cx: &mut TestAppContext) {
    let (profile, project, above) = (Profile::create(), folder(), Profile::create());
    let mut app = window(cx, &profile);
    open(&mut app, &project.0);
    close(&mut app);
    let list = std::fs::read_to_string(file(&profile)).expect("the list's file");
    write(&profile, FILE, "damaged");
    for _ in 0..2 {
        open(&mut app, &project.0);
        close(&mut app);
        let told = told(&app);
        assert_eq!(told.len(), 1);
        assert_eq!((told[0].number, told[0].read), (1, false));
        assert_eq!(told[0].title, Msg::ProjectsTitle.into());
        assert_eq!(told[0].message, Msg::ProjectsUnreadableNotice.into());
    }
    // The person trusted the project, which is inside another folder by now.
    write(&profile, FILE, &list);
    trust(&profile);
    let trusting = std::fs::read_to_string(file(&profile)).ok();
    let moved = above.0.join("moved");
    std::fs::rename(&project.0, &moved).expect("a moved folder");
    writable(&profile, false);
    for _ in 0..2 {
        open(&mut app, &moved);
        close(&mut app);
        let told = told(&app);
        assert_eq!(told.len(), 2);
        assert_eq!((told[0].number, told[1].number), (2, 1));
        assert_eq!(told[0].message, Msg::ProjectsRestrictionNotSaved.into());
    }
    writable(&profile, true);
    let left = std::fs::read_to_string(file(&profile)).ok();
    assert_eq!(left, trusting, "it was not written");
    open(&mut app, &moved);
    assert_eq!(told(&app).len(), 2);
    let trust = saved(&app, &profile).projects()[0].recorded_trust();
    assert_eq!(trust, Trust::Restricted);
}

/// Whether the list's file may be replaced.
fn writable(profile: &Profile, writable: bool) {
    let file = file(profile);
    let mut permissions = std::fs::metadata(&file)
        .expect("the list's file")
        .permissions();
    permissions.set_readonly(!writable);
    std::fs::set_permissions(&file, permissions).expect("the file's attribute");
}

/// The state that the trace and the automation write out holds nothing of the list, also when
/// its file cannot be read.
#[gpui::test]
fn no_trace_holds_a_piece_of_the_list(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    for damaged in [false, true] {
        if damaged {
            write(&profile, FILE, "damaged");
        }
        close_if_open(&mut app);
        open(&mut app, &project.0);
        let listed = list(&app);
        assert_eq!(listed.is_none(), damaged);
        let state = app.update(|wb, window, cx| wb.app_state(0.0, window, cx));
        let state = state.to_string().to_lowercase();
        let temp = testkit::temp_folder().to_string_lossy().to_lowercase();
        for path in [temp.replace('\\', r"\\"), temp] {
            assert!(!state.contains(&path), "{state}");
        }
        for project in listed.iter().flat_map(Index::projects) {
            assert!(!state.contains(project.id().as_str()), "{state}");
            assert!(!state.contains(project.folder().chain()), "{state}");
        }
    }
    assert_eq!(
        told(&app).len(),
        1,
        "the state that was read has the entry of the bell"
    );
}

fn close_if_open(app: &mut ViewTest<Workbench>) {
    if is_open(app) {
        close(app);
    }
}
