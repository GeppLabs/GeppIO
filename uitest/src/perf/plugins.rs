//! The scenarios of the areas of plugins, with the test plugins that the build holds
//! (`GEPPIO_TEST_PLUGINS`): a key in a field and a step of the wheel in a list that a plugin drew,
//! which GeppIO answers without waiting for it; the time from a press to the frame with what the
//! plugin answered; and the way back from GeppIO Code to two widgets of plugins.
use std::path::Path;

use super::{MEASURED, Run, WARMUP, drive, numbers, shown};
use crate::{
    Failure,
    cases::{experience_code, plugins},
    launch::Launch,
    session::Session,
};

/// The character typed: one keystroke per sample.
const TYPED: &str = "a";
/// The field, the button and the list of the form of `panel-form`, the first area of the window.
const FIELD: &str = "plugin-area-1-note";
const SAY: &str = "plugin-area-1-say";
const LIST: &str = "plugin-area-1-rows";
/// How the ids of the list's rows begin, before their number from 1, and how many it has.
const ROWS: &str = "plugin-area-1-rows-row-";
const COUNT: usize = 500;
/// The frame that shows what a plugin drew, as `since_input` calls it.
const PLUGIN: &str = "plugin";

/// Two plugins with a widget each.
const BOTH: Launch = Launch {
    hooks: &[("GEPPIO_TEST_PLUGINS", "panel-form,long-names")],
    ..Launch::PLAIN
};

/// Starts the application with the form in Main, drawn by its plugin.
fn form(executable: &Path, run: &mut Run) -> Result<Session, Failure> {
    let mut s = drive::open(executable, plugins::FORM_LAUNCH, run)?;
    plugins::edits(&mut s, &["form"], "desenvolvimento")?;
    plugins::puts(&mut s, "main")?;
    plugins::concluded(&mut s, 1)?;
    Ok(s)
}

/// T1 in a plugin's field: the plugin is told of each change meanwhile, and at the end must have
/// been told of the last one.
pub fn typing(executable: &Path) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut s = form(executable, &mut run)?;
    s.click(FIELD)?;
    let keys = numbers::KEYS_FIXED;
    run.warmup_us = drive::timed(&mut s, &mut run, "keystrokes, set aside", keys, |s| {
        s.measure_text(TYPED, WARMUP)
    })?;
    run.samples_us = drive::timed(&mut s, &mut run, "keystrokes", keys, |s| {
        s.measure_text(TYPED, MEASURED)
    })?;
    s.click(SAY)?;
    plugins::said(&mut s, &TYPED.repeat((WARMUP + MEASURED) as usize))?;
    run.notes.push(
        "one keystroke at a time in the field of a plugin's form, over a list of 500 rows; the \
         plugin is told of the changes, draws nothing for them, and said the whole text back at \
         the end"
            .into(),
    );
    s.close()?;
    Ok(run)
}

/// T2 in a plugin's list, of rows of one height, the pointer over them.
pub fn scroll(executable: &Path) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut s = form(executable, &mut run)?;
    let follow = drive::Follow::Even {
        rows: ROWS,
        count: COUNT,
    };
    drive::scroll(&mut s, &mut run, LIST, follow, drive::Pointer::Centre)?;
    s.close()?;
    Ok(run)
}

/// Per sample, a character more in the field, then the button that has the plugin say back what the
/// field holds, with the window at rest: the time from that press to the end of the first frame with
/// what the plugin wrote.
pub fn answer(executable: &Path) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut s = form(executable, &mut run)?;
    for index in 0..shown::ASIDE + shown::MEASURED {
        s.click(FIELD)?;
        s.type_text(TYPED)?;
        drive::at_rest(&mut s, &mut run, "before the press")?;
        s.click(SAY)?;
        let reached = shown::shown(&mut s, PLUGIN)?;
        plugins::said(&mut s, &TYPED.repeat(index + 1))?;
        shown::sample(&mut run, index, &reached);
    }
    run.notes.push(
        "samples from the press of a button in a plugin's form to the end of the first frame \
         painted after the window took the one value that the plugin changed for it"
            .into(),
    );
    s.close()?;
    Ok(run)
}

/// Per sample, GeppIO Code in front of two widgets of two plugins, then the Workbench again, from
/// rest: the time from that click to the end of the first frame with both of them.
pub fn back(executable: &Path) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut s = drive::open(executable, BOTH, &mut run)?;
    plugins::edits(&mut s, &["form", "notes"], "desenvolvimento")?;
    plugins::puts(&mut s, "main")?;
    plugins::shelf(&mut s, "anotacoes")?;
    plugins::puts(&mut s, "sidebar")?;
    plugins::concluded(&mut s, 2)?;
    for index in 0..shown::ASIDE + shown::MEASURED {
        experience_code(&mut s)?;
        s.wait_for("both widgets out of view", |st| {
            plugins::show(st, 2, [PLUGIN, "hidden"])
        })?;
        drive::at_rest(&mut s, &mut run, "before the way back")?;
        s.click("app-workbench")?;
        let reached = shown::shown(&mut s, PLUGIN)?;
        s.wait_for("both widgets as they were", |st| {
            st["experience"] == "workbench" && plugins::show(st, 2, [PLUGIN, "shown"])
        })?;
        shown::sample(&mut run, index, &reached);
    }
    run.notes.push(
        "samples from the click that leaves GeppIO Code to the end of the first frame of the \
         Workbench, with a plugin's form in Main and another plugin's line in the Sidebar as they \
         were left; what the plugins draw as they hear that they show again comes after it"
            .into(),
    );
    s.close()?;
    Ok(run)
}
