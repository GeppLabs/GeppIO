//! The timed scenarios. Each starts the optimised build on its own disposable profile (and
//! project, when it has one), reaches its state by element id and checks it in the state,
//! takes its samples between two `stats` readings at rest ([`drive::timed`]), checks that
//! the input did what the scenario says, and quits. A scenario that cannot reach its state
//! fails with the step that did not.
use std::{path::Path, thread, time::Duration};

use serde_json::Value;

use super::{MEASURED, Run, WARMUP, drive, fixtures, numbers};
use crate::{
    Failure,
    cases::{element_named, experience_code, id_with},
    launch::Launch,
    session::Session,
};

/// How long the rest scenarios (T7) count frames.
const REST: Duration = Duration::from_secs(10);
/// The character typed by the typing scenarios: one keystroke per repetition, so one step
/// per sample (`measure_text` refuses more).
const TYPED: &str = "a";
/// The launches of the start scenario (T4): one set aside, then ten.
const LAUNCHES: usize = 10;
/// The carets of the typing scenario at many carets: every `fn` of the document.
const CARETS: u64 = 1000;
/// The find widget's query in the typing scenario with the find widget open: the word at
/// the start of the document.
const QUERY: &str = "fn";

/// A project of generated files, opened through the Explorer.
fn project(prepare: crate::launch::Prepare) -> Launch {
    Launch {
        prepare: Some(prepare),
        ..Launch::PLAIN
    }
}

fn text_length(state: &Value) -> Result<u64, Failure> {
    state["documents"]["textLength"]
        .as_u64()
        .ok_or_else(|| Failure::new("the state gives no length of the active document"))
}

/// Where the keystrokes of a typing scenario go.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Typing {
    /// One caret at the start of the document.
    Plain,
    /// The same with the find widget open.
    Find,
    /// A caret at each of the document's 1,000 `fn`, each selected.
    Carets,
}

/// T1: a character typed at the start of the 1 MiB document, one keystroke per sample.
pub fn typing(executable: &Path) -> Result<Run, Failure> {
    typing_in(executable, Typing::Plain)
}

/// T1 with the find widget open.
pub fn typing_with_find(executable: &Path) -> Result<Run, Failure> {
    typing_in(executable, Typing::Find)
}

/// T1 at 1,000 carets.
pub fn typing_at_carets(executable: &Path) -> Result<Run, Failure> {
    typing_in(executable, Typing::Carets)
}

/// The find widget open with [`QUERY`] as its query.
fn find_open(state: &Value) -> bool {
    state["documents"]["find"] == "open" && state["documents"]["editor"]["findInputs"][0] == QUERY
}

fn typing_in(executable: &Path, typing: Typing) -> Result<Run, Failure> {
    let prepare = match typing {
        Typing::Carets => fixtures::carets,
        Typing::Plain | Typing::Find => fixtures::typing,
    };
    let mut run = Run::default();
    let mut s = drive::open(executable, project(prepare), &mut run)?;
    experience_code(&mut s)?;
    drive::open_folder(&mut s, 1)?;
    drive::open_document(&mut s, fixtures::DOCUMENT, 1)?;
    let editor = id_with(&mut s, "editor-left-")?;
    s.click(&editor)?;
    s.press("ctrl-home")?;
    let (carets, selected) = match typing {
        Typing::Plain => {
            run.notes
                .push("one caret at the start of the document, before its first `fn`".into());
            (1, 0)
        }
        Typing::Find => {
            s.press("ctrl-f")?;
            s.wait_for("the find widget open on `fn`", find_open)?;
            // The pointer gives the text the keys again; the caret goes back to the start.
            s.click(&editor)?;
            s.press("ctrl-home")?;
            run.notes.push(
                "the find widget open with the query `fn` (checked before and after the \
                 keystrokes), which the document holds 1,000 times; the keys in the text, one \
                 caret at its start"
                    .into(),
            );
            (1, 0)
        }
        Typing::Carets => {
            s.press("ctrl-shift-l")?;
            s.wait_for("1,000 carets", |st| {
                st["documents"]["editor"]["selections"] == CARETS
            })?;
            run.notes.push(
                "every `fn` selected (Ctrl+Shift+L): the first keystroke replaces the 1,000 \
                 selections, the others type at 1,000 carets"
                    .into(),
            );
            (CARETS, 2 * CARETS)
        }
    };
    let state = s.wait_for("the keys in the text", |st| {
        st["focus"] == "editor" && (typing != Typing::Find || find_open(st))
    })?;
    let length = text_length(&state)?;
    run.warmup_us = drive::timed(
        &mut s,
        &mut run,
        "keystrokes, set aside",
        numbers::KEYS_FIXED,
        |s| s.measure_text(TYPED, WARMUP),
    )?;
    run.samples_us = drive::timed(&mut s, &mut run, "keystrokes", numbers::KEYS_FIXED, |s| {
        s.measure_text(TYPED, MEASURED)
    })?;
    let expected = length + carets * u64::from(WARMUP + MEASURED) - selected;
    s.wait_for("every typed character in the document", |st| {
        st["documents"]["textLength"] == expected
    })?;
    if typing == Typing::Find {
        s.wait_for("the find widget still open on `fn`", find_open)?;
    }
    s.close()?;
    Ok(run)
}

