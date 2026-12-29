//! The widgets of the test plugins (`GEPPIO_TEST_PLUGINS`) in the window: found in the catalog, placed,
//! drawn by their plugin, used, maximized, and there again after the application reopens.
use serde_json::Value;

use super::Case;
use super::code::element_named;
use crate::{Failure, launch::Launch, session::Session};

/// The cases of this module, in run order.
pub const CASES: &[Case] = &[
    Case {
        name: "plugin-widget",
        description: "a plugin's widget placed from the catalog, used, maximized and there after \
                      reopening",
        launches: &[
            Launch {
                tag: Some("light"),
                ..FORM_LAUNCH
            },
            Launch {
                tag: Some("dark"),
                theme: "dark",
                only: &["shown", "used"],
                ..FORM_LAUNCH
            },
            super::english(FORM_LAUNCH, &["catalog", "shown", "used"]),
        ],
        snapshots: &[
            "catalog",
            "placed",
            "shown",
            "used",
            "maximized",
            "reopened",
        ],
        skip: None,
        run: plugin_widget,
    },
    Case {
        name: "plugin-long-names",
        description: "a plugin with a long name and a long title: its tile and its heading in the \
                      Sidebar",
        launches: &[
            LONG_LAUNCH,
            super::english(LONG_LAUNCH, &["catalog", "shown"]),
        ],
        snapshots: &["catalog", "shown"],
        skip: None,
        run: plugin_long_names,
    },
];

/// The plugin `panel-form`: one widget, a form that says back what its field holds.
const FORM_LAUNCH: Launch = Launch {
    hooks: &[("GEPPIO_TEST_PLUGINS", "panel-form")],
    ..Launch::PLAIN
};

/// The plugin `long-names`: neither its name nor the title of its widget has room in a tile or in
/// the Sidebar.
const LONG_LAUNCH: Launch = Launch {
    hooks: &[("GEPPIO_TEST_PLUGINS", "long-names")],
    ..Launch::PLAIN
};

/// Whether the one area there is shows a tree of `whose`, and its plugin knows where it is.
fn shows(state: &Value, whose: &str, at: &str) -> bool {
    let areas = state["plugins"]["areas"].as_array();
    let Some([own]) = areas.map(Vec::as_slice) else {
        return false;
    };
    own["shows"] == whose && own["told"] == at
}

fn editing(state: &Value) -> bool {
    state["editing"] == Value::Bool(true)
}

pub fn plugin_widget(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["editing", "plugins", "maximized", "maximizePhase"]);
    placed(s, "form", ("desenvolvimento", "main"))?;
    // In Edit it shows the plugin's own file: nothing starts to try a place.
    s.wait_for("the view file in it", |st| shows(st, "file", "hidden"))?;
    s.snapshot("placed")?;
    concluded(s)?;
    s.snapshot("shown")?;

    let note = super::id_with(s, "plugin-area-1-note")?;
    s.click(&note)?;
    s.type_text("GeppIO")?;
    s.click("plugin-area-1-say")?;
    said(s, "GeppIO")?;
    s.snapshot("used")?;

    let button = super::id_with(s, "maximize-")?;
    s.click(&button)?;
    s.wait_for("the widget maximized", |st| {
        st["maximized"].is_string() && shows(st, "plugin", "shown")
    })?;
    s.snapshot("maximized")?;
    s.click(&button)?;
    s.wait_for("the widget restored", |st| st["maximized"].is_null())?;

    s.restart()?;
    s.wait_for("the widget where it was, drawn again", |st| {
        shows(st, "plugin", "shown")
    })?;
    s.snapshot("reopened")
}

pub fn plugin_long_names(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["editing", "plugins"]);
    placed(s, "notes", ("anotacoes", "sidebar"))?;
    concluded(s)?;
    s.snapshot("shown")
}

/// Edits the layout, and puts `widget`, the one that there is of a plugin, where `category` and
/// `area` say: in the catalog, whose image is `catalog`, and in the layout.
fn placed(s: &mut Session, widget: &str, (category, area): (&str, &str)) -> Result<(), Failure> {
    s.wait_for("the widget listed", |st| {
        st["plugins"]["listed"] == serde_json::json!([widget])
    })?;
    s.click("edit-layout")?;
    s.wait_for("edit mode", editing)?;
    s.click(&format!("catalog-category-{category}"))?;
    s.snapshot("catalog")?;
    let tile = super::id_with(s, "catalog-tile-plugin-")?;
    s.click(&tile)?;
    s.wait_for("the areas to choose from", |st| {
        !st["destination"].is_null()
    })?;
    s.click(&format!("catalog-place-{area}"))
}

/// Ends the edit and waits for the plugin to have drawn.
fn concluded(s: &mut Session) -> Result<(), Failure> {
    s.click("edit-conclude")?;
    s.wait_for("what the plugin drew", |st| {
        !editing(st) && shows(st, "plugin", "shown")
    })?;
    Ok(())
}

/// Waits for the plugin to have written `text` back.
fn said(s: &mut Session, text: &str) -> Result<(), Failure> {
    for _ in 0..200 {
        let tree = s.tree()?;
        if element_named(&tree, "plugin-area-1-said", text).is_some() {
            return Ok(());
        }
        s.wait_idle()?;
    }
    Err(Failure::new(format!(
        "the plugin did not say `{text}` back"
    )))
}
