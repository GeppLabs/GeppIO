//! The window's keys in a test window: the interface scale's steps and bounds, Ctrl+= and
//! Ctrl+W, which closes the current tab and never the window.
use std::time::Duration;

use geppio_app_core::questions::test_dialogs;
use geppio_core::document::dialogs;
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use crate::app_host::SWITCH_DEFER_MS;
use crate::workbench::Workbench;

/// The stored percentage and the scale the interface is drawn at.
fn zoom(app: &ViewTest<Workbench>) -> (u32, f32) {
    app.read(|wb, cx| (wb.prefs.zoom, geppui::appearance(cx).zoom))
}

fn assert_zoom(app: &ViewTest<Workbench>, percent: u32, scale: f32) {
    let (stored, drawn) = zoom(app);
    assert_eq!(stored, percent);
    assert!(
        (drawn - scale).abs() < 1e-5,
        "drawn at {drawn}, expected {scale}"
    );
}

#[gpui::test]
fn the_zoom_keys_step_by_ten_percent_from_fifty_to_three_hundred(cx: &mut TestAppContext) {
    let mut app = crate::testkit::open(cx);
    assert_zoom(&app, 100, 1.0);
    // Ctrl+= zooms in, as Ctrl+Plus (Ctrl+Shift+=) does.
    app.press("ctrl-=");
    assert_zoom(&app, 110, 1.1);
    app.press("ctrl-shift-=");
    assert_zoom(&app, 120, 1.2);
    app.press("ctrl--");
    assert_zoom(&app, 110, 1.1);
    app.press("ctrl-0");
    assert_zoom(&app, 100, 1.0);
    // Other modifiers are not zoom keys.
    app.press("ctrl-alt-= ctrl-shift-- alt-0");
    assert_zoom(&app, 100, 1.0);
    // The bounds hold.
    app.press(&["ctrl--"; 6].join(" "));
    assert_zoom(&app, 50, 0.5);
    app.press(&["ctrl-="; 26].join(" "));
    assert_zoom(&app, 300, 3.0);
    app.press("ctrl-0");
    assert_zoom(&app, 100, 1.0);
}

#[gpui::test]
fn the_comparison_zoom_multiplies_the_users_scale(cx: &mut TestAppContext) {
    let mut app = crate::testkit::open_with(
        cx,
        crate::options::Options {
            zoom: 1.25,
            ..crate::testkit::options()
        },
    );
    // The application starts drawn at the comparison zoom times the stored scale.
    app.update_appearance(|appearance| appearance.zoom = 1.25);
    app.press("ctrl-= ctrl-=");
    assert_zoom(&app, 120, 1.5);
}

/// GeppIO Code with its editor, no document open.
fn open_code(cx: &mut TestAppContext) -> ViewTest<Workbench> {
    let mut app = crate::testkit::open(cx);
    app.click("app-geppio-code");
    app.advance(Duration::from_millis(SWITCH_DEFER_MS));
    assert!(app.read(|wb, _| wb.code_active()));
    app
}

/// The open documents: each one's name and whether it changed.
fn tabs(app: &ViewTest<Workbench>) -> Vec<(String, bool)> {
    app.read(|wb, _| {
        wb.documents
            .registry
            .documents()
            .iter()
            .map(|d| (d.name.clone(), d.dirty()))
            .collect()
    })
}

/// The window is still open (an update reaches it) and no close began.
fn assert_window_open(app: &mut ViewTest<Workbench>) {
    let closing = app.update(|wb, _, _| wb.documents.closing);
    assert!(!closing, "a window close began");
}

#[gpui::test]
fn ctrl_w_closes_the_current_tab_and_never_the_window(cx: &mut TestAppContext) {
    let mut app = open_code(cx);
    // Without a tab it does nothing.
    app.press("ctrl-w");
    assert_window_open(&mut app);
    app.click("code-editor-new");
    app.click("code-editor-new");
    let opened = tabs(&app);
    assert_eq!(opened.len(), 2);
    // The current tab (the second document) closes, then the first.
    app.press("ctrl-w");
    assert_eq!(tabs(&app), opened[..1]);
    assert_window_open(&mut app);
    app.press("ctrl-w");
    assert_eq!(tabs(&app), []);
    app.press("ctrl-w");
    assert_window_open(&mut app);
    assert!(test_dialogs::asked().is_empty());
}

#[gpui::test]
fn ctrl_w_on_a_changed_tab_asks_as_its_close_button_does(cx: &mut TestAppContext) {
    let mut app = open_code(cx);
    app.click("code-editor-new");
    let id = app.read(|wb, _| wb.documents.current_id().expect("the new document"));
    app.click(&format!("editor-left-{}", id.0));
    app.type_text("draft");
    assert!(tabs(&app)[0].1, "the document changed");
    // The tab's close button asks; Cancelar keeps the tab and its change.
    test_dialogs::answer_with(None);
    app.click(&format!("document-tab-close-{}", id.0));
    assert_eq!(test_dialogs::asked(), [dialogs::UNSAVED_TITLE]);
    assert!(tabs(&app)[0].1);
    // Ctrl+W asks the same; Cancelar keeps it too.
    app.press("ctrl-w");
    assert_eq!(test_dialogs::asked(), [dialogs::UNSAVED_TITLE]);
    assert_eq!(tabs(&app).len(), 1);
    // Descartar closes the tab; the window stays.
    test_dialogs::answer_with(Some(dialogs::DISCARD));
    app.press("ctrl-w");
    assert_eq!(test_dialogs::asked(), [dialogs::UNSAVED_TITLE]);
    assert_eq!(tabs(&app), []);
    assert_window_open(&mut app);
}
