//! The measuring commands: `measure`, `wheel`, `drag` and `stats`.
//!
//! A timed step is one input and one draw of the window on the UI thread
//! ([`super::timing`]); after it the command waits until the platform's next frame presented
//! that draw, so every frame a sample draws reaches the screen once. A timed reply counts the
//! frames painted inside its samples: one per step, and more only if an input drew a frame of
//! its own while it was dispatched. The counts come bounded from the request
//! ([`super::protocol`]), and a command gives up between two steps once it ran for [`LIMIT`].
//! A reply that succeeds carries numbers only.
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext as _, AsyncApp, Bounds, Keystroke, Pixels, Window, WindowHandle, point, px,
};
use serde_json::{Value, json};

use super::{
    input,
    paint::{Paints, SinceInput},
    protocol::Repeated,
    serve::{Failure, fail, locate, next_frame, on_window},
    timing,
};
use crate::workbench::Workbench;

/// The longest a measuring command runs: it stops before the step that would start later.
const LIMIT: Duration = Duration::from_secs(60);

fn gone() -> Failure {
    fail("the window is closed")
}

/// The steps of one measuring command: its samples when timed, the frames painted inside
/// them and the command's time limit.
struct Steps {
    window: WindowHandle<Workbench>,
    timed: bool,
    started: Instant,
    paints: Paints,
    /// Frames painted inside the samples.
    painted: u64,
    samples_us: Vec<u64>,
    /// Samples recorded, timed or not.
    done: u32,
}

impl Steps {
    /// Starts counting; `capacity` is the number of samples, bounded by the request's reader.
    fn start(
        window: WindowHandle<Workbench>,
        timed: bool,
        capacity: usize,
        cx: &mut AsyncApp,
    ) -> Result<Self, Failure> {
        let paints = window
            .update(cx, |workbench, _, _| workbench.automation.paints.clone())
            .map_err(|_| gone())?;
        Ok(Self {
            window,
            timed,
            started: Instant::now(),
            paints,
            painted: 0,
            samples_us: Vec::with_capacity(if timed { capacity } else { 0 }),
            done: 0,
        })
    }

    /// One step: `dispatch` (the input), one frame, and `release` (what of the input follows
    /// that frame). Timed, the dispatch, the draw and the release are measured
    /// ([`timing::timed`]), the wait that follows is for the presentation of that draw, and
    /// the result is the microseconds measured; otherwise the frame is asked for as every
    /// other command asks for it, and the result is 0.
    async fn step(
        &mut self,
        cx: &mut AsyncApp,
        dispatch: impl FnOnce(&mut AsyncApp) -> gpui::Result<()>,
        release: impl FnOnce(&mut AsyncApp) -> gpui::Result<()>,
    ) -> Result<u64, Failure> {
        if self.started.elapsed() > LIMIT {
            return Err(Failure(
                format!("not finished within {} s", LIMIT.as_secs()),
                Some(json!({ "completed": self.done })),
            ));
        }
        let window = self.window;
        let mut took = 0;
        if self.timed {
            let started = self.started;
            let clock = move || u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            let before = self.paints.frames();
            took =
                timing::timed(cx, window.into(), &clock, dispatch, release).map_err(|_| gone())?;
            // All the frames of the step but the one drawn before its clock started.
            let painted = self.paints.frames().saturating_sub(before);
            self.painted = self.painted.saturating_add(painted.saturating_sub(1));
        } else {
            dispatch(cx)
                .and_then(|()| release(cx))
                .map_err(|_| gone())?;
        }
        next_frame(window, !self.timed, cx).await?;
        Ok(took)
    }

    /// Records one sample: the time of a finished repetition, scroll step or move.
    fn record(&mut self, sample_us: u64) {
        self.done += 1;
        if self.timed {
            self.samples_us.push(sample_us);
        }
    }

    /// The reply: nothing when the steps were not timed; otherwise the samples, in
    /// microseconds, and the frames painted inside them.
    fn reply(&self) -> Value {
        if self.timed {
            json!({ "samples_us": self.samples_us, "painted": self.painted })
        } else {
            json!({})
        }
    }
}

/// `f` on the window, as one dispatch of a step: its own update of the application, so the
/// effects it queues run before what follows.
fn on(
    window: WindowHandle<Workbench>,
    f: impl FnOnce(&mut Window, &mut App),
) -> impl FnOnce(&mut AsyncApp) -> gpui::Result<()> {
    move |cx| cx.update_window(window.into(), |_, window, cx| f(window, cx))
}

/// A step's release when the input has none.
fn nothing(_: &mut AsyncApp) -> gpui::Result<()> {
    Ok(())
}

/// `measure`: the keystrokes of `input`, `repeat` times. Each keystroke is one timed step
/// (the key goes down, the window is drawn, the key comes back up), and a repetition's sample
/// is the sum of its keystrokes' steps.
pub(super) async fn measure(
    input: Repeated,
    repeat: u32,
    window: WindowHandle<Workbench>,
    cx: &mut AsyncApp,
) -> Result<Value, Failure> {
    let strokes: Vec<Keystroke> = match input {
        Repeated::Keys(keys) => cx
            .update(|cx| input::keystrokes(&keys, cx))
            .ok_or_else(|| fail(format!("`{keys}` is not a keystroke sequence")))?,
        Repeated::Text(text) => text.chars().map(input::typed).collect(),
    };
    let mut steps = Steps::start(window, true, repeat as usize, cx)?;
    for _ in 0..repeat {
        let mut sample: u64 = 0;
        for stroke in &strokes {
            let (down, up) = (stroke.clone(), stroke.clone());
            let took = steps
                .step(
                    cx,
                    on(window, |window, cx| input::key_down(down, window, cx)),
                    on(window, |window, cx| input::key_up(up, window, cx)),
                )
                .await?;
            sample = sample.saturating_add(took);
        }
        steps.record(sample);
    }
    Ok(steps.reply())
}

