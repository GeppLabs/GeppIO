//! What the timed scenarios share: a session on the optimised build, one timed command
//! between two `stats` readings taken at rest, opening the project and its documents, and
//! scrolling a list inside its range.
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use super::{MEASURED, Run, Timed, WARMUP, numbers};
use crate::{
    Failure,
    cases::element_named,
    launch::Launch,
    measuring::{Samples, Stats},
    session::{Recording, Session},
};

/// How long the frame count must stay the same before a `stats` reading counts as taken at
/// rest: longer than the application's known delayed work after an input (the editor's
/// highlights 50 ms after a caret moves, a tooltip 500 ms after the pointer stops, the
/// project memory 600 ms after a caret moves).
pub const QUIET: Duration = Duration::from_millis(700);
/// The longest wait for that rest; past it the reading is taken anyway and the run says so.
const QUIET_LIMIT: Duration = Duration::from_secs(10);
/// How often `stats` is read while waiting for rest (it draws nothing).
const POLL: Duration = Duration::from_millis(50);

/// The most steps of one timed command: far below what the channel's 60 s limit allows,
/// even for a step a hundred times slower than today's slowest.
pub const STEPS_PER_COMMAND: u32 = 10;

/// What an application starts with under `launch`, as a result records it: the window's
/// content size, the interface scale, theme and language, reduced motion and the further
/// test hooks set (by name).
pub fn conditions(launch: &Launch) -> Value {
    let hooks: Vec<&str> = launch.hooks.iter().map(|(name, _)| *name).collect();
    serde_json::json!({
        "size": crate::launch::SIZE,
        "zoom": launch.zoom,
        "theme": launch.theme,
        "language": launch.language.hook(),
        "reduced_motion": launch.reduced_motion,
        "hooks": hooks,
    })
}

/// Starts `executable` under `launch` for a scenario, recording the launch in `run`: no
/// snapshot is recorded.
pub fn open(executable: &Path, launch: Launch, run: &mut Run) -> Result<Session, Failure> {
    run.launch = conditions(&launch);
    Session::open(executable, launch, Recording::none())
}

/// What the state says is still in flight: the features with an operation running (the
/// Explorer, the documents, Git, the data folder's writes) and a project search that has not
/// ended, as the channel's idle wait reads them.
pub fn busy(state: &Value) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = [
        ("explorer", "explorer"),
        ("documents", "documents"),
        ("git", "git"),
        ("writes", "writes"),
    ]
    .into_iter()
    .filter(|(key, _)| state[*key]["busy"] == Value::Bool(true))
    .map(|(_, name)| name)
    .collect();
    if matches!(
        state["projectSearch"]["status"].as_str(),
        Some("starting" | "running" | "canceling")
    ) {
        found.push("search");
    }
    found
}

/// Reads `stats` until the frame count has not changed for [`QUIET`], for at most
/// [`QUIET_LIMIT`]: the last reading, how long it waited, and whether the frames stopped.
pub fn quiet(s: &mut Session) -> Result<(Stats, Duration, bool), Failure> {
    let started = Instant::now();
    let mut last = s.stats()?;
    let mut since = Instant::now();
    loop {
        thread::sleep(POLL);
        let now = s.stats()?;
        if now.frames != last.frames {
            since = Instant::now();
        } else if since.elapsed() >= QUIET {
            return Ok((now, started.elapsed(), true));
        }
        last = now;
        if started.elapsed() >= QUIET_LIMIT {
            return Ok((last, started.elapsed(), false));
        }
    }
}

/// Waits for idle and for rest ([`quiet`]) and returns that reading, noting in `run` when
/// the frames did not stop.
pub fn at_rest(s: &mut Session, run: &mut Run, what: &str) -> Result<Stats, Failure> {
    s.wait_idle()?;
    let (stats, waited, still) = quiet(s)?;
    if !still {
        run.notes.push(format!(
            "the window still drew after {:.1} s {what}",
            waited.as_secs_f64()
        ));
    }
    Ok(stats)
}

