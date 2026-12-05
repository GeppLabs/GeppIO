//! Stroked SVG icons (24 viewBox) tinted with `currentColor`.
use gpui::{
    App, Hsla, IntoElement, RenderOnce, SharedString, Size, Styled, Transformation, Window, svg,
};

use crate::metrics::Metrics;

/// A sized, tinted icon; build it with [`icon`].
#[derive(IntoElement)]
pub struct Icon {
    path: SharedString,
    size: f32,
    color: Hsla,
    scale: f32,
    rotation: f32,
    metrics: Metrics,
}

/// An icon by asset name: `icons/<name>.svg`, served by [`crate::GeppuiAssets`] or the host.
pub fn icon(name: &str, metrics: Metrics) -> Icon {
    Icon {
        path: SharedString::from(format!("icons/{name}.svg")),
        size: 20.0,
        color: gpui::black(),
        scale: 1.0,
        rotation: 0.0,
        metrics,
    }
}

impl Icon {
    /// Square size in CSS pixels.
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
    /// The stroke colour (black by default).
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = color;
        self
    }
    /// Paint scale around the centre (hover uses `scale: 1.1`).
    pub fn scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }
    /// Rotation in half turns (1.0 = 180°).
    pub fn rotate_half_turns(mut self, turns: f32) -> Self {
        self.rotation = turns;
        self
    }
}

impl RenderOnce for Icon {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let element = svg()
            .path(self.path)
            .size(self.metrics.px(self.size))
            .flex_none()
            .text_color(self.color);
        if (self.scale - 1.0).abs() > f32::EPSILON || self.rotation != 0.0 {
            let t = Transformation::scale(Size {
                width: self.scale,
                height: self.scale,
            })
            .with_rotation(gpui::radians(self.rotation * std::f32::consts::PI));
            element.with_transformation(t)
        } else {
            element
        }
    }
}

/// The search clear "×": two strokes over the box's middle 7/12, white on a dark
/// colour scheme and navy on a light one.
pub(crate) fn clear_glyph(dark: bool, m: crate::Metrics) -> impl IntoElement {
    let color: gpui::Hsla = if dark {
        gpui::rgb(0xfbfbfb).into()
    } else {
        gpui::rgb(0x2b4c81).into()
    };
    let stroke = f32::from(m.px(1.5));
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (x, y) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            let side = f32::from(bounds.size.width);
            let (a, b) = (side * 2.5 / 12.0, side * 9.5 / 12.0);
            for (from, to) in [((a, a), (b, b)), ((b, a), (a, b))] {
                let mut path = gpui::PathBuilder::stroke(gpui::px(stroke));
                path.move_to(gpui::point(gpui::px(x + from.0), gpui::px(y + from.1)));
                path.line_to(gpui::point(gpui::px(x + to.0), gpui::px(y + to.1)));
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .size_full()
}
