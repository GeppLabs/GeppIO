//! The window "Projects" of the application, over folders of the real disk: what a row and its menu
//! say, that a person is asked before anything is given and never before it is taken away, and what
//! they are told when it does not work. The decisions themselves are in `projects_fs/tests/`.

use std::path::Path;
use std::time::Duration;

use geppio_app_core::questions::test_dialogs;
use geppio_core::projects::{Chosen, Index, PluginInstallation};
use geppio_i18n::TextArg;
use geppui::automation::Shown as Element;
use geppui::testing::ViewTest;
use gpui::{TestAppContext, px};

use super::*;
use crate::i18n;
use crate::options::Options;
use crate::projects_fs::FILE;
use crate::testkit::{self, Profile};

/// The wait of the answer that allows something.
const WAIT: Duration = Duration::from_secs(1);
const ROW: &str = "projects-list-row-0";
const RESTRICTED: &str = r#""trust":"restricted""#;
const TRUSTED: &str = r#""trust":"trusted""#;

fn window(cx: &mut TestAppContext, profile: &Profile) -> ViewTest<Workbench> {
    let options = Options {
        profile: Some(testkit::real_profile(&profile.0)),
        ..testkit::options()
    };
    let mut app = testkit::open_with(cx, options);
    app.activate();
    app.click("app-geppio-code");
    app
}

/// The person opens the folder at `path`, and closes it again.
fn visits(app: &mut ViewTest<Workbench>, path: &Path) {
    opens(app, path);
    app.update(|wb, _, cx| wb.release_project(cx));
}

fn opens(app: &mut ViewTest<Workbench>, path: &Path) {
    app.update(|wb, _, cx| {
        wb.automation.hooks.project = Some(path.to_owned());
        wb.open_project_folder(cx);
    });
    assert!(app.read(|wb, _| wb.explorer.session().root().is_some()));
}

/// "Manage projects…" of the project's menu.
fn manages(app: &mut ViewTest<Workbench>) {
    app.click("project-chip");
    app.click("project-manage");
    assert!(app.exists("projects") && !app.exists("project-manage"));
}

/// A window that shows the one project of its list, whose folder is not open, after `edits` had the
/// text of the file.
fn listing(
    cx: &mut TestAppContext,
    profile: &Profile,
    project: &Profile,
    edits: impl FnOnce(String) -> String,
) -> ViewTest<Workbench> {
    let mut app = window(cx, profile);
    visits(&mut app, &project.0);
    let list = edits(text(profile));
    std::fs::write(profile.0.join(FILE), list).expect("the list's file");
    manages(&mut app);
    app
}

fn text(profile: &Profile) -> String {
    std::fs::read_to_string(profile.0.join(FILE)).expect("the list's file")
}

/// The one project of the list's file.
fn saved(profile: &Profile) -> geppio_core::projects::Project {
    let index = Index::read(text(profile).as_bytes()).expect("a list");
    assert_eq!(index.projects().len(), 1);
    index.projects()[0].clone()
}

/// The file says that the person trusts the project.
fn trusted(list: String) -> String {
    assert!(list.contains(RESTRICTED));
    list.replace(RESTRICTED, TRUSTED)
}

/// The file says that the person trusts the project, and that every plugin sees it.
fn trusted_and_seen(list: String) -> String {
    let core = r#""visibility":"core""#;
    assert!(list.contains(core), "{list}");
    trusted(list).replace(core, r#""visibility":"all""#)
}

fn element(app: &mut ViewTest<Workbench>, id: &str) -> Element {
    assert!(app.exists(id), "`{id}` is on screen");
    let shown = app.elements().into_iter().find(|shown| shown.id == id);
    shown.expect("it is on screen")
}

/// What the row says below the project's name and path.
fn says(app: &mut ViewTest<Workbench>) -> Vec<String> {
    let said = element(app, ROW)
        .description
        .expect("a row says more than its name");
    said.lines().skip(1).map(str::to_owned).collect()
}

fn texts(messages: &[Msg]) -> Vec<String> {
    messages
        .iter()
        .map(|msg| i18n::t(*msg).to_string())
        .collect()
}

/// The items of the row's menu, which opens.
fn menu(app: &mut ViewTest<Workbench>) -> Vec<&'static str> {
    app.click(ROW);
    let all = [
        "projects-trust",
        "projects-who",
        "projects-stop-trusting",
        "projects-stop-sharing",
        "projects-remove",
    ];
    all.into_iter().filter(|id| app.exists(id)).collect()
}

