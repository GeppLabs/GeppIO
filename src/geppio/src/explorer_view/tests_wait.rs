//! Who waits for the grant while an operation of the Explorer has it, on the real disk. The
//! operation may leave another folder open.
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::opening::tests::{choose, folder, open, window, write};
use super::*;
use crate::testkit::Profile;

type App = ViewTest<Workbench>;

/// A window with a folder open, its data folder and the folder.
fn project(cx: &mut TestAppContext) -> (App, Profile, Profile) {
    let (profile, project) = (Profile::create(), folder());
    let mut app = window(cx, &profile);
    open(&mut app, &project.0);
    (app, profile, project)
}

/// What `starts` begins has the grant until [`ends`].
fn begins(app: &mut App, starts: impl FnOnce(&mut App)) {
    app.update(|wb, _, _| wb.explorer.listing.pause());
    starts(app);
    assert!(app.read(|wb, _| wb.project.is_lent()));
}

fn refresh(app: &mut App) {
    app.update(|wb, _, cx| wb.explorer_refresh(cx));
}

fn ends(app: &mut App) {
    app.update(|wb, _, _| wb.explorer.listing.resume());
    app.settle();
    assert!(!app.read(|wb, _| wb.project.is_lent()));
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