/// T2: the Explorer with every folder of the project open, 4,096 rows with the project's own
/// (the node budget), scrolled one page per wheel step.
pub fn explorer_scroll(executable: &Path) -> Result<Run, Failure> {
    explorer_scroll_at(
        executable,
        fixtures::EXPLORER_NODES,
        fixtures::explorer_at_budget,
        drive::Pointer::Centre,
    )
}

/// T2 the same way at 1,024 rows.
pub fn explorer_scroll_1024(executable: &Path) -> Result<Run, Failure> {
    explorer_scroll_at(
        executable,
        fixtures::EXPLORER_SMALLER[0],
        fixtures::explorer_1024,
        drive::Pointer::Centre,
    )
}

/// T2 the same way at 2,048 rows.
pub fn explorer_scroll_2048(executable: &Path) -> Result<Run, Failure> {
    explorer_scroll_at(
        executable,
        fixtures::EXPLORER_SMALLER[1],
        fixtures::explorer_2048,
        drive::Pointer::Centre,
    )
}

/// T2 as at 4,096 rows, the pointer resting on the tree's scroll bar: no row comes under it
/// as the tree scrolls.
pub fn explorer_scroll_bar(executable: &Path) -> Result<Run, Failure> {
    explorer_scroll_at(
        executable,
        fixtures::EXPLORER_NODES,
        fixtures::explorer_at_budget,
        drive::Pointer::ScrollBar,
    )
}

/// The Explorer of the project `prepare` writes, `rows` rows with every folder open,
/// scrolled one page per wheel step, the pointer resting at `pointer`. The state lists the
/// first rows only, so the rows are counted by the tree's own report.
fn explorer_scroll_at(
    executable: &Path,
    rows: usize,
    prepare: crate::launch::Prepare,
    pointer: drive::Pointer,
) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut s = drive::open(executable, project(prepare), &mut run)?;
    experience_code(&mut s)?;
    drive::open_folder(&mut s, fixtures::EXPLORER_FOLDERS)?;
    // The last folder first: each one opens below the folders still to open.
    for index in (0..fixtures::EXPLORER_FOLDERS).rev() {
        let name = format!("d{index}");
        let tree = s.tree()?;
        let row = element_named(&tree, "explorer-tree-row-", &name)
            .ok_or_else(|| Failure::new(format!("the Explorer shows no {name}")))?;
        s.click(&row)?;
        // The state lists the first 256 rows only. They hold `dN`: the folders still closed
        // come first, in order, and the files of those already open follow them, as the
        // folders open from the last one up.
        s.wait_for(&format!("{name} open"), |st| {
            st["explorer"]["busy"] == Value::Bool(false)
                && st["explorer"]["rows"].as_array().is_some_and(|rows| {
                    rows.iter()
                        .any(|r| r[0] == name.as_str() && r[3] == Value::Bool(true))
                })
        })?;
    }
    // A row per node: the project's, its folders' and their files'.
    s.wait_for(&format!("{rows} rows"), |st| {
        st["explorer"]["error"].is_null() && st[EXPLORER_TREE]["rows"] == rows
    })?;
    run.notes.push(format!(
        "{rows} rows: the project, its 8 folders open and their files"
    ));
    let follow = drive::Follow::State {
        field: EXPLORER_TREE,
        rows: "explorer-tree-row-",
        count: rows,
    };
    drive::scroll(&mut s, &mut run, "explorer-tree", follow, pointer)?;
    s.close()?;
    Ok(run)
}

/// The state's field that says where the Explorer's tree is in its range.
const EXPLORER_TREE: &str = "explorerTree";

/// The results the search keeps.
const RESULTS: usize = 1000;