fn chooses(app: &mut ViewTest<Workbench>, item: &str) {
    menu(app);
    app.click(item);
    assert!(!app.exists("projects-menu"));
}

/// What stands above the list.
fn note(app: &ViewTest<Workbench>) -> Option<Msg> {
    app.read(|wb, cx| wb.panels.projects.as_ref()?.read(cx).note)
}

fn asking(app: &ViewTest<Workbench>) -> bool {
    app.read(|_, cx| protected::is_asking(cx))
}

/// Whether the keyboard is in the window, on one of its controls or on the window itself.
fn has_keyboard(app: &mut ViewTest<Workbench>) -> bool {
    app.update(|_, window, cx| {
        let on = window.focused(cx);
        on.is_some_and(|on| !geppui::layers::behind_exclusive(&on, window, cx))
    })
}

/// Whether the keyboard is on the list.
fn is_on_the_list(app: &mut ViewTest<Workbench>) -> bool {
    app.update(|wb, window, cx| {
        let view = wb.panels.projects.as_ref();
        view.is_some_and(|view| view.read(cx).focus.is_focused(window))
    })
}

/// Whether the list's file may be replaced.
fn writable(profile: &Profile, writable: bool) {
    let file = profile.0.join(FILE);
    let mut permissions = std::fs::metadata(&file)
        .expect("the list's file")
        .permissions();
    permissions.set_readonly(!writable);
    std::fs::set_permissions(&file, permissions).expect("the file's attribute");
}

/// What the bell has.
fn told(app: &ViewTest<Workbench>) -> Vec<TextArg> {
    let items = app.read(|wb, _| wb.panels.notifications.items().to_vec());
    items.into_iter().map(|item| item.message).collect()
}

/// With no folder open too. It takes the keyboard, and gives it back as it closes.
#[gpui::test]
fn the_project_s_menu_opens_the_window_and_gets_the_keyboard_back(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let mut app = window(cx, &profile);
    let app = &mut app;
    manages(app);
    assert!(app.exists("projects-none"));
    let inside = app
        .focused_control()
        .expect("something of the window has it");
    assert!(inside.starts_with("projects"), "{inside}");
    app.press("escape");
    assert!(!app.exists("projects"));
    assert!(app.read(|wb, _| wb.panels.projects.is_none()));
    assert!(app.update(|wb, window, _| wb.triggers.project.is_focused(window)));
}

/// The project that a window has open says why it does not leave the list.
#[gpui::test]
fn a_row_says_what_is_decided_about_its_project(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = window(cx, &profile);
    let app = &mut app;
    opens(app, &project.0);
    manages(app);
    let row = element(app, ROW);
    let path = project.0.to_str().expect("a Unicode path");
    let name = project.0.file_name().and_then(|name| name.to_str());
    assert_eq!(row.name.as_deref(), name);
    let description = row.description.expect("the path, and what is decided");
    assert_eq!(description.lines().next(), Some(&*own_path(path)));
    let nothing = texts(&[Msg::ProjectsRestricted, Msg::ProjectsSeenByNobody]);
    assert_eq!(says(app), nothing);
    assert_eq!(menu(app), ["projects-trust", "projects-remove"]);
    let shown = element(app, "projects-remove");
    assert!(shown.states.contains(&"disabled"), "{:?}", shown.states);
    app.click("projects-remove");
    assert_eq!(says(app), nothing, "it is still there");
}

