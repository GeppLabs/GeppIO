//! What a person presses and turns.

use std::sync::Arc;

use geppio_plugin_api::view::kind::{ButtonVariant, Kind};
use geppui::AutomationId;
use geppui::focus::ControlFocus;
use gpui::{
    App, Axis, ClickEvent, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use super::{Drawn, Pen, RADIUS, id, width};
use crate::act::Did;
use crate::look::{CONTROL, ICON, SWITCH, WIDEST, glyph};
use crate::prepared::{Piece, Switch, What};

/// The side of a checkbox, and the width of a switch in the library.
pub(super) const BOX: f32 = 14.0;
pub(super) const TRACK: f32 = 30.0;
/// The opacity of what nobody can use now.
const DIMMED: f32 = 0.5;

/// `button`, as wide as its text wherever it is: what it does is told with the button as it was
/// drawn, never looked for again.
pub(super) fn button(own: &Arc<Piece>, along: Axis, pen: &mut Pen<'_>) -> Option<Drawn> {
    let What::Button {
        label,
        icon,
        icon_only,
        variant,
        disabled,
    } = own.what()
    else {
        return None;
    };
    let same = own.same()?;
    let disabled = pen.is_on(disabled);
    let focus = (!disabled).then(|| pen.stop(same, None));
    let danger = pen.look.theme.destructive;
    let teller = pen.teller(own, same);
    let press = move |_: &ClickEvent, _: &mut Window, cx: &mut App| teller.say(Did::Pressed, cx);
    let height = pen.look.metrics.px(CONTROL);
    let breadth = width::of(own, pen);
    let place = breadth.placed(div(), along).flex();
    if let (true, Some(icon)) = (icon_only, icon) {
        let button = geppui::icon_button(id(own), glyph(*icon))
            .label(pen.name_on_a_line(label, Kind::Button))
            .tooltip_caption(pen.plugin.clone())
            .size(CONTROL, ICON)
            .radius(RADIUS)
            .disabled(disabled)
            .when_some(focus, |button, focus| button.focus(focus))
            .on_click(press)
            .when(*variant == ButtonVariant::Danger, |own| own.destructive());
        // There is nothing in it to cut.
        let place = place.flex_none().child(button);
        return Some(Drawn::whole(place, height).beside(breadth));
    }
    let button = geppui::button(id(own))
        .label(pen.name(label, Kind::Button))
        .height(CONTROL, RADIUS)
        .text(12.0, 500.0)
        .gap(6.0)
        .max_width(WIDEST)
        .disabled(disabled)
        .when_some(focus, |button, focus| button.focus(focus))
        .on_click(press)
        .when_some(*icon, |button, icon| button.icon(glyph(icon), ICON));
    let button = match variant {
        ButtonVariant::Default => button,
        ButtonVariant::Primary => button.primary(),
        ButtonVariant::Danger => button.foreground(danger),
    };
    Some(Drawn::whole(place.child(button), height).beside(breadth))
}

/// `toggle` and `checkbox`: the control and its label, which a press turns too.
pub(super) fn switch(
    own: &Arc<Piece>,
    state: &Switch,
    along: Axis,
    pen: &mut Pen<'_>,
) -> Option<Drawn> {
    let same = own.same()?;
    let name = pen.name(&state.label, own.kind());
    let label = pen.text(&state.label).unwrap_or_default();
    let on = pen.kept.is_on(same);
    let disabled = pen.is_on(&state.disabled);
    let focus = (!disabled).then(|| pen.focus(same, None));
    let stop = focus
        .clone()
        .map(|focus| ControlFocus::from(focus).tab_stop(!pen.aside));
    let taken = focus.clone();
    let teller = pen.teller(own, same);
    let turn = move |cx: &mut App| teller.say(Did::Turned, cx);
    let press = turn.clone();
    let control = if own.kind() == Kind::Toggle {
        geppui::switch(id(own), on)
            .label(name)
            .disabled(disabled)
            .when_some(stop, |control, focus| control.focus(focus))
            .on_toggle(move |_, _, cx| turn(cx))
            .into_any_element()
    } else {
        geppui::checkbox(id(own), on)
            .label(name)
            .size(BOX)
            .disabled(disabled)
            .when_some(stop, |control, focus| control.focus(focus))
            .on_toggle(move |_, _, cx| turn(cx))
            .into_any_element()
    };
    let m = pen.look.metrics;
    let words = div()
        .automation_id(format!("{}-label", own.id()))
        .min_w_0()
        .truncate()
        .child(label)
        .when_some(focus, |words, focus| {
            words
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    window.focus(&focus, cx);
                    // As a press on the control itself: what it is in does not take it too.
                    window.prevent_default();
                })
                .on_click(move |_, _, cx| press(cx))
        });
    let breadth = width::of(own, pen);
    let element = breadth
        .placed(div(), along)
        .flex()
        .items_center()
        .gap(m.px(8.0))
        .when(disabled, |el| el.opacity(DIMMED))
        // The box of a checkbox keeps its press for itself before the focus follows it. It comes
        // here first, or the plugin's answer to that press would find the focus elsewhere.
        .when_some(taken, |el, focus| {
            el.capture_any_mouse_down(move |press, window, cx| {
                if press.button == MouseButton::Left {
                    window.focus(&focus, cx);
                }
            })
        })
        .child(control)
        .child(words);
    Some(Drawn::whole(element, m.px(SWITCH)).beside(breadth))
}
