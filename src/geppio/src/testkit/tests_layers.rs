//! What GeppIO draws above everything in its window while something is dragged, and where Tab goes
//! with one of its dialogs open: the window's layers, by their ids.
use std::time::Duration;

use gpui::{Modifiers, MouseButton, Pixels, Point, TestAppContext, point, px};

use geppio_app_core::toasts::TOAST_MS;
use geppio_core::workbench::model::UserBar;
use geppui::testing::ViewTest;

use crate::panels::Menu;
use crate::workbench::Workbench;

/// The ids of the open layers, from back to front.
fn layers(app: &mut ViewTest<Workbench>) -> Vec<String> {
    let open = app.layers().into_iter();
    open.map(|(id, _)| id.to_string()).collect()
}

/// Presses the primary button at the centre of `id` and keeps it down. Gives the place.
pub(super) fn hold(app: &mut ViewTest<Workbench>, id: &str) -> Point<Pixels> {
    let at = app.bounds(id).center();
    app.hover(id);
    let press = Modifiers::none();
    app.cx().simulate_mouse_down(at, MouseButton::Left, press);
    app.settle();
    at
}

/// Waits until `id` stays where it is: a panel finds its place in some frames, as it opens and as
/// what it holds changes.
pub(super) fn still(app: &mut ViewTest<Workbench>, id: &str) {
    let mut at = app.bounds(id);
    for _ in 0..20 {
        app.advance(Duration::from_millis(100));
        let now = app.bounds(id);
        if std::mem::replace(&mut at, now) == now {
            return;
        }
    }
    panic!("`{id}` does not come to rest: {at:?}");
}

/// Moves the pointer to `at` with the primary button down.
pub(super) fn drag_to(app: &mut ViewTest<Workbench>, at: Point<Pixels>) {
    let held = Some(MouseButton::Left);
    app.cx().simulate_mouse_move(at, held, Modifiers::none());
    app.settle();
}

pub(super) fn release(app: &mut ViewTest<Workbench>, at: Point<Pixels>) {
    let none = Modifiers::none();
    app.cx().simulate_mouse_up(at, MouseButton::Left, none);
    app.settle();
}

/// Goes to Edit with one bar of the person's, archived.
fn with_an_archived_bar(app: &mut ViewTest<Workbench>) {
    app.click("edit-layout");
    let bar = UserBar {
        id: "bar:test".into(),
        name: "Tools".into(),
        user_named: true,
        icon: "widgets".into(),
        archived: true,
        members: Vec::new(),
        positions: Default::default(),
    };
    app.update(|wb, _, cx| {
        let store = &mut wb.store.waited();
        let saved = wb.session.save_bar(&bar, &wb.ports.surfaces, store);
        saved.expect("the bar in the draft");
        cx.notify();
    });
    // What Edit says of it is a layer too, for some seconds.
    app.advance(Duration::from_millis(TOAST_MS as u64));
}

/// The layers that are open after a press on `item`, in the menu of the only bar of its library.
fn after_a_press_past_the_library(cx: &mut TestAppContext, item: &str) -> Vec<String> {
    let mut app = super::open(cx);
    let app = &mut app;
    with_an_archived_bar(app);
    app.click("saved-bars");
    still(app, "bars-library");
    app.click("bar-filter-archived");
    still(app, "bars-library");
    app.click("bar-card-more-bar-test");
    still(app, "bar-library-menu");
    assert_eq!(layers(app), ["bars-library", "bar-library-menu"]);
    let below = app.bounds("bar-card-more-bar-test").bottom_right() + point(px(0.0), px(4.0));
    assert_eq!(app.bounds("bar-library-menu").origin, below);
    let edge = app.bounds("bars-library").right();
    assert!(app.bounds(item).center().x > edge);
    app.click(item);
    layers(app)
}

#[gpui::test]
fn edit_bar_opens_the_form_past_the_edge_of_the_library(cx: &mut TestAppContext) {
    let open = after_a_press_past_the_library(cx, "bar-library-menu-edit");
    assert_eq!(open, ["bar-form"]);
}

#[gpui::test]
fn delete_bar_asks_first_past_the_edge_of_the_library(cx: &mut TestAppContext) {
    let open = after_a_press_past_the_library(cx, "bar-library-menu-act");
    assert_eq!(open, ["bar-delete"]);
}

