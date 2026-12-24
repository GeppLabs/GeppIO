//! Workbench cases: the window at rest (also in English), edit mode, the regions, Settings,
//! the app switcher and the Plugins panel.
use serde_json::Value;

use super::Case;
use crate::{Failure, launch::Launch, session::Session};

/// The cases of this module, in run order.
pub const CASES: &[Case] = &[
    Case {
        name: "workbench-rest",
        description: "a fresh profile at rest, in both themes at 100% and 125%",
        launches: REST_LAUNCHES,
        snapshots: &["rest"],
        skip: None,
        run: rest,
    },
    Case {
        name: "edit-mode",
        description: "edit mode with the catalog: add a widget by click, undo, redo, move and                       resize it by keyboard, cancel",
        launches: &[Launch::PLAIN, super::english(Launch::PLAIN, &["catalog"])],
        snapshots: &[
            "catalog",
            "choose-area",
            "added",
            "undone",
            "redone",
            "keys",
            "cancelled",
        ],
        skip: None,
        run: edit_mode,
    },
    Case {
        name: "sidebar-and-bottom",
        description: "the Sidebar collapses, peeks and docks; the Bottom hides and shows",
        launches: &[Launch::PLAIN],
        snapshots: &[
            "sidebar-collapsed",
            "sidebar-peek",
            "sidebar-docked",
            "bottom-hidden",
            "bottom-shown",
        ],
        skip: None,
        run: sidebar_and_bottom,
    },
    Case {
        name: "settings",
        description: "Settings opens from the rail and closes with Escape",
        launches: &[Launch::PLAIN],
        snapshots: &["open", "closed"],
        skip: None,
        run: settings,
    },
    Case {
        name: "app-switcher",
        description: "the app switcher goes to GeppIO Code and back",
        launches: &[Launch::PLAIN],
        snapshots: &["code", "workbench"],
        skip: None,
        run: app_switcher,
    },
    Case {
        name: "plugins-panel",
        description: "the Plugins panel with its empty state, closed with Escape",
        launches: &[Launch::PLAIN],
        snapshots: &["open", "closed"],
        skip: None,
        run: plugins_panel,
    },
];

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
    Launch {
        tag: Some("light-100"),
        language: crate::launch::Language::En,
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
        "focus",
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
    s.wait_for("the widget in the draft, with the keyboard", |st| {
        st["placements"].as_array().is_some_and(|p| !p.is_empty())
            && (st["focus"].as_str()).is_some_and(|id| id.starts_with("grip-"))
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
    keyboard_move_and_resize(s)?;
    s.click("edit-cancel")?;
    s.wait_for("edit mode closed without the widget", |st| {
        !flag(st, "editing") && st["placements"].as_array().is_some_and(Vec::is_empty)
    })?;
    s.snapshot("cancelled")
}

/// The draft's first placement: `[id, region, x, y, width, height]`.
fn first_placement(st: &Value) -> Vec<Value> {
    st["placements"][0].as_array().cloned().unwrap_or_default()
}

/// One of a placement's numbers (2: x, 3: y, 4: width, 5: height).
fn number(p: &[Value], i: usize) -> f64 {
    p.get(i).and_then(Value::as_f64).unwrap_or(f64::NAN)
}

/// Tab reaches the widget's grip, its keyboard handle; Down moves the widget one step (the
/// regions' 10 px gap) and Ctrl with Down makes it one step taller, each key one intention
/// (one undo takes the resize back).
fn keyboard_move_and_resize(s: &mut Session) -> Result<(), Failure> {
    let tree = s.tree()?;
    let grip =
        super::first_id(&tree, "grip-").ok_or_else(|| Failure::new("the widget shows no grip"))?;
    let mut tabs = 0;
    while s.state()?["focus"] != grip.as_str() {
        if tabs == 80 {
            return Err(Failure::new(format!("Tab never reached {grip}")));
        }
        s.press("tab")?;
        tabs += 1;
    }
    let start = first_placement(&s.state()?);
    s.press("down")?;
    let moved = s.wait_for("the widget one step lower", |st| {
        number(&first_placement(st), 3) != number(&start, 3)
    })?;
    let moved = first_placement(&moved);
    let expected = [2, 3, 4, 5].map(|i| number(&start, i) + if i == 3 { 10.0 } else { 0.0 });
    if [2, 3, 4, 5].map(|i| number(&moved, i)) != expected {
        return Err(Failure::new(format!(
            "moved to {moved:?}, expected {expected:?}"
        )));
    }
    s.press("ctrl-down")?;
    let resized = s.wait_for("the widget one step taller", |st| {
        number(&first_placement(st), 5) != number(&moved, 5)
    })?;
    let resized = first_placement(&resized);
    let expected = [2, 3, 4, 5].map(|i| number(&moved, i) + if i == 5 { 10.0 } else { 0.0 });
    if [2, 3, 4, 5].map(|i| number(&resized, i)) != expected {
        return Err(Failure::new(format!(
            "resized to {resized:?}, expected {expected:?}"
        )));
    }
    s.snapshot("keys")?;
    s.click("edit-undo")?;
    s.wait_for("the resize taken back in one step", |st| {
        first_placement(st) == moved
    })?;
    Ok(())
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
