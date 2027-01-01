//! The widgets of the test plugins (`GEPPIO_TEST_PLUGINS`) in the window: found in the catalog, placed,
//! drawn by their plugin, used, maximized, and there again after the application reopens; the place
//! of one whose plugin stopped working; what the person is told when a plugin's data cannot be read; and
//! an answer that grows. The timed scenarios reach their widgets the same way.
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use serde_json::Value;

use super::Case;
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
    Case {
        name: "plugin-stopped",
        description: "a widget whose plugin stopped working: its place says so, and its button \
                      starts it again",
        launches: &[STOPS_LAUNCH, super::english(STOPS_LAUNCH, &[])],
        snapshots: &["stopped", "started"],
        skip: None,
        run: plugin_stopped,
    },
    Case {
        name: "plugin-answer",
        description: "a formatted text of a plugin's: half of an answer, then all of it",
        launches: &[
            Launch {
                tag: Some("light"),
                ..ANSWER_LAUNCH
            },
            Launch {
                tag: Some("dark"),
                theme: "dark",
                ..ANSWER_LAUNCH
            },
            super::english(ANSWER_LAUNCH, &[]),
        ],
        snapshots: &["growing", "whole"],
        skip: None,
        run: plugin_answer,
    },
    Case {
        name: "plugin-data-unread",
        description: "a plugin whose data was damaged while GeppIO was closed: the bell says so, \
                      nothing opens by itself, and the file is kept as it is",
        launches: &[STOPS_LAUNCH, super::english(STOPS_LAUNCH, &[])],
        snapshots: &["marked", "told", "dismissed"],
        skip: None,
        run: plugin_data_unread,
    },
];

/// The plugin `panel-form`: one widget, a form that says back what its field holds.
pub(crate) const FORM_LAUNCH: Launch = Launch {
    hooks: &[("GEPPIO_TEST_PLUGINS", "panel-form")],
    ..Launch::PLAIN
};

/// The plugin `long-names`: neither its name nor the title of its widget has room in a tile or in
/// the Sidebar.
const LONG_LAUNCH: Launch = Launch {
    hooks: &[("GEPPIO_TEST_PLUGINS", "long-names")],
    ..Launch::PLAIN
};

/// The plugin `stops`: one widget, whose button ends its plugin, which counts its starts.
const STOPS_LAUNCH: Launch = Launch {
    hooks: &[("GEPPIO_TEST_PLUGINS", "stops")],
    ..Launch::PLAIN
};

/// The plugin `panel-answer`: one widget, a formatted text of which half is there at first.
const ANSWER_LAUNCH: Launch = Launch {
    hooks: &[("GEPPIO_TEST_PLUGINS", "panel-answer")],
    ..Launch::PLAIN
};

/// Whether there are `count` areas, each shows a tree of `whose`, and its plugin knows that it is
/// where `at` says.
pub(crate) fn show(state: &Value, count: usize, [whose, at]: [&str; 2]) -> bool {
    let areas = state["plugins"]["areas"].as_array();
    areas.is_some_and(|areas| {
        areas.len() == count
            && areas
                .iter()
                .all(|own| own["shows"] == whose && own["told"] == at)
    })
}

/// The same of the one area there is.
fn shows(state: &Value, whose: &str, at: &str) -> bool {
    show(state, 1, [whose, at])
}

fn editing(state: &Value) -> bool {
    state["editing"] == Value::Bool(true)
}

pub fn plugin_widget(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["editing", "plugins", "maximized", "maximizePhase"]);
    edits(s, &["form"], "desenvolvimento")?;
    s.snapshot("catalog")?;
    puts(s, "main")?;
    // In Edit it shows the plugin's own file: nothing starts to try a place.
    s.wait_for("the view file in it", |st| shows(st, "file", "hidden"))?;
    s.snapshot("placed")?;
    concluded(s, 1)?;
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
    edits(s, &["notes"], "anotacoes")?;
    s.snapshot("catalog")?;
    puts(s, "sidebar")?;
    concluded(s, 1)?;
    s.snapshot("shown")
}