/// Runs one timed command between two readings at rest: `wait_idle`, rest, `stats`,
/// `command`, rest (no idle wait, which draws), `stats`. Nothing runs inside the command but
/// the command. The command and its frames are recorded in `run` ([`Timed`]); `fixed` is the
/// frames its own pointer moves draw outside its samples ([`numbers::WHEEL_FIXED`],
/// [`numbers::DRAG_FIXED`]). A frame drawn later than [`QUIET`] after the one before it
/// falls between two commands, so the frames of the application's own accord are a lower
/// bound; the state read after the second reading (it draws nothing) notes what was still
/// in flight. Returns the samples.
pub fn timed(
    s: &mut Session,
    run: &mut Run,
    what: &str,
    fixed: u64,
    command: impl FnOnce(&mut Session) -> Result<Samples, Failure>,
) -> Result<Vec<u64>, Failure> {
    let before = at_rest(s, run, &format!("before {what}"))?;
    let samples = command(s)?;
    let (after, settled, still) = quiet(s)?;
    if !still {
        run.notes.push(format!(
            "the window still drew {:.1} s after {what}",
            settled.as_secs_f64()
        ));
    }
    let in_flight = busy(&s.state()?);
    if !in_flight.is_empty() {
        run.notes.push(format!(
            "still in flight after {what}: {}",
            in_flight.join(", ")
        ));
    }
    let steps = samples.samples_us.len() as u64;
    run.commands.push(Timed {
        what: what.to_owned(),
        steps,
        painted: samples.painted,
        frames: after.frames.saturating_sub(before.frames),
        fixed,
        own: numbers::own_frames(before.frames, after.frames, steps, samples.painted, fixed),
        settled_ms: u64::try_from(settled.as_millis()).unwrap_or(u64::MAX),
    });
    Ok(samples.samples_us)
}

/// Opens the case's project through "Abrir pasta" (the test hook answers the folder picker)
/// and waits until the Explorer lists the `entries` of its folder below the folder's own row,
/// and for the first Git check of the folder to end.
pub fn open_folder(s: &mut Session, entries: usize) -> Result<(), Failure> {
    let rows = entries + 1;
    s.click("explorer-pick")?;
    s.wait_for(&format!("the project's {entries} entries"), |st| {
        !st["project"].is_null()
            && st["explorer"]["busy"] == Value::Bool(false)
            && st["explorer"]["rows"]
                .as_array()
                .is_some_and(|r| r.len() == rows)
    })?;
    s.wait_for("the first Git check of the folder", |st| {
        st["git"]["busy"] == Value::Bool(false)
            && (st["git"]["repo"] == Value::Bool(true) || !st["git"]["error"].is_null())
    })?;
    Ok(())
}

/// Opens the project's file `name` from the Explorer and waits until it is the active one of
/// `open` documents.
pub fn open_document(s: &mut Session, name: &str, open: usize) -> Result<(), Failure> {
    let tree = s.tree()?;
    let row = element_named(&tree, "explorer-tree-row-", name)
        .ok_or_else(|| Failure::new(format!("the Explorer shows no {name}")))?;
    s.click(&row)?;
    s.wait_for(&format!("{name} open"), |st| {
        st["documents"]["active"] == name
            && st["documents"]["busy"] == Value::Bool(false)
            && st["documents"]["tabs"]
                .as_array()
                .is_some_and(|tabs| tabs.len() == open)
    })?;
    Ok(())
}

/// The bounds `[x, y, width, height]` of one element of a tree.
fn rect(element: &Value) -> Option<[f64; 4]> {
    let b = element["bounds"].as_array()?;
    let at = |i: usize| b.get(i).and_then(Value::as_f64);
    Some([at(0)?, at(1)?, at(2)?, at(3)?])
}

