//! Who waits for the grant while an operation of the Explorer has it, on the real disk: the
//! reports, a search, a file of a replacement and the list of Quick Open. The operation may leave
//! another folder open, or none: what waited says and writes nothing then of a folder that nobody
//! asked about. The terminal is in `tests_wait_terminal`.
use std::path::PathBuf;
use std::time::Duration;

use geppio_core::apps;
use geppio_core::explorer::DirectoryStore;
use geppio_core::search::Status;
use geppio_core::search::quick_open::{DEBOUNCE_MS, POLL_MS};
use geppio_core::search::replace::{Outcome, texts};
use geppui::testing::ViewTest;
use gpui::{Context, TestAppContext};

use super::opening::tests::{choose, folder, open, window, write};
use super::*;
use crate::host_fs::HostFs;
use crate::testkit::Profile;

pub(super) const MOMENT: Duration = Duration::from_millis(1);
/// How long a file of a replacement waits.
pub(super) const REPLACEMENT: Duration = Duration::from_secs(10);

pub(super) type App = ViewTest<Workbench>;

/// A window with a folder open, its data folder and the folder.
pub(super) fn project(cx: &mut TestAppContext) -> (App, Profile, Profile) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    open(&mut app, &project.0);
    (app, profile, project)
}

/// What `starts` begins has the grant until [`ends`].
pub(super) fn begins(app: &mut App, starts: impl FnOnce(&mut App)) {
    app.update(|wb, _, _| wb.explorer.listing.pause());
    starts(app);
    assert!(app.read(|wb, _| wb.project.is_lent()));
}

pub(super) fn refresh(app: &mut App) {
    app.update(|wb, _, cx| wb.explorer_refresh(cx));
}

pub(super) fn ends(app: &mut App) {
    app.update(|wb, _, _| wb.explorer.listing.resume());
    app.settle();
    assert!(!app.read(|wb, _| wb.project.is_lent()));
}

/// An operation ends with the grant `away`, and the parts of the window hear of it.
pub(super) fn gives_back(wb: &mut Workbench, away: DirectoryStore, cx: &mut Context<Workbench>) {
    let told = wb.project.give_back(away, None, false);
    wb.project_told(told, cx);
}

/// The grant comes back and leaves again before who was woken looks.
pub(super) fn leaves_again(app: &mut App, away: DirectoryStore) -> DirectoryStore {
    app.update(|wb, _, cx| {
        gives_back(wb, away, cx);
        wb.project.lend().expect("the grant was here")
    })
}

/// The grant is on `folder` from now on.
pub(super) fn opens(away: &mut DirectoryStore, folder: &Profile) {
    let path = folder.0.to_str().expect("a Unicode path");
    away.select(path, &mut HostFs).expect("the folder");
}

pub(super) fn open_folder(app: &App) -> Option<PathBuf> {
    app.read(|wb, _| Some(PathBuf::from(wb.project.folder()?.path)))
}

/// How an operation ends that does not leave the folder open that was.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// It opened another folder.
    Another,
    /// It opened the same one again, which may be another one at the same path by now.
    Again,
    Closed,
    /// Another operation took its place.
    Superseded,
    /// It changed nothing. The grant leaves again before who was woken looks, and comes back with
    /// the same folder opened again. The tree does not know, so only who waits can tell.
    LeftAgain,
}

const WAYS: [Way; 5] = [
    Way::Another,
    Way::Again,
    Way::Closed,
    Way::Superseded,
    Way::LeftAgain,
];

impl Way {
    /// An operation in the project `own` has the grant while `asks` runs, and ends in this way.
    fn ends(self, app: &mut App, [own, other]: [&Profile; 2], asks: impl FnOnce(&mut App)) {
        if self == Way::LeftAgain {
            let away = app.update(|wb, _, _| wb.project.lend());
            asks(app);
            let mut away = leaves_again(app, away.expect("the grant was here"));
            opens(&mut away, own);
            return app.update(|wb, _, cx| gives_back(wb, away, cx));
        }
        begins(app, |app| match self {
            Way::Another => choose(app, &other.0),
            Way::Again => choose(app, &own.0),
            Way::Closed => app.update(|wb, _, cx| wb.release_project(cx)),
            Way::Superseded | Way::LeftAgain => refresh(app),
        });
        asks(app);
        if self == Way::Superseded {
            app.update(|wb, _, _| wb.explorer.ticket += 1);
        }
        ends(app);
    }
}

// The reports.

