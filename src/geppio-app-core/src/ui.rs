//! Small controls that a part of the interface needs beside GeppUI's, and that know no part.
use geppui::{Accessible, TextField};
use gpui::{
    Div, Entity, FocusHandle, InteractiveElement, ParentElement, SharedString, Styled, div,
    prelude::FluentBuilder,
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

/// A panel control built from a div that has its own look: a button for assistive technology, with
/// the focus ring, clicked by Enter or Space. `handle` is the one that the caller keeps for the id
/// of `el`; it is a tab stop when that one is. A control without a look of its own is
/// [`geppui::pressable`].
pub fn as_button(
    el: gpui::Stateful<Div>,
    handle: &FocusHandle,
    label: SharedString,
    t: geppui::Theme,
) -> gpui::Stateful<Div> {
    let ring = t.ring;
    el.accessible(gpui::Role::Button, label)
        .track_focus(handle)
        .focus_visible(move |s| {
            s.shadow(vec![
                gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), ring)
                    .spread_radius(gpui::px(2.0)),
            ])
        })
}