/// The elements of `tree` whose id starts with `prefix`, in paint order.
fn elements_with<'a>(tree: &'a Value, prefix: &'a str) -> impl Iterator<Item = &'a Value> {
    tree["elements"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(move |e| e["id"].as_str().is_some_and(|id| id.starts_with(prefix)))
}

/// The bounds `[x, y, width, height]` of element `id` in `tree`.
pub fn bounds(tree: &Value, id: &str) -> Option<[f64; 4]> {
    tree["elements"]
        .as_array()?
        .iter()
        .find(|e| e["id"] == id)
        .and_then(rect)
}

/// The lowest bottom edge of the elements whose id starts with `prefix`.
pub fn bottom_of(tree: &Value, prefix: &str) -> Option<f64> {
    elements_with(tree, prefix)
        .filter_map(rect)
        .map(|[_, y, _, h]| y + h)
        .reduce(f64::max)
}

/// A run of `pages` (signed) cut into wheel commands of at most [`STEPS_PER_COMMAND`]
/// steps each, in the same direction.
pub fn commands(pages: i32) -> Vec<i32> {
    let most = STEPS_PER_COMMAND as i32;
    let mut left = pages.abs();
    let mut cut = Vec::new();
    while left > 0 {
        let step = left.min(most);
        cut.push(step * pages.signum());
        left -= step;
    }
    cut
}

/// The top edge of row `mark`, read from a new tree.
fn top_of(s: &mut Session, mark: &str) -> Result<f64, Failure> {
    bounds(&s.tree()?, mark)
        .map(|b| b[1])
        .ok_or_else(|| Failure::new(format!("the row `{mark}` followed while scrolling is gone")))
}

/// Scrolls the list in element `scroller`, whose `count` rows have ids starting with `rows`,
/// one page (the scroller's height) per wheel step: [`WARMUP`] steps set aside, then
/// [`MEASURED`] steps, down as far as the list allows and back up
/// ([`numbers::scroll_plan`]), so no step goes past an end, in wheel commands of at most
/// [`STEPS_PER_COMMAND`] steps. After each one, outside its samples, a row must have moved
/// by exactly the pages scrolled, or the run fails.
pub fn scroll(
    s: &mut Session,
    run: &mut Run,
    scroller: &str,
    rows: &str,
    count: usize,
) -> Result<(), Failure> {
    let tree = s.tree()?;
    let [_, top, _, height] = bounds(&tree, scroller)
        .ok_or_else(|| Failure::new(format!("`{scroller}` is not on screen")))?;
    let recorded = elements_with(&tree, rows).count();
    if recorded < count {
        // The record of one frame's elements has a bound; past it, it starts over, and the
        // tree holds only the end of the frame. Its last rows are enough to measure the
        // range and follow a row, but every draw of this state records them all.
        run.notes.push(format!(
            "the frame's record of elements overflowed: the tree holds {recorded} of the \
             {count} rows, and every draw of this state records more ids than the record keeps"
        ));
    } else {
        let ids = tree["elements"].as_array().map_or(0, Vec::len);
        run.notes.push(format!(
            "the frame's record of elements holds every row: {ids} ids in the frame, \
             {recorded} of them rows"
        ));
    }
    let end = bottom_of(&tree, rows)
        .ok_or_else(|| Failure::new(format!("no row whose id starts with `{rows}`")))?;
    let page = height.floor().max(0.0) as u32;
    let capacity = numbers::pages_within(end - (top + height), page);
    let (warmup, measured) = numbers::scroll_plan(capacity, WARMUP, MEASURED)
        .ok_or_else(|| Failure::new(format!("`{scroller}` does not scroll by one page")))?;
    let mark = elements_with(&tree, rows)
        .find_map(|e| e["id"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| Failure::new("no row to follow"))?;
    run.notes.push(format!(
        "a page is {page} px; {capacity} pages fit below the view; runs of pages {warmup:?} \
         set aside, then {measured:?}"
    ));
    let mut at = top_of(s, &mark)?;
    let phases = [(warmup, true), (measured, false)];
    for (runs, aside) in phases {
        for pages in runs.into_iter().flat_map(commands) {
            let what = format!(
                "{} pages {}{}",
                pages.abs(),
                if pages > 0 { "down" } else { "up" },
                if aside { ", set aside" } else { "" }
            );
            let delta = (0, -(page as i32) * pages.signum());
            let samples = timed(s, run, &what, numbers::WHEEL_FIXED, |s| {
                s.measure_wheel(scroller, delta, pages.unsigned_abs())
            })?;
            if aside {
                run.warmup_us.extend(samples);
            } else {
                run.samples_us.extend(samples);
            }
            let now = top_of(s, &mark)?;
            let expected = -f64::from(pages) * f64::from(page);
            if ((now - at) - expected).abs() > 1.0 {
                return Err(Failure::new(format!(
                    "{what}: the list moved {:.0} px where {expected:.0} px were expected; a \
                     step did not scroll a whole page",
                    now - at
                )));
            }
            at = now;
        }
    }
    Ok(())
}
