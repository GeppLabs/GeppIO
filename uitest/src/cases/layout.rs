//! Workbench cases over the layout in edit mode: the composition library, the widgets'
//! presentations and pairs, and a maximized widget.
use serde_json::Value;

use super::Case;
use crate::{Failure, launch::Launch, session::Session};

/// The cases of this module, in run order.
pub const CASES: &[Case] = &[
    Case {
        name: "compositions",
        description: "the composition library: presets, a format applied, a composition saved, its options",
        launches: &[
            Launch::PLAIN,
            super::english(Launch::PLAIN, &["favorites", "save-form"]),
        ],
        snapshots: &[
            "favorites",
            "saved-empty",
            "save-form",
            "saved",
            "options",
            "preset-selected",
            "format-applied",
            "save-confirm",
            "default-restored",
        ],
        skip: None,
        run: compositions,
    },
    Case {
        name: "presentations-and-pairs",
        description: "a pair resized by keyboard, two widgets swapped, widgets docked and floating",
        launches: &[
            DEMO_LAUNCH,
            super::english(DEMO_LAUNCH, &["modes", "docked"]),
        ],
        snapshots: &[
            "edit",
            "pair-resized",
            "swap-selected",
            "swapped",
            "modes",
            "edges",
            "docked",
            "docked-closed",
            "docked-open",
            "floating",
        ],
        skip: None,
        run: presentations_and_pairs,
    },
    Case {
        name: "maximize",
        description: "a file editor in Main maximized and restored",
        launches: &[Launch::PLAIN],
        snapshots: &["placed", "maximized", "restored"],
        skip: None,
        run: maximize,
    },
];

/// The demonstration widgets (`--geppio-demo-fixtures`): Main holds four widgets in pairs.
pub const DEMO_LAUNCH: Launch = Launch {
    args: &["--geppio-demo-fixtures"],
    ..Launch::PLAIN
};

fn flag(state: &Value, key: &str) -> bool {
    state[key] == Value::Bool(true)
}

fn placed(state: &Value) -> Vec<String> {
    state["placements"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p[0].as_str().map(str::to_owned))
        .collect()
}

fn enter_edit(s: &mut Session) -> Result<(), Failure> {
    s.click("edit-layout")?;
    s.wait_for("edit mode", |st| flag(st, "editing"))?;
    Ok(())
}

/// The composition library in edit mode: the favorite presets and the saved tab, "Salvar
/// atual" through its form, the saved composition's options (the export entry), a preset's
/// format applied, the confirmation "Salvar atual" then asks for, and the default layout
/// restored. The import and export entries open the system's file dialog, so the case stops
/// at their buttons.
pub fn compositions(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["editing", "tab", "placements", "toast"]);
    enter_edit(s)?;
    s.click("catalog-tab-compositions")?;
    s.wait_idle()?;
    s.snapshot("favorites")?;
    s.click("layout-menu-tab-saved")?;
    s.wait_idle()?;
    s.snapshot("saved-empty")?;
    s.click("composition-save-current")?;
    s.wait_idle()?;
    s.snapshot("save-form")?;
    s.click("composition-name")?;
    s.type_text("Minha")?;
    s.click("composition-save-submit")?;
    s.wait_idle()?;
    s.click("layout-menu-tab-saved")?;
    s.wait_idle()?;
    s.snapshot("saved")?;
    // A selected card shows its actions, among them the options with the export entry.
    let card = super::id_with(s, "composition-tile-composition-")?;
    s.click(&card)?;
    s.wait_idle()?;
    let options = super::id_with(s, "composition-options-composition-")?;
    s.click(&options)?;
    s.wait_idle()?;
    s.snapshot("options")?;
    s.press("escape")?;
    s.wait_idle()?;
    s.click("layout-menu-tab-favorites")?;
    s.wait_idle()?;
    s.click("composition-tile-system-focus")?;
    s.wait_idle()?;
    s.snapshot("preset-selected")?;
    s.click("composition-format-system-focus")?;
    s.wait_for("the Focus format", |st| placed(st).is_empty())?;
    s.snapshot("format-applied")?;
    // With the format applied, "Salvar atual" first asks to save the edit.
    s.click("composition-save-current")?;
    s.wait_idle()?;
    s.snapshot("save-confirm")?;
    s.click("composition-confirm-cancel")?;
    s.wait_idle()?;
    s.click("composition-restore-default")?;
    s.wait_idle()?;
    s.snapshot("default-restored")
}

