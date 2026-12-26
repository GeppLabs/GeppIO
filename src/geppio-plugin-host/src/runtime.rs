//! The seam between the host and whatever runs plugin code: [`PluginRuntime`].
//!
//! A runtime starts an instance from a manifest and its code, delivers one host frame to it at
//! a time and hands back the guest frames the instance sent during that turn, stops it, and
//! reports a breach of the budgets only it can enforce (memory, the computation of one
//! delivery) or a trap. It moves bytes and nothing else:
//!
//! - it never sees an instance id, a grant, a service or another instance: the host
//!   ([`PluginHost`](crate::PluginHost)) holds the binding between each running instance and
//!   the runtime's handle, delivers to the handle and dispatches the frames the turn returned as
//!   that instance's, one by one, before anything else happens; a runtime cannot speak for
//!   another instance, and the frames of an event's turn carry that event's chain whatever the
//!   runtime does;
//! - a turn may end with work left ([`TurnEnd::More`]), as when its plugin ends many calls with
//!   large answers at once: the host gives it another, without a frame, before any frame of its
//!   own ([`PluginRuntime::go_on`]). The host does not take the runtime's word for it: it goes on
//!   only with a turn that answered a call (`broker/turns.rs`);
//! - a turn's frames are collected only through [`Frames`], which the host owns: in the order
//!   the instance sent them, each at most
//!   [`limits::FRAME_BYTES`] (a longer one is refused
//!   to the instance and never handed back), at most [`MAX_TURN_FRAMES`] frames other than log
//!   lines and [`TURN_BYTES`] in all. Log lines past [`TURN_LOG_LINES`] are dropped and
//!   counted there, never a failure, up to [`TURN_DROPPED_LOGS`] more (each still costs the
//!   host a look at it; the shipped prelude drops them itself). A frame that does not start as
//!   the prelude writes a log line is not looked into here: it counts as another frame, and only
//!   the host's strict reader parses it. A turn that passes a bound is a
//!   flood: [`Frames::push`] says so, so the runtime can end the turn, and the host ends the
//!   instance (a failure) without reading any of its frames. So no runtime can hand the host an
//!   unbounded turn;
//!   everything else about a frame is read by the host's strict reader;
//! - the budgets it enforces come with [`Launch`]; it reports how long each turn computed (the
//!   host also measures each turn itself, and charges the larger to the time share). A turn
//!   cut short by a breach hands back only the frames sent before it, which the host reads
//!   before it ends the instance;
//! - the only time it gives the instance is the time of day the host passes with each start
//!   and delivery, the same through one pump;
//! - a runtime that panics is a trap for the instance it was running: the host discards that
//!   handle and goes on.

use std::fmt;

use geppio_format::{ShapeLimits, parse_with};
use geppio_plugin_api::{Budgets, Manifest, limits};

use crate::time::Time;

/// The most frames other than log lines one turn hands back.
pub const MAX_TURN_FRAMES: usize = 1_024;
/// The most bytes of the frames one turn hands back, 24 MiB: an answer of the largest frame to
/// each call an instance may have at once
/// ([`PROVIDER_CALLS`](crate::broker::PROVIDER_CALLS)), as when their handlers waited for one
/// thing together, then what the shipped prelude sends of requests in one delivery
/// (`TURN_UNITS` in the engine module's `prelude.js`, three bytes at most each, and a frame
/// more) and the log lines a turn may have; a test adds it up. The engine's module ends a turn
/// long before so many answers (`TURN_ANSWERS` in it).
pub const TURN_BYTES: usize = 24 * 1_048_576;
/// The most log lines one turn hands back (the burst of the log's drop limit); later ones are
/// dropped and counted as the log's drop limit counts them.
pub const TURN_LOG_LINES: usize = 100;
/// The most log lines one turn may have dropped: one more is a flood.
pub const TURN_DROPPED_LOGS: u64 = 1_000;

