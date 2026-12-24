//! The measuring commands of a session, for timed runs on the optimised test build
//! (`geppio-uitest perf`): `measure`, `wheel` and `drag`, always timed, and `stats`, with
//! what the frames since the last input showed. `docs/development/testing.md`, "Measuring
//! commands", says what a sample holds.
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{Failure, session::Session};

/// How long a measuring command may take beyond the usual reply time: the channel stops one
/// between two steps once it ran for 60 s, so its reply comes within 60 s and one step.
const MEASURING: Duration = Duration::from_secs(70);

/// The reply of a timed measuring command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Samples {
    /// One per step (a repetition, a scroll step, a move), in microseconds.
    pub samples_us: Vec<u64>,
    /// The frames painted inside the samples: one per step when every sample holds exactly
    /// one draw.
    pub painted: u64,
}

/// The `stats` reply: numbers about the application's own process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stats {
    /// Microseconds from the start of `main` to the first paint; `None` before it.
    pub first_paint_us: Option<u64>,
    /// Frames the window painted since it opened.
    pub frames: u64,
    pub private_bytes: u64,
    pub working_set_bytes: u64,
}

/// The first frame painted after the application showed something, counted from the last
/// input (`stats`' `since_input.shown`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reached {
    /// Microseconds from the input to the end of that frame's painting.
    pub us: u64,
    /// Microseconds from the input to the moment the application had it to show; `None` from an
    /// application that does not say it.
    pub noted_us: Option<u64>,
    /// The frames painted from the input to that one, itself included.
    pub frames: u64,
    /// The longest of those frames, in microseconds.
    pub longest_frame_us: u64,
}

/// What the frames since the last input did (`stats`' `since_input`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SinceInput {
    /// The frames painted since the input.
    pub frames: u64,
    /// The longest of them, in microseconds.
    pub longest_frame_us: u64,
    /// What the application showed since, by name (`text`, `git`, `explorer`).
    pub shown: BTreeMap<String, Reached>,
}

/// `keys` is exactly one keystroke (as `press` takes it): a sample of `measure` is the sum of
/// its keystrokes' steps, and a timed run counts one step per sample.
pub fn one_keystroke(keys: &str) -> Result<(), Failure> {
    let words = keys.split_whitespace().count();
    if words == 1 && !keys.starts_with(char::is_whitespace) && !keys.ends_with(char::is_whitespace)
    {
        Ok(())
    } else {
        Err(Failure::new(format!(
            "`{keys}` is not one keystroke: a timed run takes one keystroke per sample"
        )))
    }
}

/// `text` is exactly one character: one keystroke, so one step per sample.
pub fn one_character(text: &str) -> Result<(), Failure> {
    if text.chars().count() == 1 {
        Ok(())
    } else {
        Err(Failure::new(format!(
            "{text:?} is not one character: a timed run takes one keystroke per sample"
        )))
    }
}

impl Session {
    /// Presses one keystroke (as `press` takes it) `repeat` times; each repetition is one
    /// sample of one step. More than one keystroke is refused ([`one_keystroke`]).
    pub fn measure_keys(&mut self, keys: &str, repeat: u32) -> Result<Samples, Failure> {
        one_keystroke(keys)?;
        self.measuring(
            format!("measure keys {keys} x{repeat}"),
            json!({"cmd": "measure", "keys": keys, "repeat": repeat}),
        )
    }

    /// Types one character into the focused element `repeat` times; each repetition is one
    /// sample of one step. More than one character is refused ([`one_character`]).
    pub fn measure_text(&mut self, text: &str, repeat: u32) -> Result<Samples, Failure> {
        one_character(text)?;
        self.measuring(
            format!("measure text {text:?} x{repeat}"),
            json!({"cmd": "measure", "text": text, "repeat": repeat}),
        )
    }