/// The keyboard alone: from the project's menu to the question, which Escape ends.
#[gpui::test]
fn trust_is_given_by_the_question_and_after_its_second(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = listing(cx, &profile, &project, |list| list);
    let app = &mut app;
    assert!(is_on_the_list(app));
    app.press("escape");
    app.press("enter");
    for _ in 0..8 {
        if app.focused_control().as_deref() != Some("project-manage") {
            app.press("down");
        }
    }
    assert_eq!(app.focused_control().as_deref(), Some("project-manage"));
    // The window, the menu of the row that it marks, and the first item.
    for _ in 0..3 {
        app.press("enter");
    }
    assert!(asking(app) && app.exists("asks-trust-1"));
    let nothing = texts(&[Msg::ProjectsRestricted, Msg::ProjectsSeenByNobody]);
    app.press("escape");
    assert!(!asking(app) && says(app) == nothing);
    assert!(is_on_the_list(app));

    chooses(app, "projects-trust");
    app.click("asks-trust-2-accept");
    assert!(asking(app), "its second is not over");
    app.advance(WAIT);
    app.click("asks-trust-2-accept");
    assert!(!asking(app));
    assert_eq!(
        says(app),
        texts(&[Msg::ProjectsTrusted, Msg::ProjectsSeenByNobody])
    );
    assert_eq!(note(app), None);
    assert!(text(&profile).contains(TRUSTED));
    assert_eq!(
        menu(app),
        ["projects-who", "projects-stop-trusting", "projects-remove"]
    );
}

/// Who sees a trusted project is asked too, also when the answer lets fewer see it.
#[gpui::test]
fn who_sees_a_project_is_chosen_in_the_question(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = listing(cx, &profile, &project, trusted_and_seen);
    let app = &mut app;
    assert_eq!(
        says(app),
        texts(&[Msg::ProjectsTrusted, Msg::ProjectsSeenByAll])
    );
    let one = PluginInstallation::new("local", "test.plugin", &"1".repeat(32));
    let one = one.expect("the three have their form");
    let choosable = Choosable {
        installation: one.clone(),
        name: "Plugin".into(),
    };
    app.update(|wb, _, cx| {
        let view = wb.panels.projects.as_ref().expect("the window");
        view.update(cx, |view, _| {
            view.to_choose = Rc::new(move |_| vec![choosable.clone()]);
        });
    });
    chooses(app, "projects-who");
    assert!(app.exists("asks-who-1") && !app.exists("asks-trust-1"));
    app.click("asks-sees-chosen");
    app.click("asks-plugin-0");
    app.advance(WAIT);
    app.click("asks-who-1-accept");
    let who = i18n::f(Msg::ProjectsSeenByOne, &["1"]).to_string();
    let trusted = i18n::t(Msg::ProjectsTrusted).to_string();
    assert_eq!(says(app), [trusted, who]);
    let only = Chosen::new(vec![one]).expect("one plugin");
    assert_eq!(*saved(&profile).visibility(), Visibility::Chosen(only));
}

/// Each of the three counts at once, and nobody is asked.
#[gpui::test]
fn what_is_taken_away_is_not_asked(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = listing(cx, &profile, &project, trusted_and_seen);
    let app = &mut app;
    chooses(app, "projects-stop-sharing");
    assert_eq!(
        says(app),
        texts(&[Msg::ProjectsTrusted, Msg::ProjectsSeenByNobody])
    );
    assert_eq!(*saved(&profile).visibility(), Visibility::Core);
    chooses(app, "projects-stop-trusting");
    let nothing = texts(&[Msg::ProjectsRestricted, Msg::ProjectsSeenByNobody]);
    assert_eq!(says(app), nothing);
    assert!(!text(&profile).contains(TRUSTED));
    chooses(app, "projects-remove");
    assert!(app.exists("projects-none") && !app.exists(ROW));
    assert!(!asking(app) && note(app).is_none());
    let list = Index::read(text(&profile).as_bytes()).expect("a list");
    assert!(list.projects().is_empty() && project.0.is_dir());
    assert!(has_keyboard(app), "though the list is gone that had it");
}