/// T2: the project search's 1,000 results, scrolled one page per wheel step.
pub fn search_scroll(executable: &Path) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut s = drive::open(executable, project(fixtures::search), &mut run)?;
    experience_code(&mut s)?;
    drive::open_folder(&mut s, 25)?;
    s.click("code-activity-search")?;
    s.wait_for("the Search activity", |st| st["codeActivity"] == "search")?;
    s.click("code-search-query")?;
    s.type_text(fixtures::NEEDLE)?;
    s.press("enter")?;
    let state = s.wait_for("1,000 results", |st| {
        matches!(
            st["projectSearch"]["status"].as_str(),
            Some("complete" | "partial")
        ) && st["projectSearch"]["results"] == RESULTS
    })?;
    run.notes.push(format!(
        "{} matches in the project; the search ended `{}` with {} results",
        fixtures::SEARCH_MATCHES,
        state["projectSearch"]["status"].as_str().unwrap_or("?"),
        state["projectSearch"]["results"]
    ));
    let follow = drive::Follow::Rows {
        rows: "code-search-result-",
        count: RESULTS,
    };
    drive::scroll(
        &mut s,
        &mut run,
        "code-search-scroll",
        follow,
        drive::Pointer::Centre,
    )?;
    s.close()?;
    Ok(run)
}

/// The widget T3 drags, by its heading: the first of Main's sample widgets.
const DRAGGED: &str = "summary";
/// The distance of each move of the drag, in logical pixels, as in the budget's 400 px in
/// 40 steps.
const DRAG_STEP: i32 = 10;

/// The placement `[id, area, x, y, width, height]` of widget `id` in `state`: its area and
/// its left and right edges.
fn placement(state: &Value, id: &str) -> Option<(String, f64, f64)> {
    let entry = state["placements"]
        .as_array()?
        .iter()
        .find(|p| p[0] == id)?;
    let x = entry[2].as_f64()?;
    Some((entry[1].as_str()?.to_owned(), x, x + entry[4].as_f64()?))
}

/// T3: in Edit with the sample widgets (four in Main, two in the Sidebar, one in the
/// Bottom panel), the first widget of Main dragged to the right by its heading, 10 px per
/// move: 5 moves set aside, then 50 measured, in one gesture. Afterwards the widget must
/// have moved right and stayed within Main; what Edit still shows (its toast, a flight) is
/// noted.
pub fn widget_drag(executable: &Path) -> Result<Run, Failure> {
    let launch = Launch {
        hooks: &[("GEPPIO_TEST_SAMPLES", "1")],
        ..Launch::PLAIN
    };
    let mut run = Run::default();
    let mut s = drive::open(executable, launch, &mut run)?;
    s.click("edit-layout")?;
    s.wait_for("edit mode", |st| st["editing"] == Value::Bool(true))?;
    s.click("catalog-toggle")?;
    let before = s.wait_for("the catalog closed", |st| st["open"] == Value::Bool(false))?;
    let (_, from, _) = placement(&before, DRAGGED)
        .ok_or_else(|| Failure::new(format!("no placement of `{DRAGGED}`")))?;
    let moves = (WARMUP + MEASURED) as i32;
    let path: Vec<(i32, i32)> = (1..=moves).map(|i| (i * DRAG_STEP, 0)).collect();
    let heading = format!("heading-{DRAGGED}");
    let mut samples = drive::timed(&mut s, &mut run, "one drag", numbers::DRAG_FIXED, |s| {
        s.measure_drag(&heading, &path)
    })?;
    run.samples_us = samples.split_off((WARMUP as usize).min(samples.len()));
    run.warmup_us = samples;
    let after = s.state()?;
    let main = after["ports"]["main"][2].as_f64();
    match (placement(&after, DRAGGED), main) {
        (Some((area, to, right)), Some(width))
            if area == "main" && to > from && right <= width + 0.5 =>
        {
            run.notes.push(format!(
                "`{heading}` dragged {} px to the right in {moves} moves of {DRAG_STEP} px, the \
                 first {WARMUP} set aside; the widget moved from x {from:.0} to x {to:.0} \
                 within Main ({width:.0} px wide); Edit then showed toast {} and flight {}",
                moves * DRAG_STEP,
                after["toast"],
                after["flight"]
            ));
        }
        (placed, _) => {
            return Err(Failure::new(format!(
                "the drag of `{heading}` did not move the widget right within Main: from x \
                 {from:.0} to {placed:?}, Main {main:?} px wide"
            )));
        }
    }
    s.close()?;
    Ok(run)
}

