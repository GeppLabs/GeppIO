//! Auto-scroll near an area's edges while a gesture holds a widget. An area picks a policy
//! per scroll axis: a fixed step inside a band at each edge (a stack's list), or a speed
//! proportional to how deep the pointer is in the band, which also reaches outside the edge
//! (a free area expanded beyond its viewport).
use gpui::{ScrollHandle, point};

use geppui::Metrics;

/// How an area scrolls while the pointer is near one of its edges on one axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EdgeScroll {
    /// `step` CSS px per frame while the pointer is within `band` inside an edge.
    Step {
        /// Depth of the band inside each edge.
        band: f32,
        /// Scroll per frame.
        step: f32,
    },
    /// Half the pointer's depth into the band per frame, up to `max`; the band reaches `band`
    /// inside and `band` outside each edge.
    Proportional {
        /// Depth of the band on each side of an edge.
        band: f32,
        /// The fastest scroll per frame.
        max: f32,
    },
}

impl EdgeScroll {
    /// The stack edge scroll: 7 px per frame within 28 px of an edge.
    pub const STACK: EdgeScroll = EdgeScroll::Step {
        band: 28.0,
        step: 7.0,
    };
    /// The expanded free-area edge scroll: within 30 px of an edge, up to 20 px.
    pub const FREE: EdgeScroll = EdgeScroll::Proportional {
        band: 30.0,
        max: 20.0,
    };

    /// The scroll delta of one frame for a pointer at `at` on an axis whose edges are at
    /// `start` and `end`: negative towards `start`, positive towards `end`, zero outside the
    /// bands.
    pub fn delta(&self, at: f32, start: f32, end: f32) -> f32 {
        match *self {
            EdgeScroll::Step { band, step } => {
                if at < start + band {
                    -step
                } else if at > end - band {
                    step
                } else {
                    0.0
                }
            }
            EdgeScroll::Proportional { band, max } => {
                if at > end - band && at <= end + band {
                    ((at - end + band) / 2.0).min(max)
                } else if at < start + band && at >= start - band {
                    -((start + band - at) / 2.0).min(max)
                } else {
                    0.0
                }
            }
        }
    }
}

/// Which held widgets edge-scroll an area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeTrigger {
    /// A widget held over the area (a move or an external drag over its drop zone), unless
    /// the pointer is over a drop target; never a resize. A list scrolls under what is
    /// brought to it.
    Hovered,
    /// A widget picked up in the area (a move, or a resize along the scrolling axis),
    /// wherever the pointer is. A canvas scrolls under the widget taken from it.
    Origin,
}

/// The scroll axis of a handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollDirection {
    /// Left and right.
    Horizontal,
    /// Up and down.
    Vertical,
}

/// The current scroll and its maximum on one axis of `handle`, in CSS px (both positive).
pub fn scroll_state(handle: &ScrollHandle, axis: ScrollDirection, m: Metrics) -> (f32, f32) {
    let (offset, max) = (handle.offset(), handle.max_offset());
    match axis {
        ScrollDirection::Horizontal => (-m.css(offset.x), m.css(max.x).max(0.0)),
        ScrollDirection::Vertical => (-m.css(offset.y), m.css(max.y).max(0.0)),
    }
}

/// Scrolls `handle` to `to` CSS px on one axis (clamped to its range), keeping the other
/// axis; returns the scroll it reached.
pub fn scroll_to(handle: &ScrollHandle, axis: ScrollDirection, to: f32, m: Metrics) -> f32 {
    let (_, max) = scroll_state(handle, axis, m);
    let next = to.clamp(0.0, max);
    let offset = handle.offset();
    handle.set_offset(match axis {
        ScrollDirection::Horizontal => point(-m.px(next), offset.y),
        ScrollDirection::Vertical => point(offset.x, -m.px(next)),
    });
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stack_steps_inside_its_edge_bands() {
        let s = EdgeScroll::STACK;
        assert_eq!(s.delta(120.0, 100.0, 500.0), -7.0);
        assert_eq!(s.delta(128.0, 100.0, 500.0), 0.0);
        assert_eq!(s.delta(300.0, 100.0, 500.0), 0.0);
        assert_eq!(s.delta(473.0, 100.0, 500.0), 7.0);
        // Outside the area the step continues (the pointer left the list).
        assert_eq!(s.delta(40.0, 100.0, 500.0), -7.0);
    }

    #[test]
    fn a_free_area_speeds_up_towards_and_past_its_edge() {
        let f = EdgeScroll::FREE;
        assert_eq!(f.delta(470.0, 100.0, 500.0), 0.0);
        assert_eq!(f.delta(480.0, 100.0, 500.0), 5.0);
        assert_eq!(f.delta(500.0, 100.0, 500.0), 15.0);
        assert_eq!(f.delta(530.0, 100.0, 500.0), 20.0);
        assert_eq!(f.delta(531.0, 100.0, 500.0), 0.0);
        assert_eq!(f.delta(110.0, 100.0, 500.0), -10.0);
        assert_eq!(f.delta(70.0, 100.0, 500.0), -20.0);
        assert_eq!(f.delta(69.0, 100.0, 500.0), 0.0);
    }
}