/// The row says that it is not saved, and the bell too: the window may be closed before it is.
#[gpui::test]
fn stop_sharing_counts_also_when_it_is_not_saved_and_the_row_says_so(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = listing(cx, &profile, &project, trusted_and_seen);
    let app = &mut app;
    writable(&profile, false);
    chooses(app, "projects-stop-sharing");
    let taken = [Msg::ProjectsTrusted, Msg::ProjectsSeenByNobody];
    let unsaved = [taken[0], taken[1], Msg::ProjectsChangeNotSaved];
    assert_eq!(says(app), texts(&unsaved));
    assert!(app.exists("projects-unsaved-0"));
    assert_eq!(note(app), Some(Msg::ProjectsChangeNotSaved));
    assert_eq!(told(app), [Msg::ProjectsRestrictionNotSaved.into()]);
    assert_eq!(*saved(&profile).visibility(), Visibility::All);
    // The window tries again as it opens.
    app.press("escape");
    writable(&profile, true);
    manages(app);
    assert_eq!(says(app), texts(&taken));
    assert_eq!(*saved(&profile).visibility(), Visibility::Core);
}

/// An answer that is not saved allows nothing, and the window says so.
#[gpui::test]
fn an_answer_that_is_not_saved_allows_nothing(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = listing(cx, &profile, &project, |list| list);
    let app = &mut app;
    chooses(app, "projects-trust");
    writable(&profile, false);
    app.advance(WAIT);
    app.click("asks-trust-1-accept");
    assert_eq!(note(app), Some(Msg::ProjectsAnswerNotSaved));
    assert_eq!(says(app)[0], &*i18n::t(Msg::ProjectsRestricted));
    writable(&profile, true);
    // The message is as wide as a marked row.
    let shown = app.elements().into_iter().map(|one| one.id);
    let mut notes = shown.filter(|id| id.starts_with("projects-note-"));
    let band = notes.next().expect("the message");
    let (band, row) = (app.bounds(&band), app.bounds(ROW));
    assert_eq!(band.left(), row.left() + px(SIDE));
    assert_eq!(band.right(), row.right());
    assert!(band.bottom() < row.top());
}

/// Nobody is asked about a folder that is not there or that is another one, and an answer about a
/// folder that was replaced meanwhile gives nothing to the one in its place.
#[gpui::test]
fn only_the_folder_of_the_list_is_asked_about_and_trusted(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = listing(cx, &profile, &project, |list| list);
    let app = &mut app;
    let mut aside = project.0.clone().into_os_string();
    aside.push("-aside");
    let aside = Profile(aside.into());
    let moves = |from: &Profile, to: &Profile| {
        std::fs::rename(&from.0, &to.0).expect("a folder with another name");
    };
    moves(&project, &aside);
    chooses(app, "projects-trust");
    assert_eq!(
        (asking(app), note(app)),
        (false, Some(Msg::ProjectsUnreachable))
    );
    std::fs::create_dir(&project.0).expect("another folder in its place");
    chooses(app, "projects-trust");
    assert_eq!(
        (asking(app), note(app)),
        (false, Some(Msg::ProjectsOtherFolder))
    );
    std::fs::remove_dir(&project.0).expect("it goes");
    moves(&aside, &project);

    chooses(app, "projects-trust");
    assert_eq!((asking(app), note(app)), (true, None));
    // The question holds the folder, which can be given another name all the same.
    moves(&project, &aside);
    std::fs::create_dir(&project.0).expect("another folder in its place");
    app.advance(WAIT);
    app.click("asks-trust-1-accept");
    assert_eq!(
        (asking(app), note(app)),
        (false, Some(Msg::ProjectsChanged))
    );
    assert_eq!(says(app)[0], &*i18n::t(Msg::ProjectsRestricted));
    assert!(!text(&profile).contains(TRUSTED));
}