#[gpui::test]
fn a_bar_dragged_from_its_library_shows_above_it(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    with_an_archived_bar(&mut app);
    app.click("saved-bars");
    assert_eq!(layers(&mut app), ["bars-library"]);
    still(&mut app, "bars-library");
    // With the archived ones alone its card is in the part of the list that shows.
    app.click("bar-filter-archived");
    still(&mut app, "bars-library");
    let at = hold(&mut app, "bar-card-grip-bar-test");
    // The library keeps the pointer to itself, so the label comes when the pointer leaves it. Just
    // above its top edge the label, which is under the pointer, is over it.
    let above = point(at.x, app.bounds("bars-library").top() - px(4.0));
    drag_to(&mut app, above);
    assert_eq!(layers(&mut app), ["bars-library", "drag-label"]);
    release(&mut app, above);
    assert_eq!(layers(&mut app), ["bars-library"]);
}

#[gpui::test]
fn a_cover_is_over_the_window_while_a_splitter_moves(cx: &mut TestAppContext) {
    // The size of the Sidebar is saved when the drag ends.
    let profile = super::Profile::create();
    let mut app = super::open_with_profile(cx, &profile);
    assert_eq!(layers(&mut app), [""; 0]);
    let at = hold(&mut app, "sidebar-splitter");
    assert!(layers(&mut app).is_empty(), "a press moves nothing yet");
    // Over the Sidebar's own widgets and over the work area, whatever is there.
    let edge = |app: &mut ViewTest<Workbench>| f32::from(app.bounds("sidebar-splitter").center().x);
    let before = edge(&mut app);
    let row = |dx: f32| point(at.x + px(dx), app_row(at));
    drag_to(&mut app, row(40.0));
    assert_eq!(layers(&mut app), ["splitter-drag-cover"]);
    let wider = edge(&mut app);
    assert!(wider > before, "{before} to {wider}");
    drag_to(&mut app, row(10.0));
    let narrower = edge(&mut app);
    assert!(narrower < wider, "{wider} to {narrower}");
    release(&mut app, row(10.0));
    assert_eq!(
        layers(&mut app),
        ["toast"],
        "what was saved is told, and the cover is gone"
    );
    drag_to(&mut app, row(60.0));
    assert_eq!(edge(&mut app), narrower, "the drag ended with the release");
}

/// A height in the widgets beside the splitter, away from where the drag began.
fn app_row(at: Point<Pixels>) -> Pixels {
    at.y - px(120.0)
}

/// Where the focus goes, press by press, until it is back at the first control.
fn round(app: &mut ViewTest<Workbench>, key: &str) -> Vec<String> {
    let mut passed: Vec<String> = Vec::new();
    for _ in 0..100 {
        app.press(key);
        let at = app.focused_control().expect("a control has the focus");
        let at = at.to_string();
        if passed.first() == Some(&at) {
            return passed;
        }
        passed.push(at);
    }
    panic!("no way round in 100 presses: {passed:?}");
}

#[gpui::test]
fn tab_with_settings_open_stays_in_settings(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    app.click("rail-settings");
    let forwards = round(&mut app, "tab");
    for own in ["settings-snap", "settings-language", "settings-advanced"] {
        assert!(forwards.iter().any(|id| id == own), "{own}: {forwards:?}");
    }
    let panel = app.bounds("settings");
    for id in &forwards {
        let at = app.bounds(id).center();
        assert!(panel.contains(&at), "{id} is in Settings");
    }
    let mut backwards = round(&mut app, "shift-tab");
    backwards.sort();
    let mut all = forwards.clone();
    all.sort();
    assert_eq!(backwards, all, "the same controls, the other way");
    // From behind the dialog the first press goes into it: from the window's root forwards, and
    // backwards from a control that has others before it.
    for (key, behind) in [("tab", None), ("shift-tab", Some("status-terminal"))] {
        app.update(|wb, window, cx| {
            let from = behind.map_or(wb.focus.clone(), |id| wb.controls.handle(id, cx));
            window.focus(&from, cx);
        });
        assert_eq!(app.focused_control().as_deref(), behind);
        app.press(key);
        let at = app.focused_control().expect("a control has the focus");
        assert!(all.contains(&at.to_string()), "{key}: {at}");
    }
    assert_eq!(app.read(|wb, _| wb.menu), Some(Menu::Settings));
}
