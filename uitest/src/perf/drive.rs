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

/// Waits for idle and for rest ([`quiet`]) and returns that reading, noting in `run` how far
/// apart the frames came meanwhile and when they did not stop.
pub fn at_rest(s: &mut Session, run: &mut Run, what: &str) -> Result<Stats, Failure> {
    run.pace_us = s.frame_pace()?;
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

/// Opens the folder `name` in the Explorer with a click on its row, and waits until its
/// entries are listed.
pub fn open_row(s: &mut Session, name: &str) -> Result<(), Failure> {
    let tree = s.tree()?;
    let row = element_named(&tree, "explorer-tree-row-", name)
        .ok_or_else(|| Failure::new(format!("the Explorer shows no {name}")))?;
    let rows = |st: &Value| st["explorer"]["rows"].as_array().map_or(0, Vec::len);
    let before = rows(&s.state()?);
    s.click(&row)?;
    s.wait_for(&format!("{name} listed"), |st| {
        st["explorer"]["busy"] == Value::Bool(false) && rows(st) > before
    })?;
    // The rows are on screen too.
    s.wait_idle()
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

/// The elements of `tree` whose id starts with `prefix`, in the answer's order.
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

/// How a scroll scenario follows its list.
#[derive(Clone, Copy, Debug)]
pub enum Follow {
    /// A list that lays out every one of its `count` rows (ids starting with `rows`): the
    /// first row's top edge gives the position and the last row's bottom edge the end, read
    /// from the tree.
    Rows { rows: &'static str, count: usize },
    /// A list that builds only its shown rows (`count` in all, ids starting with `rows`) and
    /// reports where it is in the state field `field` ([`Scrolled`]).
    State {
        field: &'static str,
        rows: &'static str,
        count: usize,
    },
    /// A list that builds only its shown rows, `count` in all, each as tall as the first, whose
    /// ids are `rows` and the row's number from 1: their places in the tree say where it is
    /// ([`even`]).
    Even { rows: &'static str, count: usize },
}

impl Follow {
    fn rows(self) -> &'static str {
        match self {
            Self::Rows { rows, .. } | Self::State { rows, .. } | Self::Even { rows, .. } => rows,
        }
    }
}

/// Where the pointer rests while a scroll scenario scrolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
    /// Over the list's centre, where the wheel turns: the row under it changes with each
    /// page.
    Centre,
    /// Over the list's scroll bar, right of its rows, so that no row is ever under it: the
    /// wheel still turns over the rows, and the pointer goes back to the bar before each
    /// step's frame ([`bar_rest`]).
    ScrollBar,
}

/// Where a list that builds only its shown rows is in its range, as the state reports it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scrolled {
    /// The rows it shows in all.
    pub rows: usize,
    /// The CSS pixels it is scrolled from the top, and the most it scrolls.
    pub top: f64,
    pub max: f64,
    /// The rows the last frame showed and built, from and to (exclusive).
    pub shown: (usize, usize),
    pub built: (usize, usize),
}

impl Scrolled {
    /// Reads it from the state field `value`; `None` when a part is missing or out of shape:
    /// a position that is negative, not finite or past the end, or ranges that are not the
    /// shown rows inside the built ones inside the rows.
    pub fn read(value: &Value) -> Option<Self> {
        let number = |key: &str| value[key].as_f64().filter(|n| n.is_finite() && *n >= 0.0);
        let index = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
        let range = |key: &str| {
            let (from, to) = (index(&value[key][0])?, index(&value[key][1])?);
            (from <= to && value[key].as_array()?.len() == 2).then_some((from, to))
        };
        let scrolled = Self {
            rows: index(&value["rows"])?,
            top: number("top")?,
            max: number("max")?,
            shown: range("shown")?,
            built: range("built")?,
        };
        let (shown, built) = (scrolled.shown, scrolled.built);
        let nested = built.0 <= shown.0 && shown.1 <= built.1 && built.1 <= scrolled.rows;
        // Within a pixel's rounding of the end.
        (nested && scrolled.top <= scrolled.max + 0.5).then_some(scrolled)
    }

    /// Whether the last frame showed the rows at its position: for rows `row` pixels tall,
    /// the first row shown is the one under the top edge, `floor(top / row)` (a top at a
    /// row's very start shows that row), and the frame showed at least one row.
    pub fn shows_its_place(&self, row: f64) -> bool {
        if !row.is_finite() || row <= 0.0 || self.shown.0 >= self.shown.1 {
            return false;
        }
        // Rounding may leave a top at a row's start a hair short of it.
        let under = ((self.top + 1e-6) / row).floor();
        under.is_finite() && under >= 0.0 && self.shown.0 == under as usize
    }
}

/// The state's field `field`, read as [`Scrolled`].
fn scrolled(s: &mut Session, field: &str) -> Result<Scrolled, Failure> {
    let state = s.state()?;
    Scrolled::read(&state[field]).ok_or_else(|| {
        Failure::new(format!(
            "the state's `{field}` does not say where the list is: {}",
            state[field]
        ))
    })
}

/// How far down the list in the box `list` is, whose rows are `row` pixels tall and have the id
/// `rows` and their number from 1, by those that `tree` has. `None` when they are not one under the
/// other, each at the place of its number within a pixel of rounding, or do not cover the box.
pub fn even(tree: &Value, rows: &str, list: [f64; 4], row: f64) -> Option<f64> {
    let mut there: Vec<(u32, f64, f64)> = Vec::new();
    for one in elements_with(tree, rows) {
        let number = one["id"].as_str()?.strip_prefix(rows)?;
        let [_, y, _, height] = rect(one)?;
        there.push((number.parse().ok()?, y, y + height));
    }
    there.sort_by_key(|(number, ..)| *number);
    let (first, last) = (there.first()?, there.last()?);
    let [_, top, _, height] = list;
    let down = f64::from(first.0.checked_sub(1)?) * row - (first.1 - top);
    let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
    let covers = first.1 <= top + 1.0 && last.2 >= top + height - 1.0;
    let placed = (first.0..).zip(&there).all(|(number, (own, from, to))| {
        let place = top + f64::from(number - 1) * row - down;
        *own == number && near(*from, place) && near(*to, place + row)
    });
    (covers && placed).then_some(down)
}

/// Where the pointer rests over the scroll bar of a list whose box is `list` and one of whose
/// rows is `row` (bounds `[x, y, width, height]`): the offset from the list's centre to the
/// middle of the gutter right of the rows, at the centre's height. `None` when the gutter is
/// narrower than 4 px.
pub fn bar_rest(list: [f64; 4], row: [f64; 4]) -> Option<(i32, i32)> {
    let (right, rows_end) = (list[0] + list[2], row[0] + row[2]);
    let gutter = right - rows_end;
    if !gutter.is_finite() || gutter < 4.0 {
        return None;
    }
    let x = (rows_end + gutter / 2.0 - (list[0] + list[2] / 2.0)).round();
    Some((x as i32, 0))
}

/// How far down the list is, by `follow`: the state's position, which the frame must have
/// shown ([`Scrolled::shows_its_place`] for rows `row` pixels tall), how far the row `mark` went
/// up, or where the rows of the list's box `list` are ([`even`]).
fn position(
    s: &mut Session,
    follow: Follow,
    list: [f64; 4],
    (mark, row): (&str, f64),
) -> Result<f64, Failure> {
    match follow {
        Follow::State { field, .. } => {
            let at = scrolled(s, field)?;
            if !at.shows_its_place(row) {
                return Err(Failure::new(format!(
                    "the list is {:.0} px down, but its last frame showed rows {}..{} of \
                     {row:.0} px, not the row there",
                    at.top, at.shown.0, at.shown.1
                )));
            }
            Ok(at.top)
        }
        Follow::Rows { .. } => bounds(&s.tree()?, mark).map(|b| -b[1]).ok_or_else(|| {
            Failure::new(format!("the row `{mark}` followed while scrolling is gone"))
        }),
        Follow::Even { rows, .. } => even(&s.tree()?, rows, list, row).ok_or_else(|| {
            Failure::new(format!(
                "the rows `{rows}`, of {row:.0} px each, do not cover their list in order"
            ))
        }),
    }
}

/// Scrolls the list in element `scroller` one page (the scroller's height) per wheel step,
/// the pointer resting at `pointer`: [`WARMUP`] steps set aside, then [`MEASURED`] steps,
/// down as far as the list allows and back up ([`numbers::scroll_plan`]), so no step goes
/// past an end, in wheel commands of at most [`STEPS_PER_COMMAND`] steps. After each one,
/// outside its samples, the list must have moved by exactly the pages scrolled
/// ([`numbers::moved_by_pages`]), as `follow` reads it, and a list that reports where it is
/// must have shown the rows there (its rows all as tall as its first one on screen), or the
/// run fails.
pub fn scroll(
    s: &mut Session,
    run: &mut Run,
    scroller: &str,
    follow: Follow,
    pointer: Pointer,
) -> Result<(), Failure> {
    // The frame read below and the list's report come after every change drawn.
    s.wait_idle()?;
    let tree = s.tree()?;
    let list = bounds(&tree, scroller)
        .ok_or_else(|| Failure::new(format!("`{scroller}` is not on screen")))?;
    let [_, top, _, height] = list;
    let rows = follow.rows();
    let recorded = elements_with(&tree, rows).count();
    let ids = tree["elements"].as_array().map_or(0, Vec::len);
    let mark = elements_with(&tree, rows)
        .find_map(|e| e["id"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| Failure::new(format!("no row whose id starts with `{rows}`")))?;
    // The rows' height: the first row's, in logical pixels, which are the list's CSS pixels
    // at the launches' zoom of 1.
    let row = bounds(&tree, &mark).map_or(0.0, |b| b[3]);
    let room = match follow {
        Follow::Rows { count, .. } => {
            if recorded < count {
                // The record of one frame's elements has a bound; past it, it starts over,
                // and the tree holds only the end of the frame.
                run.notes.push(format!(
                    "the frame's record of elements overflowed: the tree holds {recorded} of \
                     the {count} rows"
                ));
            } else {
                run.notes.push(format!(
                    "the frame's record of elements holds every row: {ids} ids in the frame, \
                     {recorded} of them rows"
                ));
            }
            let end = bottom_of(&tree, rows)
                .ok_or_else(|| Failure::new(format!("no row whose id starts with `{rows}`")))?;
            end - (top + height)
        }
        Follow::State { field, count, .. } => {
            let at = scrolled(s, field)?;
            if at.rows != count {
                return Err(Failure::new(format!(
                    "`{scroller}` shows {} rows where {count} were expected",
                    at.rows
                )));
            }
            run.notes.push(format!(
                "the list builds only its shown rows: rows {}..{} of {count} shown, {}..{} \
                 built; the frame records {recorded} rows among {ids} ids",
                at.shown.0, at.shown.1, at.built.0, at.built.1
            ));
            at.max - at.top
        }
        Follow::Even { count, .. } => {
            run.notes.push(format!(
                "the list builds only its shown rows: {recorded} of {count} in the frame, each \
                 {row:.0} px tall"
            ));
            count as f64 * row - height
        }
    };
    let rest = match pointer {
        Pointer::Centre => None,
        Pointer::ScrollBar => {
            let offset = bounds(&tree, &mark)
                .and_then(|row| bar_rest(list, row))
                .ok_or_else(|| Failure::new(format!("`{scroller}` shows no scroll bar")))?;
            run.notes.push(format!(
                "the pointer rests over the scroll bar, {} px right of the list's centre: the \
                 wheel turns over the rows and the pointer goes back to the bar before each \
                 step's frame, so no row is ever under it",
                offset.0
            ));
            Some(offset)
        }
    };
    let page = height.floor().max(0.0) as u32;
    let capacity = numbers::pages_within(room, page);
    let (warmup, measured) = numbers::scroll_plan(capacity, WARMUP, MEASURED)
        .ok_or_else(|| Failure::new(format!("`{scroller}` does not scroll by one page")))?;
    run.notes.push(format!(
        "a page is {page} px; {capacity} pages fit below the view; runs of pages {warmup:?} \
         set aside, then {measured:?}"
    ));
    let mut at = position(s, follow, list, (&mark, row))?;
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
                s.measure_wheel(scroller, delta, pages.unsigned_abs(), rest)
            })?;
            if aside {
                run.warmup_us.extend(samples);
            } else {
                run.samples_us.extend(samples);
            }
            let now = position(s, follow, list, (&mark, row))?;
            if !numbers::moved_by_pages(now - at, pages, page) {
                return Err(Failure::new(format!(
                    "{what}: the list moved {:.0} px where {:.0} px were expected; a step did \
                     not scroll a whole page",
                    now - at,
                    f64::from(pages) * f64::from(page)
                )));
            }
            at = now;
        }
    }
    Ok(())
}