/// The damaged file is kept beside the new list, which has a file once there is something in it.
#[gpui::test]
fn a_damaged_list_is_kept_and_another_one_begins(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    std::fs::write(profile.0.join(FILE), "damaged").expect("the list's file");
    let mut app = window(cx, &profile);
    let app = &mut app;
    manages(app);
    assert!(!app.exists("projects-none") && note(app).is_none());
    app.click("projects-start-again");
    assert!(app.exists("projects-none") && note(app).is_none());
    assert!(has_keyboard(app), "though the button is gone that had it");
    assert!(!profile.0.join(FILE).exists());
    let files = std::fs::read_dir(&profile.0).expect("the data folder");
    let names = files.map(|entry| entry.expect("a file").file_name().into_string());
    let kept = names.map(|name| name.expect("a Unicode name"));
    let kept = kept.filter(|name| name.starts_with("projects.unrecognized-"));
    let kept: Vec<String> = kept.collect();
    let [kept] = &kept[..] else {
        panic!("one file was kept: {kept:?}");
    };
    let damaged = std::fs::read(profile.0.join(kept)).expect("the old file");
    assert_eq!(damaged, b"damaged");
    opens(app, &project.0);
    assert!(text(&profile).contains(RESTRICTED));
    assert!(app.exists(ROW));
}

/// A folder that is open since before the new list is in it, and does not leave it.
#[gpui::test]
fn a_new_list_has_the_folder_that_is_open(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    std::fs::write(profile.0.join(FILE), "damaged").expect("the list's file");
    let mut app = window(cx, &profile);
    let app = &mut app;
    opens(app, &project.0);
    let id = |app: &ViewTest<Workbench>| app.read(|wb, _| wb.project.id().cloned());
    assert_eq!(id(app), None);
    manages(app);
    app.click("projects-start-again");
    assert_eq!(id(app).as_ref(), Some(saved(&profile).id()));
    assert_eq!(menu(app), ["projects-trust", "projects-remove"]);
    let remove = element(app, "projects-remove");
    assert!(remove.states.contains(&"disabled"), "{:?}", remove.states);
}

/// Another program has the file at each reading: the window says so, and it is no damaged list.
#[gpui::test]
fn a_list_that_cannot_be_read_now_is_said(cx: &mut TestAppContext) {
    use std::os::windows::fs::OpenOptionsExt;
    let profile = Profile::create();
    let list = profile.0.join(FILE);
    std::fs::write(&list, Index::default().serialize().expect("a list")).expect("the list's file");
    let mut app = window(cx, &profile);
    let app = &mut app;
    // Shared with nobody.
    let taken = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&list);
    let taken = taken.expect("the file of the test");
    manages(app);
    assert_eq!(note(app), Some(Msg::ProjectsNotRead));
    assert!(!app.exists("projects-start-again") && !app.exists("projects-none"));
    drop(taken);
    app.press("escape");
    manages(app);
    assert!(note(app).is_none() && app.exists("projects-none"));
}

/// What the window knew of the list shows, under words that say so; and they go once it was read.
#[gpui::test]
fn that_the_list_cannot_be_read_now_is_said_over_its_rows_too(cx: &mut TestAppContext) {
    use std::os::windows::fs::OpenOptionsExt;
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = listing(cx, &profile, &project, trusted_and_seen);
    let app = &mut app;
    let shown = says(app);
    assert_eq!(note(app), None);
    app.press("escape");
    let taken = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(profile.0.join(FILE));
    let taken = taken.expect("the file of the test");
    manages(app);
    assert_eq!(note(app), Some(Msg::ProjectsNotReadAgain));
    assert_eq!(says(app), shown);
    let elements = app.elements().into_iter().map(|one| one.id);
    let mut notes = elements.filter(|id| id.starts_with("projects-note-"));
    let words = notes.next().expect("the message");
    assert!(app.bounds(&words).bottom() < app.bounds(ROW).top());
    drop(taken);
    // A folder is registered while the window is open.
    opens(app, &project.0);
    assert_eq!((note(app), says(app)), (None, shown));
}