    /// Moves the pointer over the centre of element `target` and scrolls there `steps`
    /// times by `delta` logical pixels (a negative `y` scrolls down); each step is one sample.
    /// With `rest`, an offset from that centre, the pointer rests there instead: it goes
    /// back there after each step's scroll, before the step's frame.
    pub fn measure_wheel(
        &mut self,
        target: &str,
        delta: (i32, i32),
        steps: u32,
        rest: Option<(i32, i32)>,
    ) -> Result<Samples, Failure> {
        let mut request = json!({
            "cmd": "wheel",
            "target": target,
            "dx": delta.0,
            "dy": delta.1,
            "steps": steps,
            "timed": true,
        });
        if let Some((x, y)) = rest {
            request["rest"] = json!([x, y]);
        }
        let resting = rest.map_or_else(String::new, |at| format!(", resting at {at:?}"));
        self.measuring(
            format!("measure wheel {target} by {delta:?} x{steps}{resting}"),
            request,
        )
    }

    /// Presses the primary button at the centre of element `target`, moves through each
    /// offset of `path` (logical pixels from that centre) and releases at the last; each
    /// move is one sample.
    pub fn measure_drag(&mut self, target: &str, path: &[(i32, i32)]) -> Result<Samples, Failure> {
        let offsets: Vec<[i32; 2]> = path.iter().map(|&(x, y)| [x, y]).collect();
        self.measuring(
            format!("measure drag {target} through {} moves", path.len()),
            json!({"cmd": "drag", "target": target, "path": offsets, "timed": true}),
        )
    }

    /// Reads `stats`, which draws nothing and waits for no frame.
    pub fn stats(&mut self) -> Result<Stats, Failure> {
        self.step("stats".into(), |s| {
            s.request(json!({"cmd": "stats"}), Duration::ZERO)
                .and_then(|reply| stats(&reply))
        })
    }

    /// Reads what the frames since the last input did from `stats`, which draws nothing;
    /// `None` before the first input.
    pub fn since_input(&mut self) -> Result<Option<SinceInput>, Failure> {
        self.step("stats since the input".into(), |s| {
            s.request(json!({"cmd": "stats"}), Duration::ZERO)
                .and_then(|reply| since_input(&reply["since_input"]))
        })
    }

    /// Waits until nothing moves and nothing is pending, as `wait_idle` does, and returns how
    /// far apart the frames of that wait came, in microseconds: the system's compositor says when
    /// the window draws, and a frame at rest takes far less than it lets pass between two.
    pub fn frame_pace(&mut self) -> Result<u64, Failure> {
        self.step("wait idle".into(), |s| {
            let started = Instant::now();
            let frames = s.idle_frames()?;
            Ok(pace(started.elapsed(), frames))
        })
    }

    fn measuring(&mut self, name: String, request: Value) -> Result<Samples, Failure> {
        self.step(name, |s| {
            s.request(request, MEASURING)
                .and_then(|reply| samples(&reply))
        })
    }
}

/// How far apart `frames` frames came in `took`, in microseconds.
fn pace(took: Duration, frames: u64) -> u64 {
    u64::try_from(took.as_micros()).unwrap_or(u64::MAX) / frames.max(1)
}

fn number(reply: &Value, key: &str) -> Result<u64, Failure> {
    reply[key]
        .as_u64()
        .ok_or_else(|| Failure::new(format!("the reply has no whole number `{key}`: {reply}")))
}

/// The number `key` of a reply, `None` when the reply does not have it.
fn number_if_any(reply: &Value, key: &str) -> Result<Option<u64>, Failure> {
    reply.get(key).map(|_| number(reply, key)).transpose()
}

/// The samples and the frames painted of a timed reply.
pub fn samples(reply: &Value) -> Result<Samples, Failure> {
    let samples_us = reply["samples_us"]
        .as_array()
        .and_then(|values| {
            values
                .iter()
                .map(Value::as_u64)
                .collect::<Option<Vec<u64>>>()
        })
        .ok_or_else(|| Failure::new(format!("the reply has no samples: {reply}")))?;
    Ok(Samples {
        samples_us,
        painted: number(reply, "painted")?,
    })
}

/// The numbers of a `stats` reply.
pub fn stats(reply: &Value) -> Result<Stats, Failure> {
    let first_paint_us = match &reply["first_paint_us"] {
        Value::Null => None,
        value => Some(value.as_u64().ok_or_else(|| {
            Failure::new(format!("`first_paint_us` is not a whole number: {reply}"))
        })?),
    };
    Ok(Stats {
        first_paint_us,
        frames: number(reply, "frames")?,
        private_bytes: number(reply, "private_bytes")?,
        working_set_bytes: number(reply, "working_set_bytes")?,
    })
}

