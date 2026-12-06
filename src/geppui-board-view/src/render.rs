//! The elements of a board: a positioned frame box, the drag picture and its label, the
//! origin placeholder, drop zones, alignment and spacing guides, a stack's insertion line
//! and the edit outline (the edit chrome over a frame is in
//! [`crate::chrome`](mod@crate::chrome)). Geometry arrives in window CSS pixels; labels and
//! content always come from the consumer.
use geppui::outline::dashed_outline;
use geppui::{Labels, Metrics, Rect, Theme, css_weight};
use geppui_board::{AlignmentGuide, Axis, GuideKind};
use gpui::{
    AnyElement, Div, InteractiveElement, ParentElement, SharedString, Styled, div,
    prelude::FluentBuilder,
};

use crate::geometry::{ZONE_OUTSET, outset};

fn placed(m: Metrics, r: Rect) -> Div {
    let p = m.place(r);
    div()
        .absolute()
        .left(p.left)
        .top(p.top)
        .w(p.width)
        .h(p.height)
}

/// The positioned box of a frame at `rect` (content coordinates of its area): `group` is
/// its hover group, `entering` the opacity and downward offset of an entering frame, and a
/// `hidden` frame (held by a picture or a flight) keeps its place invisibly. The consumer
/// adds the widget frame and its own controls.
pub fn frame_box(
    m: Metrics,
    rect: Rect,
    group: SharedString,
    entering: Option<(f32, f32)>,
    hidden: bool,
) -> Div {
    let p = m.place(rect);
    div()
        .absolute()
        .left(p.left)
        .top(p.top + m.px(entering.map_or(0.0, |(_, dy)| dy)))
        .w(p.width)
        .h(p.height)
        .group(group)
        .when_some(entering, |el, (k, _)| el.opacity(k))
        .when(hidden, |el| el.opacity(0.0))
}

/// The lifted picture: square 1px accent-border outline and the flight shadow, no radius.
/// `content` is the widget frame rendered at the picture size; a `flying` picture has no
/// outline.
pub fn picture(m: Metrics, t: &Theme, r: Rect, content: AnyElement, flying: bool) -> Div {
    placed(m, r)
        .when(!flying, |el| {
            el.border(m.border(1.0)).border_color(t.accent_border)
        })
        .shadow(vec![m.shadow(t.shadow_flight)])
        .overflow_hidden()
        .child(content)
}

/// The drag label beside the pointer (`.layout-drag-label`), clamped to the window and
/// above the picture.
pub fn label(m: Metrics, t: &Theme, pointer: (f32, f32), viewport: (f32, f32), text: &str) -> Div {
    let width = 11.0 * 0.55 * text.chars().count() as f32 + 20.0;
    let left = (pointer.0 + 12.0).clamp(8.0, (viewport.0 - width - 8.0).max(8.0));
    let top = (pointer.1 - 28.0 - 12.0).max(8.0);
    div()
        .absolute()
        .left(m.px(left))
        .top(m.px(top))
        .px(m.px(10.0))
        .py(m.px(6.0))
        .rounded(m.px(8.0))
        .border(m.border(1.0))
        .border_color(t.accent_border)
        .bg(t.surface)
        .shadow(vec![m.shadow(t.shadow_side)])
        .text_size(m.px(11.0))
        .line_height(m.px(16.0))
        .font_weight(css_weight(600.0))
        .text_color(t.text)
        .whitespace_nowrap()
        .child(SharedString::from(text.to_owned()))
}

/// The dashed placeholder left at the origin of a frame move.
pub fn origin(m: Metrics, t: &Theme, r: Rect) -> Div {
    placed(m, r)
        .rounded(m.px(12.0))
        .border(m.border(1.0))
        .border_dashed()
        .border_color(t.accent.opacity(0.35))
        .bg(t.accent.opacity(0.02))
}

/// A drop zone: the area's port grown by [`ZONE_OUTSET`], 12px radius, accent fill 3% (7%
/// under the pointer) and the dashed outline at 50% (65%). `over` is the eased 0→1 hover
/// highlight.
pub fn drop_zone(m: Metrics, t: &Theme, port: Rect, over: f32) -> Div {
    let r = outset(port, ZONE_OUTSET);
    let fill = 0.03 + 0.04 * over;
    let stroke = 0.5 + 0.15 * over;
    placed(m, r)
        .rounded(m.px(12.0))
        .bg(t.accent.opacity(fill))
        .child(dashed_outline(
            r.w as f64,
            r.h as f64,
            m,
            t.accent.opacity(stroke),
        ))
}