/// The menu is of the row as it was: it closes when it would have another item, and stays otherwise.
#[gpui::test]
fn a_menu_closes_when_its_row_changes_or_goes(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = listing(cx, &profile, &project, trusted_and_seen);
    let app = &mut app;
    // Something else in the application, or another running copy, does it.
    let elsewhere = |app: &mut ViewTest<Workbench>, what: Option<Taking>| {
        app.update(|wb, _, cx| {
            let projects = wb.explorer.projects().clone();
            let Listed::Projects(rows) = projects.listed() else {
                panic!("there is a list");
            };
            if let Some(what) = what {
                assert_eq!(projects.takes(&rows[0].id, what), Ok(()));
            }
            wb.projects_changed(true, cx);
        });
    };
    for (what, left) in [
        (
            Taking::Sharing,
            vec!["projects-who", "projects-stop-trusting"],
        ),
        (Taking::Trust, vec!["projects-trust"]),
        (Taking::Place, vec![]),
    ] {
        let items = menu(app);
        assert!(items.len() > left.len() + 1, "{what:?}: {items:?}");
        elsewhere(app, None);
        assert!(app.exists("projects-menu"), "{what:?}: nothing changed");
        elsewhere(app, Some(what));
        assert!(!app.exists("projects-menu"), "{what:?}");
        assert!(has_keyboard(app), "{what:?}");
        if left.is_empty() {
            assert!(app.exists("projects-none"));
        } else {
            assert!(is_on_the_list(app), "{what:?}");
            assert_eq!(menu(app), [&left[..], &["projects-remove"]].concat());
            app.press("escape");
        }
    }
}

/// Who came by the keyboard stays where they were.
#[gpui::test]
fn a_menu_that_closes_by_itself_leaves_the_keyboard_on_its_row(cx: &mut TestAppContext) {
    let (profile, one) = (Profile::create(), Profile::create());
    let other = Profile::create();
    let mut app = window(cx, &profile);
    let app = &mut app;
    visits(app, &one.0);
    visits(app, &other.0);
    std::fs::write(profile.0.join(FILE), trusted(text(&profile))).expect("the list's file");
    manages(app);
    let cursor = |app: &ViewTest<Workbench>| {
        let view = |wb: &Workbench| wb.panels.projects.clone().expect("the window");
        app.read(|wb, cx| view(wb).read(cx).list.cursor())
    };
    for _ in 0..3 {
        if cursor(app).map(|(_, index)| index) != Some(1) {
            app.press("down");
        }
    }
    let second = cursor(app).expect("the keyboard is on a row");
    assert_eq!(second.1, 1);
    app.press("enter");
    assert!(app.exists("projects-stop-trusting"));
    app.update(|wb, _, cx| {
        let view = wb.projects_dialog().expect("the window");
        let id = view.read(cx).keys[1].clone();
        let projects = wb.explorer.projects().clone();
        assert_eq!(projects.takes(&id, Taking::Trust), Ok(()));
        wb.projects_changed(true, cx);
    });
    assert!(!app.exists("projects-menu") && is_on_the_list(app));
    assert_eq!(cursor(app), Some(second));
}

/// The person closes "Projects" before the file could be written, which nothing in it can say any
/// more.
#[gpui::test]
fn what_is_not_saved_is_in_the_bell_also_when_the_window_closed_before(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = listing(cx, &profile, &project, trusted_and_seen);
    let app = &mut app;
    writable(&profile, false);
    app.update(|wb, window, cx| {
        let view = wb.projects_dialog().expect("the window");
        view.update(cx, |view, cx| {
            view.takes(view.keys[0].clone(), Taking::Sharing, cx);
        });
        wb.set_menu(None, None, Some(window), cx);
    });
    assert!(app.read(|wb, _| wb.panels.projects.is_none()));
    assert_eq!(told(app), [Msg::ProjectsRestrictionNotSaved.into()]);
    writable(&profile, true);
}

/// The person takes the trust back and closes GeppIO at once.
fn stops_trusting_and_closes(app: &mut ViewTest<Workbench>) {
    test_dialogs::asked();
    let view = app.view().clone();
    let cx = app.cx();
    cx.update(|window, cx| {
        view.update(cx, |wb, cx| {
            let projects = wb.projects_dialog().expect("the window");
            projects.update(cx, |view, cx| {
                view.takes(view.keys[0].clone(), Taking::Trust, cx);
            });
            assert!(wb.explorer.projects().writing(), "the close waits for it");
            assert!(!wb.close_requested(window, cx), "it is not in the file yet");
        });
    });
    // No frame is drawn of a window that is gone.
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
}

