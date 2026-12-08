//! The paint marker: an element that draws nothing, takes no space and no input, and counts
//! the frames of the window it is painted in. The Workbench adds it as its last child in test
//! builds only (`Automation::marked`), so it is painted once in every frame the window
//! draws, after everything else of that frame but what is drawn deferred. The automation
//! channel's `stats` reports the count and, in automation builds, the time from the start of
//! the application to the first of those paints.
use std::{cell::Cell, rc::Rc};

use gpui::{AnyElement, IntoElement, Styled, canvas};

/// The start of the application: the moment `main` began, kept for [`Paints::first_paint_us`].
#[cfg(feature = "automation")]
static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Records the start of the application; `main` calls it first. Only the first call counts.
#[cfg(feature = "automation")]
pub fn started() {
    let _ = STARTED.set(std::time::Instant::now());
}

#[derive(Default)]
struct Counts {
    frames: Cell<u64>,
    /// When the first frame was painted.
    #[cfg(feature = "automation")]
    first: Cell<Option<std::time::Instant>>,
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
        counts.frames.set(counts.frames.get().saturating_add(1));
        #[cfg(feature = "automation")]
        if counts.first.get().is_none() {
            counts.first.set(Some(std::time::Instant::now()));
        }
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