/// T4: start to first paint (`first_paint_us`, from the start of `main`) of one launch set
/// aside and ten measured, each on a new empty profile. Beside it, the time from the
/// creation of the process to the channel's first line, which is an outer bound of the first
/// paint only in the launches whose first paint had happened when that line came (read with
/// `stats` right after it).
pub fn start(executable: &Path) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut ready = Vec::new();
    let mut ready_aside = Vec::new();
    let mut painted_first = 0;
    for launch in 0..=LAUNCHES {
        let mut s = drive::open(executable, Launch::PLAIN, &mut run)?;
        let ready_us = u64::try_from(s.ready_after().as_micros()).unwrap_or(u64::MAX);
        let at_ready = s.stats()?;
        let first = match at_ready.first_paint_us {
            Some(first) => Some(first),
            None => {
                s.wait_idle()?;
                s.stats()?.first_paint_us
            }
        };
        s.close()?;
        let first = first.ok_or_else(|| Failure::new("no first paint after an idle wait"))?;
        if launch == 0 {
            run.warmup_us.push(first);
            ready_aside.push(ready_us);
        } else {
            run.samples_us.push(first);
            ready.push(ready_us);
            painted_first += u64::from(at_ready.first_paint_us.is_some());
        }
    }
    run.readings.push(("ready_line_us", ready));
    run.readings.push(("ready_line_set_aside_us", ready_aside));
    run.readings
        .push(("painted_before_ready_line", vec![painted_first]));
    let bound = if painted_first == LAUNCHES as u64 {
        "in every launch".to_owned()
    } else {
        format!(
            "only in {painted_first} of the {LAUNCHES} launches (the others had not painted \
             when the line came)"
        )
    };
    run.notes.push(format!(
        "samples: from the start of `main` to the end of the first frame's painting; \
         ready_line_us: from just before the process was created to the channel's first \
         line, an outer bound of the first paint {bound}"
    ));
    Ok(run)
}

fn memory(s: &mut Session, run: &mut Run) -> Result<(), Failure> {
    let stats = drive::at_rest(s, run, "before the memory was read")?;
    run.readings
        .push(("private_bytes", vec![stats.private_bytes]));
    run.readings
        .push(("working_set_bytes", vec![stats.working_set_bytes]));
    Ok(())
}

/// T5: the process's memory at rest, the empty Workbench.
pub fn memory_empty(executable: &Path) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut s = drive::open(executable, Launch::PLAIN, &mut run)?;
    memory(&mut s, &mut run)?;
    s.close()?;
    Ok(run)
}

/// T5: the process's memory at rest, GeppIO Code with a project and two open documents of
/// 1 MiB each.
pub fn memory_documents(executable: &Path) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut s = drive::open(executable, project(fixtures::two_documents), &mut run)?;
    experience_code(&mut s)?;
    drive::open_folder(&mut s, 2)?;
    drive::open_document(&mut s, "a.rs", 1)?;
    drive::open_document(&mut s, "b.rs", 2)?;
    memory(&mut s, &mut run)?;
    s.close()?;
    Ok(run)
}

/// The frames drawn in [`REST`] at rest, by two `stats` readings, into `run`.
fn frames_at_rest(s: &mut Session, run: &mut Run) -> Result<(), Failure> {
    let before = drive::at_rest(s, run, "before the time at rest")?;
    thread::sleep(REST);
    let after = s.stats()?;
    run.readings
        .push(("frames", vec![after.frames.saturating_sub(before.frames)]));
    run.readings.push(("seconds", vec![REST.as_secs()]));
    Ok(())
}

/// T7 on the empty Workbench, the focus on its root where the window puts it at start (no
/// caret, so no blink) and no pointer input ever.
fn rest_on_workbench(executable: &Path, reduced_motion: bool) -> Result<Run, Failure> {
    let launch = Launch {
        reduced_motion,
        ..Launch::PLAIN
    };
    let mut run = Run::default();
    let mut s = drive::open(executable, launch, &mut run)?;
    s.wait_for("the focus on the root", |st| st["focus"] == "root")?;
    frames_at_rest(&mut s, &mut run)?;
    s.close()?;
    run.notes.push(format!(
        "the empty Workbench, the focus on its root (checked), no pointer input, reduced \
         motion {}",
        if reduced_motion { "on" } else { "off" }
    ));
    Ok(run)
}

/// T7: the frames the empty Workbench draws in 10 s at rest, reduced motion on.
pub fn rest(executable: &Path) -> Result<Run, Failure> {
    rest_on_workbench(executable, true)
}

/// T7: the same with reduced motion off.
pub fn rest_with_motion(executable: &Path) -> Result<Run, Failure> {
    rest_on_workbench(executable, false)
}

/// T7: GeppIO Code with a small project open (its tree listed), reduced motion off: the
/// frames drawn in 10 s at rest. The pointer rests where the last click left it and the
/// focus where that click put it; both are noted.
pub fn rest_in_code(executable: &Path) -> Result<Run, Failure> {
    let launch = Launch {
        prepare: Some(fixtures::small),
        reduced_motion: false,
        ..Launch::PLAIN
    };
    let mut run = Run::default();
    let mut s = drive::open(executable, launch, &mut run)?;
    experience_code(&mut s)?;
    drive::open_folder(&mut s, fixtures::SMALL_ENTRIES)?;
    let state = s.state()?;
    frames_at_rest(&mut s, &mut run)?;
    s.close()?;
    run.notes.push(format!(
        "GeppIO Code with a small project, reduced motion off; the focus {}, the pointer \
         where the click on `explorer-pick` left it",
        state["focus"]
    ));
    Ok(run)
}