fn panel(state: &Value, id: &str, key: &str) -> Value {
    state["panels"]["panels"][id][key].clone()
}

/// With the demonstration widgets in edit mode: a pair divider moved by keyboard, two
/// widgets selected and swapped, a widget docked to the left, its panel closed and opened
/// again, and another widget floating on the right.
pub fn presentations_and_pairs(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&[
        "placements",
        "pairs",
        "panels/panels",
        "swapSelected",
        "swapSelection",
    ]);
    enter_edit(s)?;
    s.click("catalog-toggle")?;
    s.wait_idle()?;
    s.snapshot("edit")?;
    // The divider keeps the keys after a click; each arrow moves it.
    let before = s.state()?["placements"].clone();
    s.click("pair-properties-activityx")?;
    s.press("right right right")?;
    s.wait_for("the pair resized", |st| st["placements"] != before)?;
    s.snapshot("pair-resized")?;
    s.click_with("frame-properties", "ctrl")?;
    s.click_with("frame-activity", "ctrl")?;
    s.wait_for("two widgets selected", |st| {
        st["swapSelected"].as_array().is_some_and(|a| a.len() == 2)
    })?;
    s.snapshot("swap-selected")?;
    let before = s.state()?["placements"].clone();
    s.click("swap-properties")?;
    s.click("swap-activity")?;
    s.wait_for("the widgets swapped", |st| st["placements"] != before)?;
    s.snapshot("swapped")?;
    s.click("presentation-summary")?;
    s.wait_idle()?;
    s.snapshot("modes")?;
    s.click("presentation-mode-docked")?;
    s.wait_idle()?;
    s.snapshot("edges")?;
    s.click("presentation-edge-left")?;
    s.wait_for("Panorama docked", |st| {
        panel(st, "summary", "mode") == "docked"
    })?;
    s.snapshot("docked")?;
    // A click on the divider closes the docked panel; a click on its bar opens it.
    s.click("panel-divider-summary")?;
    s.wait_for("Panorama closed", |st| {
        panel(st, "summary", "open") == Value::Bool(false)
    })?;
    s.snapshot("docked-closed")?;
    s.click("panel-bar-summary")?;
    s.wait_for("Panorama open", |st| {
        panel(st, "summary", "open") == Value::Bool(true)
    })?;
    s.snapshot("docked-open")?;
    s.click("presentation-queue")?;
    s.wait_idle()?;
    s.click("presentation-mode-overlay")?;
    s.wait_idle()?;
    s.click("presentation-edge-right")?;
    s.wait_for("the queue floating", |st| {
        panel(st, "queue", "mode") == "overlay"
    })?;
    s.snapshot("floating")
}

/// A file editor added to Main, maximized from its header and restored.
pub fn maximize(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["editing", "maximized", "maximizePhase"]);
    enter_edit(s)?;
    s.click("catalog-tile-host-file-editor")?;
    s.wait_for("the areas to choose from", |st| {
        !st["destination"].is_null()
    })?;
    s.click("catalog-place-main")?;
    s.wait_for("the editor in the draft", |st| !placed(st).is_empty())?;
    s.click("edit-conclude")?;
    s.wait_for("edit mode closed", |st| !flag(st, "editing"))?;
    s.snapshot("placed")?;
    let button = super::id_with(s, "maximize-")?;
    s.click(&button)?;
    s.wait_for("the editor maximized", |st| st["maximized"].is_string())?;
    s.snapshot("maximized")?;
    s.click(&button)?;
    s.wait_for("the editor restored", |st| st["maximized"].is_null())?;
    s.snapshot("restored")
}
