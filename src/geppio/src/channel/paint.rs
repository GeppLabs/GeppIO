//! The paint marker: an element that draws nothing, takes no space and no input, and counts
//! the frames of the window it is painted in. The Workbench adds it as its last child in test
//! builds only (`Automation::marked`), so it is painted once in every frame the window
//! draws, after everything else of that frame but what is drawn deferred. The automation
//! channel's `stats` reports the count and, in automation builds, the time from the start of
//! the application to the first of those paints.
//!
//! It also times the frames since the channel's last input ([`Paints::input`]): a frame
//! runs from the start of the Workbench's render ([`Paints::began`]) to the marker's paint,
//! the presentation excluded. Since that input it keeps the frames painted, the longest of
//! them, and, for each thing the application noted it now shows ([`Paints::note`]), when
//! the first frame painted after the note ended ([`Reached`]). The notes are bounded by the
//! kinds of [`Shown`], one each.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

use gpui::{AnyElement, IntoElement, Styled, canvas};

use crate::automation::Shown;

/// The start of the application: the moment `main` began, kept for [`Paints::first_paint_us`].
#[cfg(feature = "automation")]
static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Records the start of the application; `main` calls it first. Only the first call counts.
#[cfg(feature = "automation")]
pub fn started() {
    let _ = STARTED.set(std::time::Instant::now());
}

/// The first frame painted after the application noted that it shows something, counted
/// from the channel's last input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reached {
    /// Microseconds from the input to the end of that frame's painting.
    pub us: u64,
    /// The frames painted from the input to that one, itself included.
    pub frames: u64,
    /// The longest of those frames, in microseconds.
    pub longest_us: u64,
}

/// What the frames since the channel's last input did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SinceInput {
    /// The frames painted since the input.
    pub frames: u64,
    /// The longest of them, in microseconds from the start of the Workbench's render to the
    /// end of the marker's paint.
    pub longest_us: u64,
    /// What the application showed since, each the first time.
    pub shown: Vec<(Shown, Reached)>,
}

#[derive(Default)]
struct Counts {
    frames: Cell<u64>,
    /// When the first frame was painted.
    #[cfg(feature = "automation")]
    first: Cell<Option<std::time::Instant>>,
    /// When the frame being drawn began, if it began after the last paint.
    began: Cell<Option<Instant>>,
    /// The channel's last input and the frames painted before it.
    input: Cell<Option<(Instant, u64)>>,
    /// The longest frame since the input.
    longest_us: Cell<u64>,
    /// What the application noted and no frame painted yet.
    awaited: RefCell<Vec<Shown>>,
    /// What the frames since the input showed.
    reached: RefCell<Vec<(Shown, Reached)>>,
}

/// The frames one window painted, counted by its [marker](Paints::marker).
#[derive(Clone, Default)]
pub struct Paints(Rc<Counts>);

impl Paints {
    /// The marker for one frame: an empty element out of the layout's flow whose painting
    /// counts the frame. It has no size, no automation id, no hit area and no style to paint.
    pub fn marker(&self) -> AnyElement {
        let paints = self.clone();
        canvas(|_, _, _| (), move |_, (), _, _| paints.painted())
            .absolute()
            .top_0()
            .left_0()
            .size_0()
            .into_any_element()
    }

    fn painted(&self) {
        let counts = &self.0;
        let now = Instant::now();
        counts.frames.set(counts.frames.get().saturating_add(1));
        #[cfg(feature = "automation")]
        if counts.first.get().is_none() {
            counts.first.set(Some(now));
        }
        if let Some(began) = counts.began.take() {
            let took = micros(now.saturating_duration_since(began));
            counts.longest_us.set(counts.longest_us.get().max(took));
        }
        let Some((input, before)) = counts.input.get() else {
            counts.awaited.borrow_mut().clear();
            return;
        };
        let reached = Reached {
            us: micros(now.saturating_duration_since(input)),
            frames: counts.frames.get().saturating_sub(before),
            longest_us: counts.longest_us.get(),
        };
        let mut shown = counts.reached.borrow_mut();
        for what in counts.awaited.borrow_mut().drain(..) {
            if shown.iter().all(|(seen, _)| *seen != what) {
                shown.push((what, reached));
            }
        }
    }

    /// The Workbench's render began a frame.
    pub fn began(&self) {
        self.0.began.set(Some(Instant::now()));
    }

    /// The channel dispatches an input now: what was counted since the previous one starts
    /// again.
    pub fn input(&self) {
        let counts = &self.0;
        counts
            .input
            .set(Some((Instant::now(), counts.frames.get())));
        counts.longest_us.set(0);
        counts.awaited.borrow_mut().clear();
        counts.reached.borrow_mut().clear();
    }

    /// The application now shows `what`: the next frame painted records it, once since the
    /// input.
    pub fn note(&self, what: Shown) {
        let mut awaited = self.0.awaited.borrow_mut();
        if !awaited.contains(&what) {
            awaited.push(what);
        }
    }

    /// What the frames since the channel's last input did; `None` before the first input.
    pub fn since_input(&self) -> Option<SinceInput> {
        let counts = &self.0;
        let (_, before) = counts.input.get()?;
        Some(SinceInput {
            frames: counts.frames.get().saturating_sub(before),
            longest_us: counts.longest_us.get(),
            shown: counts.reached.borrow().clone(),
        })
    }

    /// The frames painted since the window opened.
    pub fn frames(&self) -> u64 {
        self.0.frames.get()
    }

    /// Microseconds from the start of the application ([`started`]) to the first paint;
    /// `None` before either.
    #[cfg(feature = "automation")]
    pub fn first_paint_us(&self) -> Option<u64> {
        let first = self.0.first.get()?;
        let elapsed = first.checked_duration_since(*STARTED.get()?)?;
        Some(u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX))
    }
}

fn micros(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frames_since_an_input_hold_what_they_showed_once() {
        let paints = Paints::default();
        paints.began();
        paints.painted();
        assert_eq!(paints.since_input(), None, "no input yet");
        paints.note(Shown::Git);
        paints.input();
        paints.painted();
        let since = paints.since_input().expect("an input");
        assert_eq!(
            (since.frames, since.shown.len()),
            (1, 0),
            "a note before the input"
        );
        paints.note(Shown::Text);
        paints.note(Shown::Text);
        paints.began();
        paints.painted();
        paints.note(Shown::Text);
        paints.painted();
        let since = paints.since_input().expect("an input");
        assert_eq!(since.frames, 3);
        assert_eq!(since.shown.len(), 1, "{since:?}");
        let (what, reached) = since.shown[0];
        assert_eq!((what, reached.frames), (Shown::Text, 2));
        assert!(reached.longest_us <= since.longest_us);
        paints.input();
        let since = paints.since_input().expect("an input");
        assert_eq!((since.frames, since.longest_us), (0, 0));
        assert!(since.shown.is_empty());
    }
}
