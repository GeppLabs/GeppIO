//! Workbench cases over the title bar's menus, the sections of Settings and the user's bars.
use serde_json::Value;

use super::Case;
use crate::{Failure, launch::Launch, session::Session};

/// The cases of this module, in run order.
pub const CASES: &[Case] = &[
    Case {
        name: "title-bar-menus",
        description: "the project menu, the applications list, the profile menu and the notifications",
        launches: &[Launch::PLAIN, super::english(Launch::PLAIN, &[])],
        snapshots: &[
            "project-menu",
            "apps-list",
            "profile-menu",
            "notifications",
            "closed",
        ],
        skip: None,
        run: title_bar_menus,
    },
    Case {
        name: "settings-sections",
        description: "every page of Settings, the language list and a choice in it, the way back and the about dialog",
        launches: &[Launch::PLAIN, super::english(Launch::PLAIN, &[])],
        snapshots: &[
            "appearance",
            "language-list",
            "development",
            "about",
            "closed",
        ],
        skip: None,
        run: settings_sections,
    },
    Case {
        name: "bars",
        description: "a bar created through its form, in the rail and the library, archived and restored",
        launches: &[
            Launch::PLAIN,
            super::english(Launch::PLAIN, &["form", "library"]),
        ],
        snapshots: &[
            "icon-picker",
            "form",
            "rail",
            "library",
            "library-menu",
            "archived",
            "restored",
        ],
        skip: None,
        run: bars,
    },
];

/// The project chip's menu, the applications list, the profile menu and the notification
/// center, each opened from its button and closed with Escape.
pub fn title_bar_menus(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["experience", "notificationTitles"]);
    for (button, snapshot) in [
        ("project-chip", "project-menu"),
        ("apps-all", "apps-list"),
        ("rail-profile", "profile-menu"),
        ("bell", "notifications"),
    ] {
        s.click(button)?;
        s.wait_idle()?;
        s.snapshot(snapshot)?;
        s.press("escape")?;
        s.wait_idle()?;
    }
    s.snapshot("closed")
}

/// Settings: the appearance, layout and language page, the language list, the development
/// and recovery page, the way back to its entry, from which Escape closes Settings, and the about
/// dialog from the profile menu. At the end the last language of the list, which is past the
/// edge of Settings, is chosen: the list closes and Settings stays.
pub fn settings_sections(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["theme"]);
    s.click("rail-settings")?;
    s.wait_idle()?;
    s.snapshot("appearance")?;
    s.click("settings-language")?;
    s.wait_idle()?;
    s.snapshot("language-list")?;
    // Escape closes the list and keeps Settings open.
    s.press("escape")?;
    s.wait_idle()?;
    s.click("settings-advanced")?;
    s.wait_idle()?;
    s.snapshot("development")?;
    s.click("settings-back")?;
    s.wait_for("the focus on the entry of the page just left", |st| {
        st["focus"] == "settings-advanced"
    })?;
    s.press("escape")?;
    s.wait_for("Settings closed", |st| st["focus"] == "rail-settings")?;
    s.click("rail-settings")?;
    s.wait_idle()?;
    s.click("settings-close")?;
    s.wait_idle()?;
    s.click("rail-profile")?;
    s.wait_idle()?;
    s.click("menu-about")?;
    s.wait_idle()?;
    s.snapshot("about")?;
    s.click("about-done")?;
    s.wait_idle()?;
    s.snapshot("closed")?;
    s.click("rail-settings")?;
    s.wait_idle()?;
    s.click("settings-language")?;
    s.wait_idle()?;
    let (panel, option) = ("settings", "settings-language-option-en");
    let tree = s.tree()?;
    if middle_of(&tree, option) <= bottom_of(&tree, panel) {
        return Err(Failure::new(
            "the option is no longer past the edge of Settings",
        ));
    }
    s.click(option)?;
    s.wait_idle()?;
    let tree = s.tree()?;
    let name = element(&tree, panel).and_then(|settings| settings["name"].as_str());
    if name != Some("Settings") || element(&tree, option).is_some() {
        return Err(Failure::new(format!(
            "English was not chosen in Settings: {name:?}"
        )));
    }
    Ok(())
}

/// The element `id` of a `tree` answer.
fn element<'a>(tree: &'a Value, id: &str) -> Option<&'a Value> {
    let elements = tree["elements"].as_array()?;
    elements.iter().find(|element| element["id"] == id)
}

fn middle_of(tree: &Value, id: &str) -> f64 {
    element(tree, id).map_or(0.0, |e| number(e, 1) + number(e, 3) / 2.0)
}

fn bottom_of(tree: &Value, id: &str) -> f64 {
    element(tree, id).map_or(f64::MAX, |e| number(e, 1) + number(e, 3))
}

fn number(element: &Value, at: usize) -> f64 {
    element["bounds"][at].as_f64().unwrap_or(0.0)
}

fn active_bar_is_custom(state: &Value) -> bool {
    state["activeBar"]
        .as_str()
        .is_some_and(|bar| bar.starts_with("bar:"))
}

/// A bar created through its form (name, icon, a widget), shown in the rail and in the
/// library of saved bars, archived and restored.
pub fn bars(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["activeBar"]);
    s.click("new-bar")?;
    s.wait_idle()?;
    // The form gives its name field the focus.
    s.type_text("Foco")?;
    s.click("bar-icon-picker")?;
    s.wait_idle()?;
    s.snapshot("icon-picker")?;
    s.click("bar-icon-code")?;
    s.click("bar-widget-check-host-file-explorer")?;
    s.wait_idle()?;
    s.snapshot("form")?;
    s.click("bar-form-save")?;
    s.wait_for("the new bar in the rail", active_bar_is_custom)?;
    s.snapshot("rail")?;
    s.click("saved-bars")?;
    s.wait_idle()?;
    s.snapshot("library")?;
    let more = super::id_with(s, "bar-card-more-bar-")?;
    s.click(&more)?;
    s.wait_idle()?;
    s.snapshot("library-menu")?;
    s.click("bar-library-menu-act")?;
    s.wait_for("the bar archived", |st| !active_bar_is_custom(st))?;
    // Archiving closes the library.
    s.click("saved-bars")?;
    s.wait_idle()?;
    s.click("bar-filter-archived")?;
    s.wait_idle()?;
    s.snapshot("archived")?;
    let restore = super::id_with(s, "bar-card-action-bar-")?;
    s.click(&restore)?;
    s.wait_for("the bar restored", active_bar_is_custom)?;
    s.snapshot("restored")
}