/// An alignment (1px line) or spacing (gap rectangle labelled with its gap) guide, in
/// window CSS pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Guide {
    /// A line shared by edges or centres.
    Alignment {
        /// A vertical line (an x coordinate).
        vertical: bool,
        /// The line's coordinate.
        line: f32,
        /// Its start along the other axis.
        from: f32,
        /// Its end along the other axis.
        to: f32,
    },
    /// A gap equal to the area's spacing.
    Spacing {
        /// A vertical band (spacing along x).
        vertical: bool,
        /// The band's far edge.
        line: f32,
        /// The gap.
        gap: f32,
        /// Its start along the other axis.
        from: f32,
        /// Its end along the other axis.
        to: f32,
    },
}

/// The window guides of an area at `port` from the solver's guides (content coordinates).
pub fn guides_in(port: Rect, guides: &[AlignmentGuide]) -> Vec<Guide> {
    guides
        .iter()
        .map(|guide| {
            let vertical = guide.axis == Axis::X;
            let (ox, oy) = (port.x, port.y);
            let line = guide.line as f32 + if vertical { ox } else { oy };
            let (from, to) = (
                guide.from as f32 + if vertical { oy } else { ox },
                guide.to as f32 + if vertical { oy } else { ox },
            );
            match guide.kind {
                GuideKind::Alignment => Guide::Alignment {
                    vertical,
                    line,
                    from,
                    to,
                },
                GuideKind::Spacing => Guide::Spacing {
                    vertical,
                    line,
                    gap: guide.gap as f32,
                    from,
                    to,
                },
            }
        })
        .collect()
}

/// One guide; a spacing guide shows its gap in `labels`' words ([`Labels::spacing`]).
pub fn guide(m: Metrics, t: &Theme, labels: &Labels, g: &Guide) -> Div {
    match *g {
        Guide::Alignment {
            vertical,
            line,
            from,
            to,
        } => {
            let r = if vertical {
                Rect::new(line, from, 1.0, to - from)
            } else {
                Rect::new(from, line, to - from, 1.0)
            };
            placed(m, r).bg(t.accent).shadow(vec![
                gpui::BoxShadow::new(m.px(0.0), m.px(0.0), t.accent_soft).spread_radius(m.px(1.0)),
            ])
        }
        Guide::Spacing {
            vertical,
            line,
            gap,
            from,
            to,
        } => {
            let r = if vertical {
                Rect::new(line - gap, from, gap, to - from)
            } else {
                Rect::new(from, line - gap, to - from, gap)
            };
            placed(m, r)
                .flex()
                .items_center()
                .justify_center()
                .bg(t.accent_soft)
                .border(m.border(1.0))
                .border_dashed()
                .border_color(t.accent)
                .child(
                    div()
                        .px(m.px(4.0))
                        .py(m.px(2.0))
                        .rounded(m.px(3.0))
                        .bg(t.surface)
                        .text_size(m.px(10.0))
                        .line_height(m.px(13.0))
                        .text_color(t.accent)
                        .child(labels.spacing(gap)),
                )
        }
    }
}

/// A vertical stack's insertion line at content y `line` of an area at `port` scrolled by
/// `scroll_y` (`.sidebar-insertion`): 3px, accent, clamped to the port.
pub fn insertion_line(m: Metrics, t: &Theme, port: Rect, line: f32, scroll_y: f32) -> Div {
    let y = port.y + (line - scroll_y).clamp(0.0, port.h) - 5.0;
    div()
        .absolute()
        .left(m.px(port.x))
        .top(m.px(y))
        .w(m.px(port.w))
        .h(m.px(3.0))
        .rounded(m.px(2.0))
        .bg(t.accent)
}

/// The 2px accent outline around a surface being edited (75% accent, no hit testing); it
/// fills its positioned parent.
pub fn edit_outline(t: &Theme, m: Metrics) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .border(m.border(2.0))
        .border_color(t.accent.opacity(0.75))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guides_move_into_window_coordinates() {
        let port = Rect::new(100.0, 50.0, 400.0, 300.0);
        let g = |axis, kind| AlignmentGuide {
            axis,
            line: 40.0,
            from: 10.0,
            to: 90.0,
            peer: "p".into(),
            kind,
            peer_line: 40.0,
            gap: 10.0,
        };
        assert_eq!(
            guides_in(port, &[g(Axis::X, GuideKind::Alignment)]),
            vec![Guide::Alignment {
                vertical: true,
                line: 140.0,
                from: 60.0,
                to: 140.0
            }]
        );
        assert_eq!(
            guides_in(port, &[g(Axis::Y, GuideKind::Spacing)]),
            vec![Guide::Spacing {
                vertical: false,
                line: 90.0,
                gap: 10.0,
                from: 110.0,
                to: 190.0
            }]
        );
    }
}