/// Why [`Frames::push`] did not add a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bound {
    /// Longer than a frame may be: refused to the instance, which goes on.
    Frame,
    /// The turn passed its bound: it is a flood. The runtime ends the turn; the host ends the
    /// instance and reads none of its frames.
    Turn,
}

/// The frames of one turn, bounded (see the module documentation). Only [`Frames::push`] adds
/// one.
#[derive(Clone, Default)]
pub struct Frames {
    frames: Vec<Vec<u8>>,
    bytes: usize,
    others: usize,
    logs: usize,
    dropped_logs: u64,
    flooded: bool,
    /// How many were parsed here, for the tests.
    #[cfg(test)]
    parsed: usize,
}

impl fmt::Debug for Frames {
    /// Counts only: a frame may hold what the person wrote.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Frames")
            .field("frames", &self.frames.len())
            .field("bytes", &self.bytes)
            .field("dropped_logs", &self.dropped_logs)
            .field("flooded", &self.flooded)
            .finish_non_exhaustive()
    }
}

/// How the prelude writes a log line: its `type` first.
const LOG_START: &[u8] = br#"{"type":"log""#;

/// Whether `frame` is a log line: it starts as one, and is a JSON object whose `type` is `log`.
/// Anything else counts toward the turn's bound and is read by the host's strict reader. `parsed`
/// is called for each frame that is parsed to know.
fn is_log(frame: &[u8], parsed: impl FnOnce()) -> bool {
    if !frame.starts_with(LOG_START) {
        return false;
    }
    let Ok(text) = std::str::from_utf8(frame) else {
        return false;
    };
    parsed();
    let shape = ShapeLimits {
        bytes: limits::FRAME_BYTES,
        depth: limits::FRAME_DEPTH,
        values: limits::FRAME_VALUES,
    };
    parse_with(text, shape)
        .is_ok_and(|document| document.value().get("type").and_then(|t| t.as_str()) == Some("log"))
}

impl Frames {
    /// No frame yet.
    pub fn new() -> Frames {
        Frames::default()
    }

    /// Adds `frame`, the instance's next, within the bounds (see the module documentation): a
    /// log line past [`TURN_LOG_LINES`] is dropped and counted and `Ok`, up to
    /// [`TURN_DROPPED_LOGS`] of them.
    pub fn push(&mut self, frame: Vec<u8>) -> Result<(), Bound> {
        if self.flooded {
            return Err(Bound::Turn);
        }
        if frame.len() > limits::FRAME_BYTES {
            return Err(Bound::Frame);
        }
        let log = is_log(&frame, || {
            #[cfg(test)]
            {
                self.parsed += 1;
            }
        });
        if log && self.logs >= TURN_LOG_LINES {
            if self.dropped_logs >= TURN_DROPPED_LOGS {
                self.flooded = true;
                return Err(Bound::Turn);
            }
            self.dropped_logs += 1;
            return Ok(());
        }
        let others = self.others.saturating_add(usize::from(!log));
        let bytes = self.bytes.saturating_add(frame.len());
        if others > MAX_TURN_FRAMES || bytes > TURN_BYTES {
            self.flooded = true;
            return Err(Bound::Turn);
        }
        self.others = others;
        self.bytes = bytes;
        self.logs = self.logs.saturating_add(usize::from(log));
        self.frames.push(frame);
        Ok(())
    }

    /// Whether the turn passed its bound.
    pub fn flooded(&self) -> bool {
        self.flooded
    }

    /// The log lines dropped past [`TURN_LOG_LINES`].
    pub fn dropped_logs(&self) -> u64 {
        self.dropped_logs
    }

    /// How many frames it holds.
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// The frames, in order.
    pub fn iter(&self) -> impl Iterator<Item = &[u8]> {
        self.frames.iter().map(Vec::as_slice)
    }
}

