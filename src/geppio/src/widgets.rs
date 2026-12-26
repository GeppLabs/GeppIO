//! Widget frames: the border, the heading and the room of the content, whatever surface it is.
use geppio_app_core::surfaces::{Presentation, Showing, SurfaceId};
use geppui::{Metrics, Theme, css_weight, scroll_area};
use gpui::{
    AnyElement, Div, ParentElement, ScrollHandle, SharedString, Styled, div, prelude::FluentBuilder,
};

/// The icon of a widget type in the catalog and the bar form: the grid, or a sample's own
/// in the test-only build.
pub fn glyph(type_id: &str) -> &'static str {
    #[cfg(feature = "automation")]
    if let Some(glyph) = crate::samples::glyph(type_id) {
        return glyph;
    }
    let _ = type_id;
    "squares-2x2"
}

/// The showing of a surface in a frame of this size: its content has what the 1px border and the
/// heading leave, a heading of one line (`compact`: the Bottom's, 28px; else 42px).
pub fn showing(
    at: Presentation,
    width: f32,
    height: f32,
    compact: bool,
    m: Metrics,
    t: Theme,
) -> Showing {
    let heading = if compact { 28.0 } else { 42.0 };
    Showing {
        at,
        width: width - 2.0,
        height: height - 2.0 - heading,
        m,
        t,
    }
}

/// How a frame is drawn while editing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameLook {
    /// The last pointer-downed frame (`.widget-frame.selected`).
    pub selected: bool,
    /// Its last preview or drop was refused (`.widget-frame.invalid`).
    pub invalid: bool,
    /// Its grip holds the keyboard focus: a 2px focus ring outside the border.
    pub focused: bool,
    /// Content is inert while editing (`contentLocked`): its scroll keeps its offset and the
    /// wheel goes to the region; its controls are drawn without interaction.
    pub locked: bool,
    /// A closed panel: only its 31px bar (`[data-panel-open="false"]`).
    pub bar: bool,
    /// A closed panel on the left or right edge: a 31px column whose title runs down
    /// (`writing-mode: vertical-rl`; GPUI cannot rotate text, so the letters stack).
    pub vertical: bool,
    /// A closed free panel keeps 105px for its controls (`padding-right: 105px`).
    pub free_bar: bool,
    /// The content scrolls itself (`.widget-content:has(> .file-explorer) { overflow: hidden }`).
    pub fill: bool,
    /// The header holds the surface actions (`padding-right: 42px` for the maximize button).
    pub surface_actions: bool,
    /// The Bottom heading (28px, 13/18 title).
    pub compact: bool,
}

/// The frame of a widget: 1px border, 12px radius, surface background, heading and a
/// scrolling content area.
pub fn frame(
    id: &SurfaceId,
    title: SharedString,
    m: Metrics,
    t: Theme,
    content: AnyElement,
    scroll: &ScrollHandle,
    look: FrameLook,
) -> Div {
    let (heading_h, pad_y, title_size, title_line) = if look.bar {
        (31.0, 6.0, 11.0, 18.0)
    } else if look.compact {
        (28.0, 5.0, 13.0, 18.0)
    } else {
        (42.0, 11.0, 16.0, 20.0)
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(m.px(12.0))
        .border(m.border(1.0))
        .border_color(if look.selected || look.invalid {
            t.accent
        } else {
            t.border
        })
        // `--warning` is the accent: a 1px ring outside the border.
        .when(look.invalid && !look.focused, |el| {
            el.shadow(vec![
                gpui::BoxShadow::new(m.px(0.0), m.px(0.0), t.accent).spread_radius(m.px(1.0)),
            ])
        })
        .when(look.focused, |el| {
            el.shadow(vec![
                gpui::BoxShadow::new(m.px(0.0), m.px(0.0), t.ring).spread_radius(m.px(2.0)),
            ])
        })
        .bg(t.surface)
        .when(look.vertical, |el| {
            let name = title.clone();
            el.child(
                div()
                    .flex_none()
                    .w(m.px(31.0))
                    .h_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .overflow_hidden()
                    .pt(m.px(9.0))
                    .pb(m.px(130.0))
                    .text_size(m.px(11.0))
                    .line_height(m.px(13.0))
                    .font_weight(css_weight(650.0))
                    .text_color(t.text)
                    .children(name.chars().map(|c| div().child(c.to_string()))),
            )
        })
        .when(!look.vertical, |el| {
            el.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .min_h(m.px(heading_h))
                    .pl(m.px(11.0))
                    .pr(m.px(if look.free_bar {
                        105.0
                    } else if look.surface_actions {
                        42.0
                    } else {
                        11.0
                    }))
                    .py(m.px(pad_y))
                    .text_size(m.px(title_size))
                    .line_height(m.px(title_line))
                    .font_weight(css_weight(650.0))
                    .text_color(t.text)
                    // `.widget-heading > strong` wraps a long title ("Explorador de /
                    // arquivos") and the heading grows; a closed panel's 31px bar keeps one line.
                    .child(
                        div()
                            .min_w_0()
                            .when(look.bar, |el| {
                                el.overflow_hidden().whitespace_nowrap().text_ellipsis()
                            })
                            .child(title),
                    ),
            )
        })
        .when(!look.bar, |el| {
            el.child(
                if look.compact || look.fill {
                    // Bottom content clips instead of scrolling (`[data-owner-region="bottom"] .widget-content`).
                    div().flex_1().min_h_0().overflow_hidden().child(content)
                } else {
                    div().flex_1().min_h_0().child(
                        scroll_area(
                            format!("widget-scroll-{}", crate::identity::kebab(id.as_str())),
                            scroll,
                        )
                        .thin()
                        .arrows(true)
                        .locked(look.locked)
                        .child(content),
                    )
                }
                .relative(),
            )
        })
}
