//! The Workbench in a test window: title bar, rail, edit mode, the Sidebar, Settings, the app
//! switcher and the Tab order, reached by automation id.
use std::time::Duration;

use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::Profile;
use crate::{app_host::SWITCH_DEFER_MS, panels::Menu, regions::SidebarMode, workbench::Workbench};

#[gpui::test]
fn the_window_shows_the_title_bar_and_rail_controls(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    for id in [
        "project-chip",
        "app-workbench",
        "app-geppio-code",
        "plugins",
        "edit-layout",
        "bell",
        "bar-home",
        "rail-profile",
        "rail-settings",
    ] {
        assert!(
            app.exists(id),
            "`{id}` is missing; ids on screen: {:?}",
            app.ids()
        );
    }
}

#[gpui::test]
fn edit_layout_enters_edit_mode_and_escape_leaves_without_saving(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let committed = app.read(|wb, _| wb.session.committed().clone());
    app.click("edit-layout");
    assert!(app.read(|wb, _| wb.editing() && wb.edit.catalog_open));
    app.press("escape");
    assert!(!app.read(|wb, _| wb.editing()));
    app.read(|wb, _| {
        assert_eq!(wb.session.committed(), &committed);
        assert_eq!(wb.session.draft(), &committed);
    });
}

#[gpui::test]
fn the_sidebar_collapses_and_reopens_through_its_controls(cx: &mut TestAppContext) {
    // Showing or hiding a region is saved at once, so this window has a profile.
    let profile = Profile::create();
    let mut app = super::open_with_profile(cx, &profile);
    let shown = |app: &ViewTest<Workbench>| {
        app.read(|wb, _| {
            let saved = wb.session.committed().organization.chrome.sidebar.visible;
            (wb.regions.mode(), saved)
        })
    };
    assert_eq!(shown(&app), (SidebarMode::Docked, true));
    app.click("pin-docked");
    assert_eq!(shown(&app), (SidebarMode::Hidden, false));
    // The active rail bar toggles the Sidebar back.
    app.click("bar-home");
    assert_eq!(shown(&app), (SidebarMode::Docked, true));
}

#[gpui::test]
fn settings_opens_from_the_gear_and_escape_returns_focus_to_it(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    app.click("rail-settings");
    assert_eq!(app.read(|wb, _| wb.menu), Some(Menu::Settings));
    app.press("escape");
    assert_eq!(app.read(|wb, _| wb.menu), None);
    assert_eq!(app.focused_control().as_deref(), Some("rail-settings"));
}

#[gpui::test]
fn the_app_switcher_switches_to_code_and_back_after_its_deferral(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    // With motion, the switch waits for the pill before the experience changes.
    app.update_appearance(|appearance| appearance.reduced_motion = false);
    let deferral = Duration::from_millis(SWITCH_DEFER_MS);
    app.click("app-geppio-code");
    assert!(!app.read(|wb, _| wb.code_active()));
    app.advance(deferral);
    assert!(app.read(|wb, _| wb.code_active()));
    app.click("app-workbench");
    assert!(app.read(|wb, _| wb.code_active()));
    app.advance(deferral);
    assert!(!app.read(|wb, _| wb.code_active()));
}

#[gpui::test]
fn tab_from_a_fresh_window_reaches_the_title_bar_and_shift_tab_goes_back(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let on_project = |app: &mut ViewTest<Workbench>| {
        app.update(|wb, window, _| wb.triggers.project.is_focused(window))
    };
    assert!(app.update(|wb, window, _| wb.focus.is_focused(window)));
    app.press("tab");
    assert!(on_project(&mut app));
    app.press("tab");
    assert!(!on_project(&mut app));
    app.press("shift-tab");
    assert!(on_project(&mut app));
}