/// What a runtime starts an instance from.
#[derive(Clone, Copy, Debug)]
pub struct Launch<'a> {
    /// The plugin's manifest.
    pub manifest: &'a Manifest,
    /// The plugin's code: its entry file's bytes, read once by the host.
    pub code: &'a [u8],
    /// The instance's effective budgets: its memory cap and its computation per delivery are
    /// the runtime's to enforce.
    pub budgets: Budgets,
}

/// A budget only the runtime can hold, broken; or a trap. The instance ends and the breach
/// counts as one of its plugin's failures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Breach {
    /// It used more memory than its cap.
    Memory,
    /// One delivery computed longer than its budget, or the turn never ended.
    Time,
    /// The runtime stopped it for another reason (a trap, a failure of the runtime).
    Trap,
}

/// How a turn ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnEnd {
    /// It settled, having computed for `used_us`.
    Settled {
        /// The computation the turn took, in µs, not rounded up.
        used_us: u64,
    },
    /// It ended with work of the instance left, for [`PluginRuntime::go_on`], having computed for
    /// `used_us`.
    More {
        /// The computation the turn took, in µs, not rounded up.
        used_us: u64,
    },
    /// A breach ended it: the instance is gone in the runtime.
    Breach(Breach),
}

/// One turn: the frames the instance sent during it (on a breach, those sent before it), in
/// order, and how it ended.
#[derive(Clone, Debug)]
pub struct Turn {
    frames: Frames,
    end: TurnEnd,
}

impl Turn {
    /// A turn of `frames` that ended so.
    pub fn new(frames: Frames, end: TurnEnd) -> Turn {
        Turn { frames, end }
    }

    /// Its frames.
    pub fn frames(&self) -> &Frames {
        &self.frames
    }

    /// How it ended.
    pub fn end(&self) -> TurnEnd {
        self.end
    }

    /// Its frames and how it ended.
    pub fn into_parts(self) -> (Frames, TurnEnd) {
        (self.frames, self.end)
    }
}

/// What runs plugin code (see the module documentation).
pub trait PluginRuntime {
    /// The runtime's handle to one running instance.
    type Instance;

