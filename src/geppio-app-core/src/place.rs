//! Elements placed by the shell's geometry, which is in CSS pixels, and the height of their lines.
use geppui::Metrics;
use gpui::{Div, Styled, div};

/// A rectangle in CSS pixels, from the shell's geometry (`f64`) or from GeppUI's (`f32`).
#[derive(Clone, Copy)]
pub struct Place(geppui::Rect);

impl From<geppio_core::Rect> for Place {
    fn from(r: geppio_core::Rect) -> Self {
        rect(r.x, r.y, r.w, r.h)
    }
}

impl From<geppui::Rect> for Place {
    fn from(r: geppui::Rect) -> Self {
        Place(r)
    }
}

/// The rectangle of these values, in CSS pixels.
pub fn rect(x: f64, y: f64, w: f64, h: f64) -> Place {
    Place(geppui::Rect::new(x as f32, y as f32, w as f32, h as f32))
}

/// The normal line height of the interface's font, in CSS pixels.
pub fn normal_line(size: f32) -> f32 {
    (size * 1.33).round()
}

/// An element at `at`.
pub fn abs(m: Metrics, at: impl Into<Place>) -> Div {
    let p = m.place(at.into().0);
    div()
        .absolute()
        .left(p.left)
        .top(p.top)
        .w(p.width)
        .h(p.height)
}