/// `stats`' `since_input`: `None` when it is `null`.
pub fn since_input(value: &Value) -> Result<Option<SinceInput>, Failure> {
    if value.is_null() {
        return Ok(None);
    }
    let mut shown = BTreeMap::new();
    let entries = value["shown"]
        .as_object()
        .ok_or_else(|| Failure::new(format!("`since_input` has no `shown`: {value}")))?;
    for (name, reached) in entries {
        let reached = Reached {
            us: number(reached, "us")?,
            noted_us: number_if_any(reached, "noted_us")?,
            frames: number(reached, "frames")?,
            longest_frame_us: number(reached, "longest_frame_us")?,
        };
        shown.insert(name.clone(), reached);
    }
    Ok(Some(SinceInput {
        frames: number(value, "frames")?,
        longest_frame_us: number(value, "longest_frame_us")?,
        shown,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_frames_since_an_input_showed_is_read_by_name() {
        assert_eq!(since_input(&Value::Null).unwrap(), None);
        let value = json!({
            "frames": 9,
            "longest_frame_us": 4200,
            "shown": {
                "git": {"us": 812_000, "noted_us": 800_000, "frames": 7, "longest_frame_us": 3900},
                // An application that does not say `noted_us`.
                "text": {"us": 9_000, "frames": 1, "longest_frame_us": 3000},
            },
        });
        let read = since_input(&value).unwrap().unwrap();
        assert_eq!((read.frames, read.longest_frame_us), (9, 4200));
        let git = Reached {
            us: 812_000,
            noted_us: Some(800_000),
            frames: 7,
            longest_frame_us: 3900,
        };
        assert_eq!(read.shown.get("git"), Some(&git));
        assert_eq!(read.shown["text"].noted_us, None);
        let mut wrong = value;
        wrong["shown"]["git"]["noted_us"] = json!(-1);
        assert!(since_input(&wrong).is_err());
        assert!(since_input(&json!({"frames": 1, "longest_frame_us": 1})).is_err());
        assert!(
            since_input(&json!({"frames": 1, "longest_frame_us": 1, "shown": {"text": {"us": 1}}}))
                .is_err()
        );
    }

    #[test]
    fn the_pace_of_frames_is_the_time_of_each() {
        let ms = Duration::from_millis;
        assert_eq!(pace(ms(396), 2), 198_000);
        assert_eq!(pace(ms(50), 3), 16_666);
        assert_eq!(pace(ms(7), 0), 7_000);
    }

    #[test]
    fn a_timed_reply_gives_its_samples_and_painted_frames() {
        let reply = json!({"samples_us": [2400, 3100, 15900], "painted": 4});
        assert_eq!(
            samples(&reply).unwrap(),
            Samples {
                samples_us: vec![2400, 3100, 15900],
                painted: 4
            }
        );
        assert!(samples(&json!({})).is_err());
        assert!(samples(&json!({"samples_us": [1, -2], "painted": 2})).is_err());
        assert!(samples(&json!({"samples_us": [1], "painted": "1"})).is_err());
    }

    #[test]
    fn a_measured_input_is_one_keystroke() {
        assert!(one_keystroke("ctrl-z").is_ok());
        assert!(one_keystroke("a").is_ok());
        assert!(one_keystroke("ctrl-z shift-tab").is_err());
        assert!(one_keystroke(" a").is_err());
        assert!(one_keystroke("").is_err());
        assert!(one_character("a").is_ok());
        assert!(one_character("é").is_ok());
        assert!(one_character("ab").is_err());
        assert!(one_character("").is_err());
    }

    #[test]
    fn stats_read_a_first_paint_that_may_not_have_happened_yet() {
        let reply = json!({
            "first_paint_us": 650_000,
            "frames": 12,
            "private_bytes": 97_000_000,
            "working_set_bytes": 120_000_000,
        });
        let read = stats(&reply).unwrap();
        assert_eq!(read.first_paint_us, Some(650_000));
        assert_eq!(read.frames, 12);
        let mut before = reply.clone();
        before["first_paint_us"] = Value::Null;
        assert_eq!(stats(&before).unwrap().first_paint_us, None);
        before["frames"] = json!(-1);
        assert!(stats(&before).is_err());
    }
}