    /// Starts an instance; a start that breaks a budget or traps is refused with its breach.
    /// `wall` is the time of day the instance sees, its pump's.
    fn start(&mut self, launch: Launch<'_>, wall: Time) -> Result<Self::Instance, Breach>;

    /// Delivers one host frame and runs the instance until the turn settles, or stops with work
    /// left: the frames it sent meanwhile, and how the turn ended. `wall` is the time of day the
    /// instance sees: the host reads it once per pump, so every delivery of a pump gives the same.
    fn deliver(&mut self, instance: &mut Self::Instance, frame: &[u8], wall: Time) -> Turn;

    /// Goes on with what the turn before left ([`TurnEnd::More`]): one turn more of the same
    /// delivery, without a frame, with the whole of the time budget again.
    fn go_on(&mut self, instance: &mut Self::Instance, wall: Time) -> Turn;

    /// Stops an instance at once and frees what it holds.
    fn stop(&mut self, instance: Self::Instance);

    /// Whether a defect of the runtime itself keeps it from running anything any more, whatever
    /// plugin is started: whoever drives the host then ends it.
    fn broken(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn other(n: usize) -> Vec<u8> {
        format!(r#"{{"type":"request","id":{n}}}"#).into_bytes()
    }

    fn log() -> Vec<u8> {
        br#"{"type":"log","level":"info","message":"x"}"#.to_vec()
    }

    #[test]
    fn a_turn_holds_its_frames_up_to_the_bound_and_no_further() {
        let mut frames = Frames::new();
        for n in 0..MAX_TURN_FRAMES {
            assert_eq!(frames.push(other(n)), Ok(()));
        }
        assert!(!frames.flooded());
        assert_eq!(frames.push(other(0)), Err(Bound::Turn), "one past");
        assert!(frames.flooded());
        assert_eq!(
            frames.push(log()),
            Err(Bound::Turn),
            "nothing after a flood"
        );
        assert_eq!(frames.len(), MAX_TURN_FRAMES);
    }

    #[test]
    fn log_lines_past_their_allowance_are_dropped_and_flood_only_far_past_it() {
        let lines = TURN_LOG_LINES + usize::try_from(TURN_DROPPED_LOGS).unwrap();
        let mut frames = Frames::new();
        for _ in 0..lines {
            assert_eq!(frames.push(log()), Ok(()));
        }
        for n in 0..MAX_TURN_FRAMES {
            assert_eq!(frames.push(other(n)), Ok(()));
        }
        assert!(!frames.flooded());
        assert_eq!(frames.len(), TURN_LOG_LINES + MAX_TURN_FRAMES);
        assert_eq!(frames.dropped_logs(), TURN_DROPPED_LOGS);
        // One more dropped line is a flood.
        assert_eq!(frames.push(log()), Err(Bound::Turn));
        assert!(frames.flooded());
        // A frame that only looks like a log line is not one.
        let mut frames = Frames::new();
        for _ in 0..TURN_LOG_LINES * 2 {
            assert_eq!(frames.push(br#"{"type":"log""#.to_vec()), Ok(()));
        }
        assert_eq!(frames.len(), TURN_LOG_LINES * 2, "counted as other frames");
    }

    /// Only a frame that starts as the prelude writes a log line is parsed here: any other is
    /// parsed once, by the reader that acts on it. A log line spelled another way counts as
    /// another frame, whose bound is the stricter of the two.
    #[test]
    fn an_ordinary_frame_is_parsed_once() {
        let mut frames = Frames::new();
        let spaced: &[u8] = br#"{ "type":"log","level":"info","message":"x"}"#;
        let ordinary = [other(1), br#"{"type":"started"}"#.to_vec(), spaced.to_vec()];
        for frame in ordinary {
            assert_eq!(frames.push(frame), Ok(()));
        }
        assert_eq!((frames.parsed, frames.others, frames.logs), (0, 3, 0));
        assert_eq!(frames.push(log()), Ok(()));
        assert_eq!((frames.parsed, frames.others, frames.logs), (1, 3, 1));
        // One that only starts as a log line is looked into, and is none.
        let twice: &[u8] = br#"{"type":"log","type":"request"}"#;
        assert_eq!(frames.push(twice.to_vec()), Ok(()));
        assert_eq!((frames.parsed, frames.others, frames.logs), (2, 4, 1));
    }

    /// A frame may hold what the person wrote: a turn that is written out, in a log or in an
    /// error, says only how much there is.
    #[test]
    fn a_turn_is_written_out_without_its_frames() {
        let mut frames = Frames::new();
        assert_eq!(frames.push(other(1)), Ok(()));
        let turn = Turn::new(frames, TurnEnd::Settled { used_us: 7 });
        let counts = "Frames { frames: 1, bytes: 25, dropped_logs: 0, flooded: false, .. }";
        let written = format!("Turn {{ frames: {counts}, end: Settled {{ used_us: 7 }} }}");
        assert_eq!(format!("{turn:?}"), written);
    }

    #[test]
    fn a_frame_too_long_is_refused_and_the_bytes_of_a_turn_are_bounded() {
        let mut frames = Frames::new();
        let long = vec![b' '; limits::FRAME_BYTES + 1];
        assert_eq!(frames.push(long), Err(Bound::Frame));
        assert!(!frames.flooded() && frames.is_empty(), "the turn goes on");
        let big = vec![b' '; limits::FRAME_BYTES];
        let fit = TURN_BYTES / limits::FRAME_BYTES;
        for _ in 0..fit {
            assert_eq!(frames.push(big.clone()), Ok(()));
        }
        assert_eq!(frames.push(vec![b' ']), Err(Bound::Turn), "one byte past");
        assert!(frames.flooded());
        assert!(frames.iter().map(<[u8]>::len).sum::<usize>() <= TURN_BYTES);
    }
}
