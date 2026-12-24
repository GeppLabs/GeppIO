//! The file of an open tab that another program writes: the longest that the new text holds the
//! interface's thread in one piece, when the application has it, and when a frame shows it.
//!
//! No input begins this, so the application's own clock (`stats`' `since_input`) cannot time it:
//! the runner is the other program, asks one question after the other and times the answers. An
//! answer that takes long is that thread at work.
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

use super::{Run, drive, fixtures, shown};
use crate::{
    Failure,
    cases::experience_code,
    launch::{Launch, Prepare},
    measuring::Reached,
    session::Session,
};

/// The least time between two writes.
const REST: Duration = Duration::from_millis(1_500);
/// A tab waits before it takes the next text, 50 times what the last one took in all its pieces.
/// The next write comes after this many times the longest of them, so that no sample has that wait.
const PAUSE: u32 = 100;
/// How long the answers are timed after the frame with the new text.
const AFTER: Duration = Duration::from_millis(300);
/// How long a written text may take to be shown.
const LIMIT: Duration = Duration::from_secs(20);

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
    let path = s
        .project_file(fixtures::FOLLOWED)
        .ok_or_else(|| Failure::new("the scenario has no project"))?;
    let text = std::fs::read_to_string(&path).map_err(|e| Failure::new(e.to_string()))?;
    let mut pause = REST;
    for index in 0..shown::ASIDE + shown::MEASURED {
        // The longest frame counts from this input and has its own, and the tab has no caret that
        // blinks.
        s.click("document-tab-1")?;
        thread::sleep(pause);
        drive::at_rest(&mut s, &mut run, "before the write")?;
        let next = format!("{text}// {}\n", "x".repeat(1 + index % 2 * 7));
        let (held, reached) = write_and_follow(&mut s, &path, &next)?;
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

/// Writes `text` over the file at `path` and asks until the tab has it and a frame was painted
/// since the write: the longest that a question waited, and when the text was there and shown,
/// from the end of the write.
fn write_and_follow(
    s: &mut Session,
    path: &Path,
    text: &str,
) -> Result<(Duration, Reached), Failure> {
    let before = length(s)?;
    let drawn = s.stats()?.frames;
    std::fs::write(path, text).map_err(|e| Failure::new(e.to_string()))?;
    let written = Instant::now();
    let mut held = Duration::ZERO;
    let mut taken = None;
    let shown = loop {
        if taken.is_none() {
            let asked = Instant::now();
            let now = length(s)?;
            held = held.max(asked.elapsed());
            taken = (now != before).then(|| written.elapsed());
        }
        let asked = Instant::now();
        let frames = s.stats()?.frames;
        held = held.max(asked.elapsed());
        if taken.is_some() && frames != drawn {
            break written.elapsed();
        }
        if written.elapsed() > LIMIT {
            return Err(Failure::new(format!(
                "the text that was written did not show within {} s",
                LIMIT.as_secs()
            )));
        }
    };
    while written.elapsed() < shown + AFTER {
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
        frames: since.frames,
        longest_frame_us: since.longest_frame_us,
    };
    Ok((held, reached))
}

/// How many characters the tab on screen has.
fn length(s: &mut Session) -> Result<u64, Failure> {
    let state = s.state()?;
    let length = state["documents"]["textLength"].as_u64();
    length.ok_or_else(|| Failure::new("the state has no document on screen"))
}

fn micros(time: Duration) -> u64 {
    u64::try_from(time.as_micros()).unwrap_or(u64::MAX)
}
