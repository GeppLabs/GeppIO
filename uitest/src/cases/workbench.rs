//! Workbench cases: the window at rest, edit mode, the regions, Settings, the app switcher
//! and the Plugins panel.
use serde_json::Value;

use crate::{
    Failure,
    session::{Launch, Session},
};

/// The window at rest in both themes, at 100% and 125%.
pub const REST_LAUNCHES: &[Launch] = &[
    Launch {
        tag: Some("light-100"),
        ..Launch::PLAIN
    },
    Launch {
        tag: Some("dark-100"),
        theme: "dark",
        ..Launch::PLAIN
    },
    Launch {
        tag: Some("light-125"),
        zoom: 1.25,
        ..Launch::PLAIN
    },
    Launch {
        tag: Some("dark-125"),
        theme: "dark",
        zoom: 1.25,
        ..Launch::PLAIN
    },
];

fn flag(state: &Value, key: &str) -> bool {
    state[key] == Value::Bool(true)
}

/// A fresh profile: the Workbench as it first opens.
pub fn rest(s: &mut Session) -> Result<(), Failure> {
    s.wait_idle()?;
    s.snapshot("rest")
}

/// Edit mode with the catalog, a widget added from the catalog by click, undo, redo and
/// cancel.
pub fn edit_mode(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&[
        "editing",
        "open",
        "undo",
        "redo",
        "placements",
        "destination",
    ]);
    s.click("edit-layout")?;
    let state = s.wait_for("edit mode with the catalog", |st| {
        flag(st, "editing") && flag(st, "open")
    })?;
    s.snapshot("catalog")?;
    if state["visible"].as_array().is_none_or(Vec::is_empty) {
        return Err(Failure::new("the catalog lists no widget type"));
    }
    // A click on a tile asks where to add it; a click on an area adds it there.
    let tree = s.tree()?;
    let tile = super::first_id(&tree, "catalog-tile-")
        .ok_or_else(|| Failure::new("the catalog shows no tile"))?;
    s.click(&tile)?;
    s.wait_for("the areas to choose from", |st| {
        !st["destination"].is_null()
    })?;
    s.snapshot("choose-area")?;
    s.click("catalog-place-main")?;
    s.wait_for("the widget in the draft", |st| {
        st["placements"].as_array().is_some_and(|p| !p.is_empty())
    })?;
    s.snapshot("added")?;
    s.click("edit-undo")?;
    s.wait_for("the draft without the widget", |st| {
        st["placements"].as_array().is_some_and(Vec::is_empty) && flag(st, "redo")
    })?;
    s.snapshot("undone")?;
    s.click("edit-redo")?;
    s.wait_for("the widget back in the draft", |st| {
        st["placements"].as_array().is_some_and(|p| !p.is_empty())
    })?;
    s.snapshot("redone")?;
    s.click("edit-cancel")?;
    s.wait_for("edit mode closed without the widget", |st| {
        !flag(st, "editing") && st["placements"].as_array().is_some_and(Vec::is_empty)
    })?;
    s.snapshot("cancelled")
}

/// The Sidebar collapses, opens as a peek from the rail and docks again; the Bottom hides
/// and shows from its splitter.
pub fn sidebar_and_bottom(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["peek"]);
    s.click("pin-docked")?;
    s.wait_idle()?;
    s.snapshot("sidebar-collapsed")?;
    // The collapse blocks the peek until the pointer leaves the rail; it then opens when the
    // pointer comes back.
    s.hover("rail-home")?;
    s.hover("main-choose")?;
    s.hover("rail-home")?;
    s.wait_for("the peek", |st| flag(st, "peek"))?;
    s.snapshot("sidebar-peek")?;
    s.click("pin-floating")?;
    s.wait_for("the docked Sidebar", |st| !flag(st, "peek"))?;
    s.snapshot("sidebar-docked")?;
    s.click("bottom-splitter")?;
    s.wait_idle()?;
    s.snapshot("bottom-hidden")?;
    s.click("bottom-splitter")?;
    s.wait_idle()?;
    s.snapshot("bottom-shown")
}

/// Settings opens from the rail, shows the theme and language rows, and closes.
pub fn settings(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["panels"]);
    s.click("rail-settings")?;
    s.wait_idle()?;
    s.snapshot("open")?;
    s.press("escape")?;
    s.wait_idle()?;
    s.snapshot("closed")
}

/// The app switcher goes to GeppIO Code and back.
pub fn app_switcher(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["experience", "codeActivity"]);
    s.click("app-geppio-code")?;
    s.wait_for("GeppIO Code", |st| st["experience"] == "geppio-code")?;
    s.snapshot("code")?;
    s.click("app-workbench")?;
    s.wait_for("the Workbench", |st| st["experience"] == "workbench")?;
    s.snapshot("workbench")
}

/// The Plugins panel opens with its empty state; Escape closes it and focus stays on its
/// button.
pub fn plugins_panel(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["focus"]);
    s.click("plugins")?;
    s.wait_idle()?;
    s.snapshot("open")?;
    s.press("escape")?;
    s.wait_idle()?;
    s.snapshot("closed")
}
