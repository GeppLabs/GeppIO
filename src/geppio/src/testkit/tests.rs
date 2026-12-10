//! The Workbench in a test window: title bar, rail, edit mode, the Sidebar, Settings, the
//! Plugins panel, the app switcher and the Tab order, reached by automation id; and the ids on
//! screen in the main states.
use std::time::Duration;

use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::Profile;
use crate::{
    app_host::SWITCH_DEFER_MS,
    i18n::{Locale, Preference, Tr},
    panels::Menu,
    plugins_panel::COMING,
    regions::SidebarMode,
    workbench::Workbench,
};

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
fn the_plugins_button_opens_the_empty_state_and_escape_returns_focus_to_it(
    cx: &mut TestAppContext,
) {
    let mut app = super::open_with(
        cx,
        crate::options::Options {
            language: Some(Preference::PtBr),
            ..super::options()
        },
    );
    app.click("plugins");
    assert_eq!(app.read(|wb, _| wb.menu), Some(Menu::Plugins));
    let shown = app.elements();
    let described = |id: &str| {
        shown
            .iter()
            .find(|e| e.id.as_ref() == id)
            .map(|e| (e.role, e.name.as_ref().map(ToString::to_string)))
    };
    assert_eq!(
        described("plugins-heading"),
        Some((Some(gpui::Role::Heading), Some("Plugins".to_owned())))
    );
    assert_eq!(
        described("plugins-empty"),
        Some((
            Some(gpui::Role::Paragraph),
            Some(Tr(Locale::PtBr).t(COMING).to_string())
        ))
    );
    // Nothing else: the button, the panel, its heading and its sentence are the only plugin
    // elements on screen.
    let mut plugin_ids: Vec<&str> = shown
        .iter()
        .map(|e| e.id.as_ref())
        .filter(|id| id.starts_with("plugin"))
        .collect();
    plugin_ids.sort_unstable();
    assert_eq!(
        plugin_ids,
        [
            "plugins",
            "plugins-empty",
            "plugins-heading",
            "plugins-panel"
        ]
    );
    assert_eq!(
        Tr(Locale::En).t(COMING).as_ref(),
        "Plugins arrive in a future version."
    );
    app.press("escape");
    assert_eq!(app.read(|wb, _| wb.menu), None);
    assert!(!app.exists("plugins-panel"));
    assert!(app.update(|wb, window, _| wb.triggers.plugins.is_focused(window)));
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

/// Every automation id on screen is well-formed and appears once; the frame shows some.
#[track_caller]
pub(super) fn assert_ids_are_sound(app: &mut ViewTest<Workbench>, state: &str) {
    let shown = app.elements();
    assert!(!shown.is_empty(), "{state}: no automation id on screen");
    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
    for element in &shown {
        *counts.entry(element.id.to_string()).or_default() += 1;
    }
    let malformed: Vec<&String> = counts
        .keys()
        .filter(|id| !geppui::automation::well_formed(id))
        .collect();
    let repeated: Vec<(&String, &usize)> = counts.iter().filter(|(_, n)| **n > 1).collect();
    assert!(
        malformed.is_empty() && repeated.is_empty(),
        "{state}: malformed ids {malformed:?}, ids on screen more than once {repeated:?}"
    );
}

#[gpui::test]
fn the_ids_on_screen_are_unique_and_well_formed_in_the_main_states(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    assert_ids_are_sound(&mut app, "the Workbench at rest");
    app.click("edit-layout");
    assert!(app.read(|wb, _| wb.editing() && wb.edit.catalog_open));
    assert_ids_are_sound(&mut app, "edit mode with the catalog");
    app.press("escape");
    app.click("rail-settings");
    assert_eq!(app.read(|wb, _| wb.menu), Some(Menu::Settings));
    assert_ids_are_sound(&mut app, "Settings");
    app.press("escape");
    app.click("plugins");
    assert_ids_are_sound(&mut app, "the Plugins panel");
    app.press("escape");
    app.click("bell");
    assert_ids_are_sound(&mut app, "the notifications");
    app.press("escape");
    app.click("rail-profile");
    app.click("menu-about");
    assert!(app.exists("about"), "the About dialog is open");
    assert_ids_are_sound(&mut app, "the About dialog");
    app.press("escape");
    app.click("app-geppio-code");
    app.advance(Duration::from_millis(SWITCH_DEFER_MS));
    assert!(app.read(|wb, _| wb.code_active()));
    assert_ids_are_sound(&mut app, "GeppIO Code with the Explorer");
    app.click("code-activity-search");
    assert_ids_are_sound(&mut app, "GeppIO Code with Search");
    app.click("code-activity-git");
    assert_ids_are_sound(&mut app, "GeppIO Code with Git");
}

/// Save and finish waits for its write: a conflict or a failure keeps Edit open with the
/// session's message and its draft; a write that succeeds closes it.
#[gpui::test]
fn save_and_finish_closes_edit_only_once_its_write_succeeded(cx: &mut TestAppContext) {
    use crate::i18n::{Msg, Text};
    let profile = Profile::create();
    let mut app = super::open_with_profile(cx, &profile);
    let file = profile.0.join("workbench.json");
    let state =
        |app: &ViewTest<Workbench>| app.read(|wb, _| (wb.editing(), wb.session.message().clone()));
    app.click("edit-layout");
    // Another program writes the document meanwhile: a conflict.
    std::fs::write(&file, b"{}").unwrap();
    app.click("edit-conclude");
    assert_eq!(state(&app), (true, Text::new(Msg::EditSaveConflict)));
    assert_eq!(std::fs::read(&file).unwrap(), b"{}");
    // A folder where the document goes: the write fails.
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    app.click("edit-conclude");
    assert_eq!(state(&app), (true, Text::new(Msg::EditSaveFailed)));
    // Writable again: the save succeeds and Edit closes.
    std::fs::remove_dir(&file).unwrap();
    app.click("edit-conclude");
    assert_eq!(state(&app), (false, Text::new(Msg::EditSavedAndFinished)));
    assert!(std::fs::read(&file).unwrap().starts_with(b"{"));
}

/// The draft's placement of the file editor in Main: x, y, width and height.
fn editor_placement(app: &ViewTest<Workbench>) -> (f64, f64, f64, f64) {
    app.read(|wb, _| {
        let p = wb
            .session
            .draft()
            .placement("host:file-editor:view:main")
            .cloned()
            .expect("the file editor is placed");
        (p.x, p.y, p.width, p.height)
    })
}

/// Gives the keyboard focus to the file editor's grip, as Tab would.
fn focus_editor_grip(app: &mut ViewTest<Workbench>) {
    app.update(|_, window, cx| {
        let grip = geppui::focus::handle("grip-host-file-editor-view-main", window, cx);
        window.focus(&grip, cx);
        cx.notify();
    });
    assert_eq!(
        app.focused_control().as_deref(),
        Some("grip-host-file-editor-view-main")
    );
}

/// A widget added from the catalog moves and resizes through the Board component: by
/// keyboard one step (the regions' 10 px gap) per key, a held key being one intention, and
/// by pointer; each completed gesture is one step back with Undo.
#[gpui::test]
fn a_widget_moves_and_resizes_by_keyboard_and_by_pointer(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    app.click("edit-layout");
    app.click("catalog-tile-host-file-editor");
    app.click("catalog-place-main");
    let (x, y, w, h) = editor_placement(&app);
    focus_editor_grip(&mut app);
    app.press("down");
    assert_eq!(editor_placement(&app), (x, y + 10.0, w, h));
    // The press and two repeats of a held key: three steps, one intention.
    app.press_held("down", 2);
    assert_eq!(editor_placement(&app), (x, y + 40.0, w, h));
    app.click("edit-undo");
    assert_eq!(editor_placement(&app), (x, y + 10.0, w, h));
    // Ctrl with Up makes it one step shorter by its bottom edge.
    focus_editor_grip(&mut app);
    app.press("ctrl-up");
    assert_eq!(editor_placement(&app), (x, y + 10.0, w, h - 10.0));
    // A key the board does not use changes nothing.
    app.press("alt-up");
    assert_eq!(editor_placement(&app), (x, y + 10.0, w, h - 10.0));
    // The pointer: the heading dragged 40 px down, one intention.
    app.drag(
        "heading-host-file-editor-view-main",
        &[(0.0, 20.0), (0.0, 40.0)],
    );
    let dragged = editor_placement(&app);
    assert!(dragged.1 > y + 10.0, "moved down to {dragged:?}");
    app.advance(Duration::from_millis(400));
    app.click("edit-undo");
    assert_eq!(editor_placement(&app), (x, y + 10.0, w, h - 10.0));
}

/// A window opened on another test thread sets the interface language there, and that
/// leaves this window's language alone: the Edit banner is not drawn again in another
/// language (wider, so Undo moves) between the frame a click aims at and the press.
#[gpui::test]
fn a_language_set_on_another_thread_leaves_this_windows_click_on_target(cx: &mut TestAppContext) {
    let mut app = super::open_with(
        cx,
        crate::options::Options {
            language: Some(Preference::En),
            ..super::options()
        },
    );
    app.click("edit-layout");
    app.click("catalog-tile-host-file-editor");
    app.click("catalog-place-main");
    let (x, y, w, h) = editor_placement(&app);
    focus_editor_grip(&mut app);
    app.press("down");
    app.press_held("down", 2);
    assert_eq!(editor_placement(&app), (x, y + 40.0, w, h));
    // What opening a window in the other language does on another test thread.
    std::thread::spawn(|| crate::i18n::preset(Locale::PtBr))
        .join()
        .expect("the other thread sets the language");
    assert_eq!(crate::i18n::current(), Tr(Locale::En));
    app.click("edit-undo");
    assert_eq!(editor_placement(&app), (x, y + 10.0, w, h));
}
