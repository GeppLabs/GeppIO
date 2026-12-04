//! Keyboard move and resize: an arrow key on a frame's focused grip moves the widget, on a
//! focused resize zone resizes it, one intention per key press; the focused control keeps
//! the focus and the area scrolls to reveal the widget.
use crate::metrics::Rect;

/// One arrow-key step in CSS px.
pub const STEP: f64 = 1.0;
/// One Shift+arrow step in CSS px.
pub const SHIFT_STEP: f64 = 10.0;

/// The `(dx, dy)` of an arrow key (`"left"`, `"right"`, `"up"`, `"down"`): [`STEP`], or
/// [`SHIFT_STEP`] with Shift. Any other key is not a step.
pub fn step(key: &str, shift: bool) -> Option<(f64, f64)> {
    let s = if shift { SHIFT_STEP } else { STEP };
    match key {
        "left" => Some((-s, 0.0)),
        "right" => Some((s, 0.0)),
        "up" => Some((0.0, -s)),
        "down" => Some((0.0, s)),
        _ => None,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_step_one_pixel_or_ten_with_shift() {
        assert_eq!(step("right", false), Some((1.0, 0.0)));
        assert_eq!(step("left", true), Some((-10.0, 0.0)));
        assert_eq!(step("up", false), Some((0.0, -1.0)));
        assert_eq!(step("down", true), Some((0.0, 10.0)));
        assert_eq!(step("enter", false), None);
    }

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
}
