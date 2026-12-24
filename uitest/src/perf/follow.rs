//! What another program does while the window is at rest: it writes the file of an open tab, or
//! changes a folder that the Explorer shows unfolded. The longest that the change holds the
//! interface's thread in one piece, when the application has it, and when a frame shows it.
//!
//! No input begins this, so the application's own clock (`stats`' `since_input`) cannot time it:
//! the runner is the other program, asks one question after the other and times the answers. An
//! answer that takes long is that thread at work.
use std::{
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use super::{Run, drive, explorer, fixtures, shown};
use crate::{
    Failure,
    cases::{experience_code, id_with},
    launch::{Launch, Prepare},
    measuring::Reached,
    session::Session,
};

/// The least time between two changes.
const REST: Duration = Duration::from_millis(1_500);
/// A tab waits before it takes the next text, 50 times what the last one took in all its pieces.
/// The next write comes after this many times the longest of them, so that no sample has that wait.
const PAUSE: u32 = 100;
/// A folder of the tree rests 10 times what its last look took, and at most 30 s (`SHARE` and
/// `LONGEST` in `src/geppio-core/src/explorer/follow.rs`). The next change comes after so many
/// times all that the last one took to come, so that no sample has that wait either.
const SHARE: u32 = 10;
const LONGEST: Duration = Duration::from_secs(31);
/// How long the answers are timed after the frame with the change.
const AFTER: Duration = Duration::from_millis(300);
/// How long a change may take to be shown.
const LIMIT: Duration = Duration::from_secs(20);

/// The changes of the tree that a run measures, to know the worst of them.
pub const CHANGES: usize = 20;
/// The files that another program makes in one go, in a folder that shows and in one that does
/// not.
const BURST: usize = 10_000;

/// A Rust file of 1 KiB, in the tab on screen.
pub fn small(executable: &Path) -> Result<Run, Failure> {
    written(executable, fixtures::followed_small)
}

/// The same with a file of 1,040,000 bytes and 30,000 lines.
pub fn large(executable: &Path) -> Result<Run, Failure> {
    written(executable, fixtures::followed_large)
}

/// Per sample, the file gets a text that is a few characters longer or shorter than the one
/// before, while the window is at rest: the longest that a question waited for its answer.
fn written(executable: &Path, prepare: Prepare) -> Result<Run, Failure> {
    let launch = Launch {
        prepare: Some(prepare),
        reduced_motion: false,
        ..Launch::PLAIN
    };
    let mut run = Run::default();
    let mut s = drive::open(executable, launch, &mut run)?;
    experience_code(&mut s)?;
    drive::open_folder(&mut s, 1)?;
    drive::open_document(&mut s, fixtures::FOLLOWED, 1)?;
    let path = file(&s, fixtures::FOLLOWED)?;
    let text = std::fs::read_to_string(&path).map_err(|e| Failure::new(e.to_string()))?;
    let mut pause = REST;
    for index in 0..shown::ASIDE + shown::MEASURED {
        // The longest frame counts from this input and has its own, and the tab has no caret that
        // blinks.
        s.click("document-tab-1")?;
        thread::sleep(pause);
        drive::at_rest(&mut s, &mut run, "before the write")?;
        let next = format!("{text}// {}\n", "x".repeat(1 + index % 2 * 7));
        let before = length(&s.state()?);
        let write = || std::fs::write(&path, &next);
        let other = |state: &Value| length(state) != before;
        let (held, reached) = follow(&mut s, "the text", write, other)?;
        pause = REST.max(held * PAUSE);
        if index < shown::ASIDE {
            run.warmup_us.push(micros(held));
        } else {
            run.samples_us.push(micros(held));
            shown::read_reached(&mut run, ["frame_us", "state_us"], &reached);
            shown::read(&mut run, "longest_frame_us", reached.longest_frame_us);
        }
    }
    run.notes.push(
        "the file of the open tab written by the runner, at rest; samples: the longest that the \
         application left one question unanswered until 0.3 s after the first frame with the text; \
         from the end of the write, `state_us` to the state with the text, `frame_us` to that \
         frame"
            .to_owned(),
    );
    s.close()?;
    Ok(run)
}

/// Does `act`, as another program, and asks until the state says that it `came` and a frame was
/// painted since: the longest that a question waited, and when `what` was there and shown, from
/// the end of `act`.
fn follow(
    s: &mut Session,
    what: &str,
    act: impl FnOnce() -> std::io::Result<()>,
    came: impl Fn(&Value) -> bool,
) -> Result<(Duration, Reached), Failure> {
    let drawn = s.stats()?.frames;
    act().map_err(|e| Failure::new(format!("{what}: {e}")))?;
    let done = Instant::now();
    let mut held = Duration::ZERO;
    let mut taken = None;
    let (shown, frames) = loop {
        if taken.is_none() {
            let asked = Instant::now();
            let state = s.state()?;
            held = held.max(asked.elapsed());
            taken = came(&state).then(|| done.elapsed());
        }
        let asked = Instant::now();
        let frames = s.stats()?.frames;
        held = held.max(asked.elapsed());
        if taken.is_some() && frames != drawn {
            break (done.elapsed(), frames - drawn);
        }
        if done.elapsed() > LIMIT {
            return Err(Failure::new(format!(
                "{what} did not show within {} s",
                LIMIT.as_secs()
            )));
        }
    };
    while done.elapsed() < shown + AFTER {
        let asked = Instant::now();
        s.stats()?;
        held = held.max(asked.elapsed());
    }
    let since = s
        .since_input()?
        .ok_or_else(|| Failure::new("no input to count the frames from"))?;
    let reached = Reached {
        us: micros(shown),
        noted_us: taken.map(micros),
        frames,
        longest_frame_us: since.longest_frame_us,
    };
    Ok((held, reached))
}

/// How many characters the tab on screen has.
fn length(state: &Value) -> Option<u64> {
    state["documents"]["textLength"].as_u64()
}

/// The project's file or folder `name`.
fn file(s: &Session, name: &str) -> Result<PathBuf, Failure> {
    s.project_file(name)
        .ok_or_else(|| Failure::new("the scenario has no project"))
}

fn micros(time: Duration) -> u64 {
    u64::try_from(time.as_micros()).unwrap_or(u64::MAX)
}

/// A folder of 100 files that the Explorer shows unfolded: the files that another program makes
/// in it one by one, then many of them in one go ([`burst`]).
pub fn tree(executable: &Path) -> Result<Run, Failure> {
    let (mut s, mut run, rows) = one_by_one(executable, 0, CHANGES)?;
    let rows = all_at_once(&mut s, &mut run, rows)?;
    burst(&mut s, &mut run, rows)?;
    s.close()?;
    Ok(run)
}

/// The same with 20,000 files, and a file of the folder that GeppIO saves ([`own_save`]).
pub fn tree_large(executable: &Path) -> Result<Run, Failure> {
    let (mut s, mut run, rows) = one_by_one(executable, 1, CHANGES)?;
    all_at_once(&mut s, &mut run, rows)?;
    own_save(&mut s, &mut run)?;
    s.close()?;
    Ok(run)
}

/// The same with 297,000 files, near the Explorer's ceiling. Each look takes seconds, and the
/// folder rests 30 s after it.
pub fn tree_huge(executable: &Path) -> Result<Run, Failure> {
    let (mut s, mut run, rows) = one_by_one(executable, 2, shown::MEASURED)?;
    all_at_once(&mut s, &mut run, rows)?;
    s.close()?;
    Ok(run)
}

/// How long the application has held the interface's thread to ask about folders and to take
/// what it found in them, the tree with it.
fn tree_us(state: &Value) -> Result<u64, Failure> {
    ["foundUs", "syncUs"].iter().try_fold(0, |sum, key| {
        let us = state[explorer::EXPLORER_TREE][*key].as_u64();
        us.map(|us| sum + us)
            .ok_or_else(|| Failure::new(format!("the state does not say the tree's {key}")))
    })
}

/// Whether a state's tree has `rows` rows.
fn has(rows: usize) -> impl Fn(&Value) -> bool {
    move |state| state[explorer::EXPLORER_TREE]["rows"] == rows
}

/// What one change by the runner did to the tree.
struct Changed {
    held: Duration,
    reached: Reached,
    /// How long the interface's thread took the change ([`tree_us`]).
    tree_us: u64,
}

/// Does `act`, as another program, after `pause` and at rest, the tree at its top, and waits for
/// the frame with the `rows` rows it leaves.
fn change(
    s: &mut Session,
    run: &mut Run,
    pause: Duration,
    (what, rows): (&str, usize),
    act: impl FnOnce() -> std::io::Result<()>,
) -> Result<Changed, Failure> {
    // The longest frame counts from this input and has its own.
    s.press("home")?;
    thread::sleep(pause);
    drive::at_rest(s, run, "before the change")?;
    let before = tree_us(&s.state()?)?;
    let (held, reached) = follow(s, what, act, has(rows))?;
    let after = tree_us(&s.state()?)?;
    Ok(Changed {
        held,
        reached,
        tree_us: after.saturating_sub(before),
    })
}

/// The project of `t-explorer-follow` number `which` of [`fixtures::FOLLOWED_FILES`], its folder
/// `big` unfolded. Per sample, a file made in that folder, above the others: from its creation to
/// the end of the first frame painted after the tree had it. Returns the session and the rows.
fn one_by_one(
    executable: &Path,
    which: usize,
    samples: usize,
) -> Result<(Session, Run, usize), Failure> {
    let files = fixtures::FOLLOWED_FILES[which];
    let launch = explorer::project(fixtures::FOLLOWED_TREES[which]);
    let mut run = Run::default();
    let mut s = drive::open(executable, launch, &mut run)?;
    experience_code(&mut s)?;
    let folders = fixtures::FOLLOWED_FOLDERS;
    drive::open_folder(&mut s, folders)?;
    let mut rows = 1 + folders + files;
    explorer::click_row(&mut s, "big")?;
    explorer::rows(&mut s, "big listed", rows)?;
    let mut pause = REST;
    for index in 0..shown::ASIDE + samples {
        rows += 1;
        // Each sorts before all the others, so its row is on screen.
        let path = file(&s, &format!("big/a{:02}.txt", 99 - index))?;
        let make = || std::fs::write(path, "");
        let changed = change(&mut s, &mut run, pause, ("a file made", rows), make)?;
        let took = changed.reached.noted_us.unwrap_or(changed.reached.us);
        pause = REST.max(Duration::from_micros(took) * SHARE).min(LONGEST);
        shown::sample(&mut run, index, &changed.reached);
        if index >= shown::ASIDE {
            shown::read(&mut run, "held_us", micros(changed.held));
            shown::read(&mut run, "tree_us", changed.tree_us);
        }
    }
    run.notes.push(format!(
        "a file made by the runner, at rest, in an unfolded folder of {files} empty files; from \
         the end of its creation: samples to the end of the first frame with its row, noted_us to \
         the state with it; tree_us: how long the interface's thread took what was found, the \
         tree's change with it; held_us: the longest that the application left one question \
         unanswered until 0.3 s after that frame"
    ));
    Ok((s, run, rows))
}

/// Per round, the folder `above`, unfolded with its 1,000 files over the others, moved into a
/// folder that is folded: all its rows go at once (readings `gone_*`). Then it is moved back.
fn all_at_once(s: &mut Session, run: &mut Run, rows: usize) -> Result<usize, Failure> {
    let (here, there) = (file(s, "above")?, file(s, "aside/above")?);
    let going = fixtures::GOING_FILES;
    for index in 0..shown::ASIDE + CHANGES {
        explorer::click_row(s, "above")?;
        explorer::rows(s, "above listed", rows + going)?;
        let what = ("a folder moved away", rows - 1);
        let changed = change(s, run, REST, what, || std::fs::rename(&here, &there))?;
        if index >= shown::ASIDE {
            shown::read_reached(run, ["gone_us", "gone_noted_us"], &changed.reached);
            shown::read(run, "gone_held_us", micros(changed.held));
            shown::read(run, "gone_tree_us", changed.tree_us);
        }
        std::fs::rename(&there, &here).map_err(|e| Failure::new(format!("above: {e}")))?;
        explorer::rows(s, "above back", rows)?;
    }
    run.notes.push(format!(
        "gone_*: the same when an unfolded folder of {going} files over them goes, all its rows \
         at once"
    ));
    Ok(rows)
}

/// [`BURST`] files made in one go in a folder that is folded, then in the folder `big`: how long
/// that took, the frames drawn until its rows were there, and how long the interface's thread
/// took them.
fn burst(s: &mut Session, run: &mut Run, rows: usize) -> Result<(), Failure> {
    let readings = [
        (
            "aside",
            rows,
            [
                "folded_burst_us",
                "folded_burst_frames",
                "folded_burst_tree_us",
            ],
        ),
        (
            "big",
            rows + BURST,
            ["burst_us", "burst_frames", "burst_tree_us"],
        ),
    ];
    for (folder, rows, [took, frames, tree]) in readings {
        let path = file(s, folder)?;
        drive::at_rest(s, run, "before the burst")?;
        let (drawn, before) = (s.stats()?.frames, tree_us(&s.state()?)?);
        let started = Instant::now();
        for index in 0..BURST {
            let made = std::fs::write(path.join(format!("m{index:05}.txt")), "");
            made.map_err(|e| Failure::new(format!("{folder}, file {index}: {e}")))?;
        }
        shown::read(run, took, micros(started.elapsed()));
        // A wait for idle would draw frames of its own.
        shown::settled(s, "the burst followed", has(rows))?;
        let (stats, _, _) = drive::quiet(s)?;
        shown::read(run, frames, stats.frames - drawn);
        shown::read(run, tree, tree_us(&s.state()?)?.saturating_sub(before));
    }
    run.notes.push(format!(
        "burst_*: {BURST} files made in one go in the unfolded folder: how long the runner took to \
         make them, the frames drawn until they all showed, and how long the interface's thread \
         took them; folded_burst_*: the same in a folder that is folded"
    ));
    Ok(())
}

/// A file of the folder changed in its tab and saved: how long the interface's thread took what
/// the look that follows found, which is nothing new for the tree.
fn own_save(s: &mut Session, run: &mut Run) -> Result<(), Failure> {
    s.press("home")?;
    s.wait_idle()?;
    // The last that was made is the first of the folder, on screen.
    drive::open_document(s, &format!("a{:02}.txt", 99 - CHANGES), 1)?;
    let editor = id_with(s, "editor-left-")?;
    s.click(&editor)?;
    s.type_text("x")?;
    drive::at_rest(s, run, "before the save")?;
    let before = tree_us(&s.state()?)?;
    s.press("ctrl-s")?;
    s.wait_for("the file saved", |state| {
        state["documents"]["tabs"][0][1] == Value::Bool(false)
    })?;
    // Its folder is due soon after the write, and looked at then.
    thread::sleep(REST);
    drive::at_rest(s, run, "after the save")?;
    let took = tree_us(&s.state()?)?.saturating_sub(before);
    if took == 0 {
        return Err(Failure::new("the folder was not looked at after the save"));
    }
    shown::read(run, "save_tree_us", took);
    run.notes.push(
        "save_tree_us: how long the interface's thread took what was found after GeppIO's own \
         save of a file in that folder"
            .to_owned(),
    );
    Ok(())
}
