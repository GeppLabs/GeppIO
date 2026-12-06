//! Keyboard move and resize. A widget's grip takes the focus; while a key is held its
//! steps are one gesture, like a pointer drag from press to release: the arrows move the
//! widget by its area's step ([`crate::AreaView::step`]), Shift by [`FAR_STEPS`] steps;
//! Ctrl with an arrow resizes it; the gesture ends when the key comes up, another key goes
//! down or the grip loses the focus, and Escape cancels it. In a stack whose moves are
//! placed at release ([`crate::BoardModel::places_at_release`]) a move step goes one place
//! up or down (left or right) instead. The area scrolls to reveal the widget.
use geppui::Rect;
use geppui_board::Arrangement;

/// How many steps a long step (Shift with an arrow) is.
pub const FAR_STEPS: f64 = 5.0;

/// One key of a widget's keyboard handle, as its chrome reports it to the host
/// ([`crate::KeyboardChrome::on_key`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeyInput {
    /// One step: `x` and `y` are −1, 0 or 1 (for a resize, already turned toward the edge
    /// the frame offers); `far` is a long step.
    Step {
        /// The step along x.
        x: f64,
        /// The step along y.
        y: f64,
        /// A long step.
        far: bool,
    },
    /// Escape: the gesture the keys are making ends without a change.
    Cancel,
    /// The key came up, another key went down or the grip lost the focus: the gesture the
    /// keys are making ends, as a pointer release would.
    End,
}

/// The scroll of one axis that reveals `start..start + size` in a viewport of `viewport`
/// scrolled by `scroll` (content coordinates): unchanged when it already shows, otherwise
/// the nearest scroll that brings the near edge into view.
pub fn reveal_axis(start: f32, size: f32, scroll: f32, viewport: f32) -> f32 {
    if start < scroll {
        start
    } else if start + size > scroll + viewport {
        start + size - viewport
    } else {
        scroll
    }
}

/// The scroll `(x, y)` that reveals `rect` (content coordinates) in a viewport of size
/// `(w, h)` scrolled by `scroll`.
pub fn reveal(rect: Rect, scroll: (f32, f32), viewport: (f32, f32)) -> (f32, f32) {
    (
        reveal_axis(rect.x, rect.w, scroll.0, viewport.0),
        reveal_axis(rect.y, rect.h, scroll.1, viewport.1),
    )
}

/// A widget's places in a stack. `others` are the rectangles of the stack's other widgets;
/// the widget at `own` sits at its place among them in order along the stack's axis.
pub struct Places {
    /// The other widgets' starts and ends along the axis, in order.
    spans: Vec<(f64, f64)>,
    /// The widget's own place: how many of the others come before it.
    pub own: usize,
    vertical: bool,
}

impl Places {
    /// The places of a widget at `own` in a stack arranged by `arrangement` among `others`;
    /// `None` for a free area.
    pub fn of(arrangement: Arrangement, own: Rect, others: &[Rect]) -> Option<Self> {
        let vertical = match arrangement {
            Arrangement::VerticalStack => true,
            Arrangement::HorizontalStack => false,
            Arrangement::Free => return None,
        };
        let span = |r: &Rect| {
            if vertical {
                (r.y as f64, (r.y + r.h) as f64)
            } else {
                (r.x as f64, (r.x + r.w) as f64)
            }
        };
        let mut spans: Vec<(f64, f64)> = others.iter().map(span).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let start = span(&own).0;
        let own = spans.iter().filter(|s| s.0 < start).count();
        Some(Self {
            spans,
            own,
            vertical,
        })
    }

    /// The part of a step `(x, y)` along this stack's axis.
    pub fn along(&self, x: f64, y: f64) -> f64 {
        if self.vertical { y } else { x }
    }

    /// The place `by` places from `at`, within the stack.
    pub fn next(&self, at: usize, by: f64) -> usize {
        let at = at as f64 + by;
        at.clamp(0.0, self.spans.len() as f64) as usize
    }

    /// The content point that drops the widget at place `index` (`from` gives the other
    /// coordinate): the start of the widget it goes before, or the end of the last one.
    pub fn probe(&self, index: usize, from: (f64, f64)) -> (f64, f64) {
        let along = match self.spans.get(index) {
            Some(span) => span.0,
            None => self.spans.last().map_or(0.0, |span| span.1),
        };
        if self.vertical {
            (from.0, along)
        } else {
            (along, from.1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_scrolls_only_as_far_as_needed() {
        // Already visible.
        assert_eq!(reveal_axis(50.0, 20.0, 40.0, 100.0), 40.0);
        // Above the viewport: its start comes to the top.
        assert_eq!(reveal_axis(10.0, 20.0, 40.0, 100.0), 10.0);
        // Below: its end comes to the bottom.
        assert_eq!(reveal_axis(130.0, 20.0, 40.0, 100.0), 50.0);
        assert_eq!(
            reveal(
                Rect::new(130.0, 10.0, 20.0, 20.0),
                (40.0, 40.0),
                (100.0, 100.0)
            ),
            (50.0, 10.0)
        );
    }

    #[test]
    fn a_stack_steps_one_place_at_a_time() {
        let others = [
            Rect::new(0.0, 0.0, 100.0, 50.0),
            Rect::new(0.0, 120.0, 100.0, 50.0),
            Rect::new(0.0, 180.0, 100.0, 50.0),
        ];
        let own = Rect::new(0.0, 60.0, 100.0, 50.0);
        let places = Places::of(Arrangement::VerticalStack, own, &others).expect("a stack");
        assert_eq!(places.own, 1);
        assert_eq!(places.along(1.0, -1.0), -1.0);
        assert_eq!(places.next(1, -1.0), 0);
        assert_eq!(places.next(1, 5.0), 3);
        assert_eq!(places.next(0, -1.0), 0);
        // Before a widget: its start; after the last: its end.
        assert_eq!(places.probe(0, (7.0, 0.0)), (7.0, 0.0));
        assert_eq!(places.probe(2, (7.0, 0.0)), (7.0, 180.0));
        assert_eq!(places.probe(3, (7.0, 0.0)), (7.0, 230.0));
        let row = Places::of(Arrangement::HorizontalStack, own, &others).expect("a stack");
        assert_eq!(row.along(1.0, 0.0), 1.0);
        assert!(Places::of(Arrangement::Free, own, &others).is_none());
    }
}
