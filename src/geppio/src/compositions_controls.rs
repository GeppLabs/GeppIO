//! The buttons of the composition library (`compositions_view`): the footer's tool buttons,
//! the tile controls (default pin, favorite star, options) and the "Formato" / "Widgets"
//! restore buttons.
use geppui::{Accessible, AutomationId, Metrics, Theme, css_weight, icon};
use gpui::{
    Div, InteractiveElement, MouseButton, ParentElement, SharedString, Styled, div,
    prelude::FluentBuilder,
};

use crate::identity::kebab;

/// `.tool-button` at 36px (`.layout-menu-footer`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn tool_button(
    id: &str,
    glyph: &'static str,
    label: SharedString,
    primary: bool,
    disabled: bool,
    grow: bool,
    m: Metrics,
    t: Theme,
) -> gpui::Stateful<Div> {
    let (bg, fg, border, hover) = if primary {
        (
            t.accent,
            t.primary_foreground,
            t.primary_border,
            t.primary_hover,
        )
    } else {
        (t.surface, t.text, t.input_border, t.control_hover)
    };
    div()
        .automation_id(id.to_owned())
        .accessible(gpui::Role::Button, label.clone())
        .when(grow, |el| el.flex_1())
        .flex()
        .items_center()
        .justify_center()
        .gap(m.px(6.0))
        .h(m.px(36.0))
        .px(m.px(8.0))
        .rounded(m.px(10.0))
        .border(m.border(1.0))
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_size(m.px(12.0))
        .whitespace_nowrap()
        .when(disabled, |el| el.opacity(0.5))
        .when(!disabled, |el| {
            el.cursor_pointer().hover(move |s| s.bg(hover))
        })
        .child(icon(glyph, m).size(16.0).color(fg))
        .child(label)
}

/// A 24px tile control (`.composition-control`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn tile_control(
    id: SharedString,
    glyph: &'static str,
    pressed: Option<bool>,
    boxed: bool,
    rotate: f32,
    filled: bool,
    label: SharedString,
    m: Metrics,
    t: Theme,
    window: &gpui::Window,
    cx: &mut gpui::App,
) -> gpui::Stateful<Div> {
    let focus = geppui::focus::handle(&id, window, cx);
    let toggled = pressed;
    let pressed = pressed.unwrap_or(false);
    let color = if glyph == "pin" || pressed {
        t.accent
    } else {
        t.text_muted
    };
    div()
        .automation_id(kebab(&id))
        .accessible(gpui::Role::Button, label)
        .when_some(toggled, |el, on| {
            el.accessible_toggled(if on {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
        })
        .track_focus(&focus)
        .focus_visible(move |s| {
            s.shadow(vec![
                gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), t.ring)
                    .spread_radius(gpui::px(2.0)),
            ])
        })
        .size(m.px(24.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(m.px(7.0))
        .border(m.border(1.0))
        .border_color(if boxed {
            t.border
        } else {
            gpui::transparent_black()
        })
        .when(boxed, |el| el.bg(t.surface))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .cursor_pointer()
        .hover(move |s| s.bg(t.control_hover).border_color(t.border))
        .child(
            icon(if filled { "star-filled" } else { glyph }, m)
                .size(14.0)
                .color(color)
                .rotate_half_turns(rotate / 180.0),
        )
}

/// `.composition-restore-button`: 22px, 9px/600.
#[allow(clippy::too_many_arguments)]
pub(crate) fn restore_button(
    id: SharedString,
    label: SharedString,
    disabled: bool,
    aria: SharedString,
    m: Metrics,
    t: Theme,
    window: &gpui::Window,
    cx: &mut gpui::App,
) -> gpui::Stateful<Div> {
    let focus = geppui::focus::handle(&id, window, cx);
    div()
        .automation_id(kebab(&id))
        .accessible(gpui::Role::Button, aria)
        .when(!disabled, |el| el.track_focus(&focus))
        .focus_visible(move |s| {
            s.shadow(vec![
                gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), t.ring)
                    .spread_radius(gpui::px(2.0)),
            ])
        })
        .flex_1()
        .min_w_0()
        .h(m.px(22.0))
        .flex()
        .items_center()
        .justify_center()
        .px(m.px(1.0))
        .rounded(m.px(5.0))
        .border(m.border(1.0))
        .border_color(t.border)
        .bg(t.surface)
        .text_color(t.text)
        .text_size(m.px(9.0))
        .font_weight(css_weight(600.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .when(disabled, |el| el.opacity(0.45))
        .when(!disabled, |el| {
            el.cursor_pointer().hover(move |s| {
                s.bg(t.accent_soft)
                    .border_color(t.accent_border)
                    .text_color(t.accent)
            })
        })
        .child(label)
}