/// How often the button is pressed at most: three failures suspend the plugin, and a press may come
/// to a run that is over already.
const PRESSES: usize = 6;
/// How long the plugin may take to be there again: GeppIO starts it by itself 1 s after it failed
/// once, and 10 s after it failed twice.
const AGAIN: Duration = Duration::from_secs(25);

/// The button of the widget ends its plugin, which GeppIO starts again by itself until it failed too
/// often.
pub fn plugin_stopped(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["editing", "plugins"]);
    edits(s, &["stops"], "desenvolvimento")?;
    puts(s, "main")?;
    concluded(s, 1)?;
    let mut starts = works(s, 0)?;
    let mut presses = 0;
    loop {
        if presses == PRESSES {
            return Err(Failure::new(format!(
                "its place says nothing after {presses} presses"
            )));
        }
        presses += 1;
        s.click("plugin-area-1-stop")?;
        let what = "the plugin at work again, or its place to say so";
        match s.look_for(AGAIN, what, |tree, state| {
            let stopped = shows(state, "reason", "shown");
            let again = started(tree).filter(|now| *now > starts);
            stopped.then_some(None).or(again.map(Some))
        })? {
            Some(None) => break,
            Some(Some(now)) => starts = now,
            None => {}
        }
    }
    s.snapshot("stopped")?;
    s.click("plugin-notice-1-start")?;
    works(s, starts)?;
    s.snapshot("started")
}

/// The answer up to the middle of its code, then all of it, and with that the control that copies it
/// is on. No control that copies is pressed: the clipboard is that of the person at the machine.
pub fn plugin_answer(s: &mut Session) -> Result<(), Failure> {
    s.keep_state(&["editing", "plugins"]);
    edits(s, &["answer"], "desenvolvimento")?;
    puts(s, "main")?;
    concluded(s, 1)?;
    copies(s, "made-code-copy-")?;
    s.snapshot("growing")?;
    s.click("plugin-area-1-rest")?;
    copies(s, "copy-whole-")?;
    s.snapshot("whole")
}

/// Waits for a control of the widget that copies to be on; its id goes on with `id` there. That of
/// the whole answer is off until nothing more of it is to come.
fn copies(s: &mut Session, id: &str) -> Result<(), Failure> {
    let id = format!("plugin-area-1-{id}");
    let what = format!("{id}: on");
    let there = s.look_for(super::CONDITION, &what, |tree, _| {
        let mut all = tree["elements"].as_array()?.iter();
        let own = all.find(|own| own["id"].as_str().is_some_and(|own| own.starts_with(&id)))?;
        let mut states = own["states"].as_array()?.iter();
        (!states.any(|state| state == "disabled")).then_some(())
    })?;
    there.ok_or_else(|| Failure::new(format!("it did not come, {what}")))
}

/// How many times the plugin `stops` had started when it drew what is on screen: its widget says so,
/// since what it drew stays there from its end to its next start. The digits alone are read: marks
/// that are not seen are around what is put into a text.
fn started(tree: &Value) -> Option<usize> {
    let mut all = tree["elements"].as_array()?.iter();
    let own = all.find(|own| own["id"] == "plugin-area-1-works")?;
    let digits = own["name"].as_str()?.chars().filter(char::is_ascii_digit);
    digits.collect::<String>().parse().ok()
}

/// Waits for the plugin `stops` to have drawn after another start than the first `starts`; says how
/// many there were.
fn works(s: &mut Session, starts: usize) -> Result<usize, Failure> {
    let what = format!("the plugin at work after {starts} starts");
    let now = s.look_for(super::CONDITION, &what, |tree, _| {
        started(tree).filter(|now| *now > starts)
    })?;
    now.ok_or_else(|| Failure::new("it did not draw"))
}

