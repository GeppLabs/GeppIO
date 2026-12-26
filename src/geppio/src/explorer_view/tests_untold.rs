//! What nobody hears of: what only changes the tree, with no operation, and a folder that nobody
//! picked.
use geppio_core::apps::Experience;
use geppio_core::explorer::NodeKind;
use gpui::TestAppContext;

use super::opening::tests::file_of;
use super::tests_wait::project;
use crate::testkit::heard;

/// The first press of a folder lists it, which is an operation. Then it folds and unfolds.
#[gpui::test]
fn a_listed_folder_folds_and_tells_nobody(cx: &mut TestAppContext) {
    let (mut app, _profile, _project) = project(cx);
    // No document is drawn, so a frame tells the documents nothing either.
    app.update(|wb, _, _| wb.apps.experience = Experience::Workbench);
    let src = file_of(&app, "src");
    let pressed = [(); 3].map(|()| {
        heard::take();
        app.update(|wb, _, cx| wb.explorer_toggle(src, NodeKind::Directory, cx));
        app.settle();
        let unfolded = app.read(|wb, _| wb.explorer.session.is_expanded(src));
        (unfolded, heard::take().len())
    });
    assert_eq!(pressed, [(true, 5), (false, 0), (true, 0)]);
}

#[gpui::test]
fn a_canceled_picker_tells_nobody(cx: &mut TestAppContext) {
    let (mut app, _profile, _project) = project(cx);
    app.update(|wb, _, cx| {
        wb.apps.experience = Experience::Workbench;
        wb.automation.hooks.project = None;
        wb.open_project_folder(cx);
    });
    assert!(app.read(|wb, _| wb.explorer.busy));
    heard::take();
    app.cx().simulate_path_prompt_response(|_| None);
    app.settle();
    let open = app.read(|wb, _| (wb.explorer.busy, wb.project.folder().is_some()));
    assert_eq!((open, heard::take()), ((false, true), Vec::new()));
}