/// The window goes once the file has it, and the next start does not trust.
#[gpui::test]
fn a_trust_that_is_taken_back_as_geppio_closes_does_not_come_back(
    cx: &mut TestAppContext,
    later: &mut TestAppContext,
) {
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = listing(cx, &profile, &project, trusted_and_seen);
    stops_trusting_and_closes(&mut app);
    assert_eq!(test_dialogs::asked(), []);
    let mut next = window(later, &profile);
    manages(&mut next);
    let left = texts(&[Msg::ProjectsRestricted, Msg::ProjectsSeenByAll]);
    assert_eq!(says(&mut next), left);
}

/// Nothing in the window can say it any more, so it is said before that goes.
#[gpui::test]
fn a_trust_that_could_not_be_taken_back_as_geppio_closes_is_said(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = listing(cx, &profile, &project, trusted_and_seen);
    writable(&profile, false);
    stops_trusting_and_closes(&mut app);
    assert_eq!(test_dialogs::asked(), [Msg::ProjectsTitle]);
    writable(&profile, true);
}

/// Also when that was before, with nothing more to be written.
#[gpui::test]
fn what_could_not_be_saved_before_is_said_as_geppio_closes(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = listing(cx, &profile, &project, trusted_and_seen);
    writable(&profile, false);
    chooses(&mut app, "projects-stop-sharing");
    assert_eq!(note(&app), Some(Msg::ProjectsChangeNotSaved));
    test_dialogs::asked();
    let view = app.view().clone();
    let cx = app.cx();
    cx.update(|window, cx| {
        view.update(cx, |wb, cx| {
            assert!(!wb.explorer.projects().writing());
            assert!(!wb.close_requested(window, cx), "it is said first");
        });
    });
    cx.run_until_parked();
    assert_eq!(test_dialogs::asked(), [Msg::ProjectsTitle]);
    assert!(cx.windows().is_empty());
    writable(&profile, true);
}

/// The file gets nothing of it: a drive without an answer keeps no window open.
#[gpui::test]
fn a_close_does_not_wait_for_a_folder_that_is_looked_at_for_a_question(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = listing(cx, &profile, &project, trusted_and_seen);
    app.update(|wb, window, cx| {
        let view = wb.projects_dialog().expect("the window");
        view.update(cx, |view, cx| view.asks(view.keys[0].clone(), window, cx));
        assert!(wb.writing(), "a case waits for it");
        assert!(!wb.explorer.projects().writing());
    });
    assert!(asking(&app));
}

/// The folder that a window registers while this one is open comes to its list.
#[gpui::test]
fn a_folder_that_is_registered_later_shows(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    let mut app = window(cx, &profile);
    let app = &mut app;
    manages(app);
    assert!(app.exists("projects-none"));
    opens(app, &project.0);
    assert!(app.exists(ROW));
}

/// In the smallest window, with a path of many folders: the row and its menu stay inside.
#[gpui::test]
fn it_fits_the_smallest_window(cx: &mut TestAppContext) {
    let (profile, project) = (Profile::create(), Profile::create());
    let deep = project
        .0
        .join("a-folder-with-a-long-name")
        .join("another-folder-with-a-long-name");
    std::fs::create_dir_all(&deep).expect("folders of the test");
    let mut app = window(cx, &profile);
    let app = &mut app;
    visits(app, &deep);
    app.cx()
        .simulate_resize(gpui::size(gpui::px(500.0), gpui::px(360.0)));
    app.settle();
    manages(app);
    app.click(ROW);
    let all = app.bounds("workbench");
    for id in ["projects", ROW, "projects-menu", "projects-remove-note"] {
        let place = app.bounds(id);
        assert_eq!(place.intersect(&all), place, "{id}");
    }
}