/// The project in `folder` has one report, `id`.
fn reports(folder: &Profile, id: &str) {
    std::fs::create_dir(folder.0.join(".geppio")).expect("the folder of the reports");
    let one = format!(r#"{{"id": "{id}", "title": "{id}", "blocks": []}}"#);
    let file = r#"{"kind": "geppio-project-reports", "version": 1, "reports": "#;
    write(folder, ".geppio/tools.json", &format!("{file}[{one}]}}"));
}

/// Whether the reports are being read, and those that the window has.
fn has_reports(app: &App) -> (bool, Vec<String>) {
    app.read(|wb, _| {
        let session = &wb.tools.session;
        let reports = session.reports.iter().map(|report| report.id.clone());
        (session.reading, reports.collect())
    })
}

/// The person has the reports read again while an operation has the grant: they are read when it
/// ends, those of the folder that is open by then.
#[gpui::test]
fn the_reports_are_read_when_the_operation_ends(cx: &mut TestAppContext) {
    let other = folder();
    reports(&other, "other");
    for stays in [true, false] {
        let (mut app, _profile, project) = project(cx);
        // The folder had none when it opened.
        reports(&project, "own");
        begins(&mut app, |app| {
            if stays {
                refresh(app);
            } else {
                choose(app, &other.0);
            }
        });
        app.update(|wb, _, cx| wb.tools_refresh(cx));
        app.settle();
        assert_eq!(has_reports(&app), (true, Vec::new()));
        ends(&mut app);
        let found = if stays { "own" } else { "other" };
        assert_eq!(has_reports(&app), (false, vec![found.to_owned()]));
    }
}

// A search.

/// The person typed a search for "alpha", which the project has once.
fn types_a_search(app: &mut App) {
    app.click("code-activity-search");
    app.click("code-search-query");
    app.type_text("alpha");
}

/// How the search stands, and how many it found.
fn searched(app: &mut App) -> (Status, usize) {
    app.advance(Duration::from_millis(5));
    app.read(|wb, _| (wb.search.status, wb.search.matches.len()))
}

#[gpui::test]
fn a_search_runs_when_the_operation_ends(cx: &mut TestAppContext) {
    let (mut app, _profile, _project) = project(cx);
    types_a_search(&mut app);
    begins(&mut app, refresh);
    app.press("enter");
    assert_eq!(searched(&mut app), (Status::Starting, 0));
    ends(&mut app);
    assert_eq!(searched(&mut app), (Status::Complete, 1));
}

/// Of a folder that opened meanwhile it says nothing, although "alpha" is there too. It is told of
/// each operation, so it runs before the grant leaves again: that way is not for it.
#[gpui::test]
fn a_search_does_not_run_in_another_folder(cx: &mut TestAppContext) {
    let other = folder();
    for way in WAYS.into_iter().filter(|way| *way != Way::LeftAgain) {
        let (mut app, _profile, project) = project(cx);
        types_a_search(&mut app);
        way.ends(&mut app, [&project, &other], |app| app.press("enter"));
        assert_eq!(searched(&mut app), (Status::Idle, 0), "{way:?}");
    }
}

// A file of a replacement.

/// The replacement of the one "alpha" of the folder is ready to be confirmed.
pub(super) fn prepare(app: &mut App) {
    types_a_search(app);
    app.press("enter");
    app.advance(Duration::from_millis(5));
    app.click("code-search-replace");
    app.click("code-search-replacement");
    app.type_text("omega");
    app.click("code-search-include-0");
    app.update(|wb, _, cx| wb.replace_prepare(cx));
    app.settle();
    assert!(app.read(|wb, _| wb.search.review.preview.is_some()));
}

pub(super) fn text(project: &Profile) -> String {
    std::fs::read_to_string(project.0.join("notes.txt")).expect("the file")
}

pub(super) fn outcomes(app: &App) -> Vec<Outcome> {
    app.read(|wb, _| wb.search.review.outcomes.values().cloned().collect())
}

/// Whether the file is in flight: the documents wait for it.
fn in_flight(app: &App) -> bool {
    app.read(|wb, _| wb.documents.busy)
}

/// Confirms the replacement, whose file waits for nearly as long as it may.
fn confirms(app: &mut App) {
    app.update(|wb, _, cx| wb.replace_apply(cx));
    app.elapse(REPLACEMENT - MOMENT);
    assert!(in_flight(app));
}

/// Confirms it while the tree is read again.
fn replaces_during_a_refresh(app: &mut App) {
    prepare(app);
    begins(app, refresh);
    confirms(app);
}

#[gpui::test]
fn a_replacement_waits_for_an_explorer_operation(cx: &mut TestAppContext) {
    let (mut app, _profile, project) = project(cx);
    replaces_during_a_refresh(&mut app);
    assert_eq!(text(&project), "alpha\n");
    ends(&mut app);
    assert_eq!(text(&project), "omega\n");
    assert_eq!(outcomes(&app), [Outcome::Confirmed(None)]);
    assert!(!in_flight(&app));
}

#[gpui::test]
fn a_replacement_is_refused_when_the_operation_takes_too_long(cx: &mut TestAppContext) {
    let (mut app, _profile, project) = project(cx);
    replaces_during_a_refresh(&mut app);
    app.elapse(MOMENT);
    assert_eq!(outcomes(&app), [Outcome::Refused(texts::BUSY)]);
    assert!(!in_flight(&app));
    ends(&mut app);
    assert_eq!(text(&project), "alpha\n");
}

/// Nothing is written, neither in the folder that was open nor in the one that opened, which has a
/// file of the same name and text. A file that finds the same folder opened again is refused; the
/// other ways end the search, and the replacement with it.
#[gpui::test]
fn a_replacement_writes_nothing_in_another_folder(cx: &mut TestAppContext) {
    let other = folder();
    for way in WAYS {
        let (mut app, _profile, project) = project(cx);
        prepare(&mut app);
        way.ends(&mut app, [&project, &other], confirms);
        assert_eq!([&project, &other].map(text), ["alpha\n"; 2], "{way:?}");
        let expected = match way {
            Way::LeftAgain => vec![Outcome::Refused(texts::FILE_REFUSED)],
            _ => Vec::new(),
        };
        assert_eq!(outcomes(&app), expected, "{way:?}");
        assert!(!in_flight(&app), "{way:?}");
    }
}

/// Edit ends a file that waits, at once, and nothing is written.
#[gpui::test]
fn edit_ends_a_file_that_waits(cx: &mut TestAppContext) {
    let (mut app, _profile, project) = project(cx);
    replaces_during_a_refresh(&mut app);
    app.update(|wb, _, cx| {
        assert!(wb.select_experience(apps::WORKBENCH_ID, cx));
        wb.begin_edit(cx);
        assert!(wb.editing());
    });
    assert!(!in_flight(&app));
    ends(&mut app);
    assert_eq!(text(&project), "alpha\n");
}

// The list of Quick Open.

pub(super) const DEBOUNCE: Duration = Duration::from_millis(DEBOUNCE_MS);

/// How many files the dialog lists.
pub(super) fn listed(app: &mut App) -> usize {
    let shown = app.elements().into_iter();
    let rows = shown.filter(|shown| shown.id.starts_with("quick-open-row-"));
    rows.count()
}

/// Whether the dialog has an inventory of the project, and how many files show.
fn asked(app: &mut App) -> (bool, usize) {
    let inventory = app.read(|wb, _| wb.quick_open.inventory().is_some());
    (inventory, listed(app))
}

/// The open dialog has a text, and waits for its list for a long time.
fn asks(app: &mut App) {
    app.type_text("notes");
    app.advance(DEBOUNCE);
    app.elapse(Duration::from_secs(60));
    assert_eq!(asked(app), (false, 0));
}

#[gpui::test]
fn quick_open_lists_when_the_operation_ends(cx: &mut TestAppContext) {
    let (mut app, _profile, _project) = project(cx);
    app.click("code-quick-open");
    begins(&mut app, refresh);
    asks(&mut app);
    ends(&mut app);
    // The walk may end after the first answer.
    app.advance(Duration::from_millis(POLL_MS));
    assert_eq!(asked(&mut app), (true, 1));
}

/// The person closed the dialog: nothing is walked for it.
#[gpui::test]
fn a_dialog_that_closed_asks_nothing(cx: &mut TestAppContext) {
    let (mut app, _profile, _project) = project(cx);
    app.click("code-quick-open");
    begins(&mut app, refresh);
    asks(&mut app);
    app.press("escape");
    ends(&mut app);
    assert!(!app.read(|wb, _| wb.quick_open.visible));
    assert_eq!(asked(&mut app), (false, 0));
}

/// Nothing of another folder is walked. The dialog closes when it is told of the folder.
#[gpui::test]
fn quick_open_lists_nothing_of_another_folder(cx: &mut TestAppContext) {
    let other = folder();
    for way in WAYS {
        let (mut app, _profile, project) = project(cx);
        app.click("code-quick-open");
        way.ends(&mut app, [&project, &other], asks);
        let visible = app.read(|wb, _| wb.quick_open.visible);
        assert_eq!(visible, way == Way::LeftAgain, "{way:?}");
        assert_eq!(asked(&mut app), (false, 0), "{way:?}");
    }
}

/// An operation that wrote closes the dialog, which would list what was there before.
#[gpui::test]
fn a_written_file_closes_the_dialog(cx: &mut TestAppContext) {
    for writes in [false, true] {
        let (mut app, _profile, _project) = project(cx);
        app.click("code-quick-open");
        app.update(|wb, _, cx| {
            let away = wb.project.lend().expect("the grant was here");
            let written = writes.then(|| vec!["notes.txt".to_owned()]);
            let told = wb.project.give_back(away, written, false);
            wb.project_told(told, cx);
        });
        let visible = app.read(|wb, _| wb.quick_open.visible);
        assert_eq!(visible, !writes);
    }
}