/// The plugin counts its starts, so its file is there once GeppIO closed.
pub fn plugin_data_unread(s: &mut Session) -> Result<(), Failure> {
    const DAMAGED: &str = "damaged";
    s.keep_state(&["editing", "plugins", "notificationTitles"]);
    edits(s, &["stops"], "desenvolvimento")?;
    puts(s, "main")?;
    concluded(s, 1)?;
    works(s, 0)?;
    let mut data = None;
    s.restart_after(|profile| {
        let file = the_data(profile)?;
        std::fs::write(&file, DAMAGED).map_err(|e| Failure::new(format!("its data: {e}")))?;
        data = Some(file);
        Ok(())
    })?;
    s.wait_for("what is told", |st| {
        let told = st["notificationTitles"].as_array();
        told.is_some_and(|told| told.len() == 1)
    })?;
    // It goes on without what it had: it says 0 then.
    let without = s.look_for(
        super::CONDITION,
        "the plugin without its data",
        |tree, _| started(tree).filter(|now| *now == 0),
    )?;
    without.ok_or_else(|| Failure::new("the plugin does not go on without its data"))?;
    s.snapshot("marked")?;
    s.click("bell")?;
    s.wait_idle()?;
    s.snapshot("told")?;
    s.click("notification-dismiss-1")?;
    s.wait_idle()?;
    s.snapshot("dismissed")?;
    // What GeppIO writes as it closes goes round it too.
    let mut kept = None;
    s.restart_after(|_| {
        kept = data.and_then(|file| std::fs::read(file).ok());
        Ok(())
    })?;
    if kept.as_deref() == Some(DAMAGED.as_bytes()) {
        Ok(())
    } else {
        Err(Failure::new("the damaged file was not kept as it was"))
    }
}

/// The one file that the plugins of `profile` keep their data in.
fn the_data(profile: &Path) -> Result<PathBuf, Failure> {
    let folder = profile.join("plugin-data");
    let files = std::fs::read_dir(&folder).map_err(|e| Failure::new(format!("{folder:?}: {e}")))?;
    let files: Vec<_> = files.flatten().map(|entry| entry.path()).collect();
    match &files[..] {
        [one] => Ok(one.clone()),
        _ => Err(Failure::new(format!("one file of data, not {files:?}"))),
    }
}

/// Edits the layout once `listed` are the widgets that there are of plugins, in any order, with the
/// catalog at `category`.
pub(crate) fn edits(s: &mut Session, listed: &[&str], category: &str) -> Result<(), Failure> {
    s.wait_for("the widgets listed", |st| {
        let there = st["plugins"]["listed"].as_array();
        there.is_some_and(|there| {
            there.len() == listed.len() && listed.iter().all(|own| there.contains(&(*own).into()))
        })
    })?;
    s.click("edit-layout")?;
    s.wait_for("edit mode", editing)?;
    shelf(s, category)
}

/// Has the catalog show the widgets of `category`.
pub(crate) fn shelf(s: &mut Session, category: &str) -> Result<(), Failure> {
    s.click(&format!("catalog-category-{category}"))
}

/// Puts the one widget of a plugin that the catalog shows in `area` of the layout.
pub(crate) fn puts(s: &mut Session, area: &str) -> Result<(), Failure> {
    let tile = super::id_with(s, "catalog-tile-plugin-")?;
    s.click(&tile)?;
    s.wait_for("the areas to choose from", |st| {
        !st["destination"].is_null()
    })?;
    s.click(&format!("catalog-place-{area}"))
}

/// Ends the edit and waits for the plugins of the `count` areas to have drawn.
pub(crate) fn concluded(s: &mut Session, count: usize) -> Result<(), Failure> {
    s.click("edit-conclude")?;
    s.wait_for("what the plugin drew", |st| {
        !editing(st) && show(st, count, ["plugin", "shown"])
    })?;
    Ok(())
}

/// Waits for the plugin of `panel-form` to have written `text` back.
pub(crate) fn said(s: &mut Session, text: &str) -> Result<(), Failure> {
    let back = s.look_for(super::CONDITION, "what the plugin says back", |tree, _| {
        let mut all = tree["elements"].as_array()?.iter();
        let own = all.find(|own| own["id"] == "plugin-area-1-said")?;
        (own["name"] == text).then_some(())
    })?;
    back.ok_or_else(|| Failure::new(format!("the plugin did not say `{text}` back")))
}