/// The bounds of the one element `target` on screen.
fn located(
    target: &str,
    window: WindowHandle<Workbench>,
    cx: &mut AsyncApp,
) -> Result<Bounds<Pixels>, Failure> {
    on_window(window, cx, |window, _| locate(target, window))?
}

/// `wheel`: the pointer over the centre of `target`, then `count` scroll steps of `delta`
/// logical pixels there, each one sample when timed. With `rest`, the pointer rests at that
/// offset from the centre ([`input::resting_point`]; a point outside the window is refused):
/// it moves there first, and back there after each step's scroll (the scroll moves it to
/// the centre), before the step's draw ([`input::wheel_resting`]).
pub(super) async fn wheel(
    target: &str,
    delta: (i32, i32),
    count: u32,
    timed: bool,
    rest: Option<(i32, i32)>,
    window: WindowHandle<Workbench>,
    cx: &mut AsyncApp,
) -> Result<Value, Failure> {
    let bounds = located(target, window, cx)?;
    let position = bounds.center();
    let resting = match rest {
        None => None,
        Some(offset) => {
            let size = on_window(window, cx, |window, _| window.viewport_size())?;
            let at = input::resting_point(position, offset, size)
                .ok_or_else(|| fail("the resting point `rest` is outside the window"))?;
            Some(at)
        }
    };
    let delta = point(px(delta.0 as f32), px(delta.1 as f32));
    on_window(window, cx, |window, cx| match resting {
        Some(at) => input::move_to(at, window, cx),
        None => input::hover(bounds, window, cx),
    })?;
    next_frame(window, true, cx).await?;
    let mut steps = Steps::start(window, timed, count as usize, cx)?;
    for _ in 0..count {
        let scroll = on(window, move |window, cx| {
            input::wheel_resting(position, delta, resting, window, cx)
        });
        let took = steps.step(cx, scroll, nothing).await?;
        steps.record(took);
    }
    Ok(steps.reply())
}

/// `drag`: the primary button pressed at the centre of `target`, the pointer moved through
/// each offset of `path` from that centre (each move one sample when timed), and the button
/// released at the last one. Once the button is down, the release happens whatever fails
/// after it (the frame after the press not arriving, a move, the time limit), before the
/// failure is returned: no gesture is left open.
pub(super) async fn drag(
    target: &str,
    path: &[(i32, i32)],
    timed: bool,
    window: WindowHandle<Workbench>,
    cx: &mut AsyncApp,
) -> Result<Value, Failure> {
    let start = located(target, window, cx)?.center();
    let at = |(x, y): (i32, i32)| point(start.x + px(x as f32), start.y + px(y as f32));
    on_window(window, cx, |window, cx| {
        input::drag_start(start, window, cx)
    })?;
    // The button is down from here to the release below: nothing in between returns early.
    let mut end = start;
    let dragged: Result<Value, Failure> = async {
        next_frame(window, true, cx).await?;
        let mut steps = Steps::start(window, timed, path.len(), cx)?;
        for offset in path {
            let position = at(*offset);
            let pointer = on(window, |window, cx| input::drag_move(position, window, cx));
            let took = steps.step(cx, pointer, nothing).await?;
            steps.record(took);
            end = position;
        }
        Ok(steps.reply())
    }
    .await;
    let released = on_window(window, cx, |window, cx| input::drag_end(end, window, cx));
    let reply = dragged?;
    released?;
    next_frame(window, true, cx).await?;
    Ok(reply)
}

/// `stats`: the time from the start of the application to its first paint, the frames
/// painted since the window opened, the memory of the process and what the frames since the
/// last input did ([`since_input`]). It draws nothing and waits for no frame, so asking does
/// not change what it counts.
pub(super) fn stats(window: WindowHandle<Workbench>, cx: &mut AsyncApp) -> Result<Value, Failure> {
    let paints = window
        .update(cx, |workbench, _, _| workbench.automation.paints.clone())
        .map_err(|_| gone())?;
    let memory = geppio_platform::process_memory()
        .map_err(|_| fail("the process's memory could not be read".to_owned()))?;
    Ok(json!({
        "first_paint_us": paints.first_paint_us(),
        "frames": paints.frames(),
        "private_bytes": memory.private_bytes,
        "working_set_bytes": memory.working_set_bytes,
        "since_input": paints.since_input().as_ref().map(since_input),
    }))
}

/// The frames since the last input as `stats` reports them: how many, the longest, and per
/// thing the application showed since (`text`, `git`, `explorer`), when it was noted and the
/// first frame painted after that.
fn since_input(since: &SinceInput) -> Value {
    let shown: serde_json::Map<String, Value> = since
        .shown
        .iter()
        .map(|(what, reached)| {
            let value = json!({
                "us": reached.us,
                "noted_us": reached.noted_us,
                "frames": reached.frames,
                "longest_frame_us": reached.longest_us,
            });
            (what.key().to_owned(), value)
        })
        .collect();
    json!({
        "frames": since.frames,
        "longest_frame_us": since.longest_us,
        "shown": shown,
    })
}
