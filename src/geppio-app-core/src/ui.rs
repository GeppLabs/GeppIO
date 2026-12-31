//! Small controls that a part of the interface needs beside GeppUI's, and that know no part.
use geppui::{Accessible, Ring, TextField};
use gpui::{
    AnyElement, App, Div, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Pixels, SharedString, Styled, Window, div, prelude::FluentBuilder, px,
};

/// `.workspace-search`: GeppUI's 36px input frame with a 16px magnifier and the field.
pub fn search_box(field: &Entity<TextField>) -> geppui::InputFrame {
    geppui::input_frame(field).icon("magnifying-glass")
}

/// A filter chip (`[data-notification-filter]`).
pub fn chip(
    id: impl Into<SharedString>,
    label: SharedString,
    count: Option<(usize, bool)>,
    pressed: bool,
    m: geppui::Metrics,
    cx: &mut gpui::App,
) -> geppui::Pressable {
    let t = geppui::theme(cx);
    geppui::pressable(id)
        .name(label.clone())
        .toggled(Some(pressed))
        .flex()
        .items_center()
        .gap(m.px(3.0))
        .px(m.px(7.0))
        .py(m.px(5.0))
        .rounded(m.px(6.0))
        .text_size(m.px(11.0))
        .line_height(m.px(16.0))
        .text_color(t.text_muted)
        .when(pressed, |el| el.text_color(t.text).bg(t.input))
        .child(label)
        .when_some(count, |el, (n, accent)| {
            el.child(
                div()
                    .when(accent, |d| d.text_color(t.accent))
                    .when(!accent, |d| d.text_size(m.px(10.0)).opacity(0.75))
                    .child(n.to_string()),
            )
        })
}

/// A panel control built from a div that has its own look: a button for assistive technology, clicked
/// by Enter or Space, and its focus ring, which goes around it last ([`Ring::around`]). `handle` is
/// the one that the caller keeps for the id of `el`; it is a tab stop when that one is. A control
/// without a look of its own is [`geppui::pressable`].
pub fn as_button(
    el: gpui::Stateful<Div>,
    handle: &FocusHandle,
    label: SharedString,
    window: &Window,
    cx: &App,
) -> (gpui::Stateful<Div>, Ring) {
    let el = el.accessible(gpui::Role::Button, label).track_focus(handle);
    (el, Ring::of(handle, px(2.0), window, cx))
}

/// The focus ring of what goes to the edge of a part that scrolls or hides what is outside, as a row
/// of a list does: around it the ring would be cut, so a child of its own draws it inside the edges, or
/// nothing. The corners of the control are rounder than `radius` by the ring's two pixels.
pub fn ring_inside(
    focus: &FocusHandle,
    radius: Pixels,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let width = px(2.0);
    let shown = focus.is_focused(window);
    shown.then(|| inside(Ring::of(focus, width, window, cx), width, radius))
}

/// The same of a `ring` that is there already, `width` wide.
pub fn inside(ring: Ring, width: Pixels, radius: Pixels) -> AnyElement {
    let edges = div().absolute().inset(width).rounded(radius);
    ring.around(edges).into_any_element()
}

#[cfg(test)]
mod tests;
