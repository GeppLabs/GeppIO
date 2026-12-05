//! Form controls:
//! - [`Switch`] is a 30×18 track with a 12px thumb and no transition;
//! - [`Checkbox`] is a native-style checkbox with an accent colour;
//! - [`Select`] is a dropdown: GeppUI draws both the closed control and its list, with the
//!   list as an anchored popover.
use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, FocusHandle, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, anchored,
    deferred, div, point, prelude::FluentBuilder, px,
};

use crate::keymap::controls::select as select_keys;
use crate::{Accessible, AnchorHandle, AutomationId, anchor_probe, css_weight, icon, metrics};

type Toggle = Rc<dyn Fn(&bool, &mut Window, &mut App)>;
type Pick = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;

/// Focus ring of `button:focus-visible` (2px `--ring`, offset 3px), as a spread shadow.
fn ring(color: Hsla, m: crate::Metrics, radius_offset: f32) -> gpui::BoxShadow {
    gpui::BoxShadow::new(px(0.0), px(0.0), color).spread_radius(m.px(2.0 + radius_offset))
}

/// The 30×18 switch; build it with [`switch`].
#[derive(IntoElement)]
pub struct Switch {
    id: SharedString,
    checked: bool,
    disabled: bool,
    label: Option<SharedString>,
    on_toggle: Option<Toggle>,
    focus: Option<FocusHandle>,
}

/// A `role=switch` checkbox.
pub fn switch(id: impl Into<SharedString>, checked: bool) -> Switch {
    Switch {
        id: id.into(),
        checked,
        disabled: false,
        label: None,
        on_toggle: None,
        focus: None,
    }
}

impl Switch {
    /// Whether the switch is disabled: it looks the same but is not focusable and ignores
    /// clicks.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Accessible name (the visible label lives in the host row).
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Uses a host-owned focus handle (to move focus to this control programmatically).
    pub fn focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }
    /// The handler called on click with the new checked state.
    pub fn on_toggle(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        let on = self.checked;
        let handler = self.on_toggle.clone().filter(|_| !self.disabled);
        let focus = crate::focus::control(&self.id, self.focus.clone(), window, cx);
        div()
            .automation_id(self.id.clone())
            .accessible_role(gpui::Role::Switch)
            .when(self.disabled, |el| el.accessible_disabled())
            .when_some(self.label.clone(), |el, label| el.accessible_name(label))
            .accessible_toggled(if on {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .when(!self.disabled, |el| el.track_focus(&focus))
            .focus_visible(move |s| s.shadow(vec![ring(t.ring, m, 1.0)]))
            .flex_none()
            .relative()
            .w(m.px(30.0))
            .h(m.px(18.0))
            .rounded(m.px(20.0))
            .border(m.border(1.0))
            .border_color(if on { t.accent } else { t.input_border })
            .bg(if on { t.accent } else { t.input })
            // `.workspace-switch` has no `:disabled` rule: a disabled switch looks the same
            // (a paused plugin's card) and only stops taking input.
            .when(!self.disabled, |el| el.cursor_pointer())
            .when_some(handler, |el, h| el.on_click(move |_, w, cx| h(&!on, w, cx)))
            .child(
                div()
                    .absolute()
                    .top(m.px(2.0))
                    // The thumb sits inside the 1px border: CSS left 2px → 14px.
                    .left(m.px(if on { 14.0 } else { 2.0 } - 1.0))
                    .size(m.px(12.0))
                    .rounded_full()
                    .bg(if on {
                        t.primary_foreground
                    } else {
                        t.text_muted
                    }),
            )
    }
}

/// A checkbox; build it with [`checkbox`].
#[derive(IntoElement)]
pub struct Checkbox {
    id: SharedString,
    checked: bool,
    label: Option<SharedString>,
    disabled: bool,
    size: f32,
    on_toggle: Option<Toggle>,
    focus: Option<FocusHandle>,
}

/// A native-style checkbox with the accent colour, 13px by default.
pub fn checkbox(id: impl Into<SharedString>, checked: bool) -> Checkbox {
    Checkbox {
        id: id.into(),
        checked,
        label: None,
        disabled: false,
        size: 13.0,
        on_toggle: None,
        focus: None,
    }
}

impl Checkbox {
    /// The accessible name (a wrapping label or `aria-label`).
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Whether the checkbox is disabled: not focusable and not toggled by clicks.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Box size in CSS pixels (13 by default).
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
    /// Uses a host-owned focus handle (to move focus to this control programmatically).
    pub fn focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }
    /// The handler called on click with the new checked state.
    pub fn on_toggle(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        let dark = t.brightness == crate::Brightness::Dark;
        let on = self.checked;
        // The unchecked box follows the colour scheme.
        let (box_bg, box_border) = if dark {
            (gpui::rgb(0x3b3b3b), gpui::rgb(0x858585))
        } else {
            (gpui::rgb(0xffffff), gpui::rgb(0x767676))
        };
        let handler = self.on_toggle.clone().filter(|_| !self.disabled);
        let focus = crate::focus::control(&self.id, self.focus.clone(), window, cx);
        div()
            .automation_id(self.id.clone())
            .accessible_role(gpui::Role::CheckBox)
            .when(self.disabled, |el| el.accessible_disabled())
            .when_some(self.label.clone(), |el, label| el.accessible_name(label))
            .accessible_toggled(if on {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .when(!self.disabled, |el| el.track_focus(&focus))
            .focus_visible(move |s| s.shadow(vec![ring(t.ring, m, 1.0)]))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .size(m.px(self.size))
            .rounded(m.px(2.0))
            .border(m.border(1.0))
            .border_color(if on { t.accent } else { box_border.into() })
            .bg(if on { t.accent } else { box_bg.into() })
            .when(!self.disabled, |el| el.cursor_pointer())
            .when_some(handler, |el, h| {
                el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        h(&!on, w, cx)
                    })
            })
            .when(on, |el| {
                el.child(
                    icon("check", m)
                        .size(self.size - 2.0)
                        .color(t.primary_foreground),
                )
            })
    }
}

/// Open state of a [`Select`], kept per element id.
#[derive(Default)]
struct SelectState {
    open: bool,
    /// The option the keyboard points at while the list is open.
    highlight: usize,
}

/// A dropdown with its anchored option list; build it with [`select`].
#[derive(IntoElement)]
pub struct Select {
    id: SharedString,
    options: Vec<(SharedString, SharedString)>,
    selected: SharedString,
    label: Option<SharedString>,
    height: f32,
    text: (f32, f32),
    bordered: bool,
    /// Author box (radius, background, border, horizontal padding) instead of `.ui-input`.
    boxed: Option<(f32, Hsla, Hsla, f32)>,
    on_change: Option<Pick>,
    focus: Option<FocusHandle>,
}

/// A select over `(value, label)` options.
pub fn select(
    id: impl Into<SharedString>,
    options: Vec<(SharedString, SharedString)>,
    selected: impl Into<SharedString>,
) -> Select {
    Select {
        id: id.into(),
        options,
        selected: selected.into(),
        label: None,
        height: 36.0,
        text: (11.0, 15.0),
        bordered: true,
        boxed: None,
        on_change: None,
        focus: None,
    }
}

impl Select {
    /// Accessible name (`aria-label`).
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Control height and text size / line height in CSS pixels.
    pub fn metrics(mut self, height: f32, size: f32, line: f32) -> Self {
        self.height = height;
        self.text = (size, line);
        self
    }
    /// The Settings language select has no author border or background.
    pub fn plain(mut self) -> Self {
        self.bordered = false;
        self
    }
    /// Uses a host-owned focus handle (to move focus to this control programmatically).
    pub fn focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }
    /// An author-styled box: radius, background, border colour and horizontal padding.
    pub fn boxed(mut self, radius: f32, background: Hsla, border: Hsla, padding: f32) -> Self {
        self.boxed = Some((radius, background, border, padding));
        self
    }
    /// The handler called with the value of the option the user picks.
    pub fn on_change(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        let key = ElementId::Name(SharedString::from(format!("{}::select", self.id)));
        let state = window.use_keyed_state(key, cx, |_, _| SelectState::default());
        let anchor_key = ElementId::Name(SharedString::from(format!("{}::anchor", self.id)));
        let anchor = window
            .use_keyed_state(anchor_key, cx, |_, _| AnchorHandle::default())
            .read(cx)
            .clone();
        let open = state.read(cx).open;
        let current = self
            .options
            .iter()
            .find(|(v, _)| *v == self.selected)
            .map(|(_, l)| l.clone())
            .unwrap_or_default();
        let focus = crate::focus::control(&self.id, self.focus.clone(), window, cx);
        let toggle = state.clone();
        let selected_index = self
            .options
            .iter()
            .position(|(v, _)| *v == self.selected)
            .unwrap_or(0);
        let highlight = state.read(cx).highlight;
        let values: Vec<SharedString> = self.options.iter().map(|(v, _)| v.clone()).collect();
        let pick_click = self.on_change.clone();
        let click_values = values.clone();
        let keys = state.clone();
        let pick_key = self.on_change.clone();
        let list: Option<AnyElement> = open.then(|| {
            let close = state.clone();
            let width = anchor
                .bounds()
                .map_or(m.px(160.0), |b| b.size.width.max(m.px(120.0)));
            let (left, top) = anchor.bounds().map_or((px(0.0), px(0.0)), |b| {
                (b.origin.x, b.origin.y + b.size.height + m.px(2.0))
            });
            let items = self.options.iter().enumerate().map(|(i, (value, label))| {
                let pick = self.on_change.clone();
                let close = close.clone();
                let value = value.clone();
                let chosen = value == self.selected;
                let pointed = i == highlight;
                div()
                    .id(ElementId::Name(
                        format!("{}::option::{value}", self.id).into(),
                    ))
                    .automation_id(format!("{}-option-{value}", self.id))
                    .accessible_role(gpui::Role::ListBoxOption)
                    .accessible_name(label.clone())
                    .accessible_selected(chosen)
                    .when(pointed && !chosen, |el| el.bg(t.control_hover))
                    .px(m.px(9.0))
                    .py(m.px(5.0))
                    .rounded(m.px(5.0))
                    .text_size(m.px(self.text.0.max(12.0)))
                    .line_height(m.px(18.0))
                    .cursor_pointer()
                    .when(chosen, |el| el.bg(t.accent_soft).text_color(t.accent))
                    .hover(move |s| s.bg(t.control_hover))
                    .on_click(move |_, w, cx| {
                        close.update(cx, |s, cx| {
                            s.open = false;
                            cx.notify();
                        });
                        if let Some(pick) = &pick {
                            pick(&value, w, cx);
                        }
                    })
                    .child(label.clone())
            });
            let dismiss = state.clone();
            deferred(
                anchored().position(point(left, top)).child(
                    div()
                        .id(ElementId::Name(format!("{}::list", self.id).into()))
                        .occlude()
                        .w(width)
                        .p(m.px(4.0))
                        .rounded(m.px(8.0))
                        .border(m.border(1.0))
                        .border_color(t.border)
                        .bg(t.elevated)
                        .shadow(vec![m.shadow(t.shadow_popover)])
                        .text_color(t.text)
                        .font_family(crate::fonts(cx).ui.name.clone())
                        .on_mouse_down_out(move |_, _, cx| {
                            dismiss.update(cx, |s, cx| {
                                s.open = false;
                                cx.notify();
                            })
                        })
                        .children(items),
                ),
            )
            .with_priority(3)
            .into_any_element()
        });
        div()
            .automation_id(self.id.clone())
            .accessible_role(gpui::Role::ComboBox)
            .when_some(self.label.clone(), |el, label| el.accessible_name(label))
            .aria_value(current.clone())
            .accessible_expanded(open)
            .track_focus(&focus)
            .focus_visible(move |s| s.shadow(vec![ring(t.ring, m, 0.0)]))
            // `<select>` keys: arrows change the value while closed; with the list open they
            // move the pointed option, Enter (a click) picks it and Escape closes only the list.
            .key_context(select_keys::CONTEXT)
            .on_action(moves::<select_keys::Next>(
                &keys,
                &pick_key,
                &values,
                selected_index,
                |at, last| (at + 1).min(last),
            ))
            .on_action(moves::<select_keys::Previous>(
                &keys,
                &pick_key,
                &values,
                selected_index,
                |at, _| at.saturating_sub(1),
            ))
            .on_action(moves::<select_keys::First>(
                &keys,
                &pick_key,
                &values,
                selected_index,
                |_, _| 0,
            ))
            .on_action(moves::<select_keys::Last>(
                &keys,
                &pick_key,
                &values,
                selected_index,
                |_, last| last,
            ))
            .on_action(closes::<select_keys::Dismiss>(&keys, false))
            .on_action(closes::<select_keys::Leave>(&keys, true))
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .gap(m.px(7.0))
            .h(m.px(self.height))
            .w_full()
            .px(m.px(match self.boxed {
                Some((_, _, _, padding)) => padding,
                None if self.bordered => 11.0,
                None => 4.0,
            }))
            .text_size(m.px(self.text.0))
            .line_height(m.px(self.text.1))
            .font_weight(css_weight(400.0))
            .cursor_pointer()
            .when(self.bordered && self.boxed.is_none(), |el| {
                el.rounded(m.px(7.0))
                    .border(m.border(1.0))
                    .border_color(t.input_border)
                    .bg(t.input)
            })
            .when_some(self.boxed, |el, (radius, bg, border, _)| {
                el.rounded(m.px(radius))
                    .border(m.border(1.0))
                    .border_color(border)
                    .bg(bg)
            })
            .on_click(move |e, w, cx| {
                let (open, highlight) = {
                    let s = toggle.read(cx);
                    (s.open, s.highlight)
                };
                // Enter on an open list picks the pointed option.
                if open
                    && e.is_keyboard()
                    && highlight != selected_index
                    && let (Some(pick), Some(value)) = (&pick_click, click_values.get(highlight))
                {
                    pick(value, w, cx);
                }
                toggle.update(cx, |s, cx| {
                    s.open = !open;
                    s.highlight = selected_index;
                    cx.notify();
                })
            })
            .child(anchor_probe(&anchor))
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(current),
            )
            .child(icon("chevron-down", m).size(12.0).color(t.text_muted))
            .children(list)
    }
}

/// A select key that moves to the option `to(at, last)` gives: the pointed one while the
/// list is open, else the chosen one (reported through `pick`).
fn moves<A: gpui::Action>(
    keys: &gpui::Entity<SelectState>,
    pick: &Option<Pick>,
    values: &[SharedString],
    selected: usize,
    to: fn(usize, usize) -> usize,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    let (keys, pick, values) = (keys.clone(), pick.clone(), values.to_vec());
    move |_, w, cx| {
        let last = values.len().saturating_sub(1);
        if keys.read(cx).open {
            let next = to(keys.read(cx).highlight, last);
            keys.update(cx, |s, cx| {
                s.highlight = next;
                cx.notify();
            });
        } else {
            let next = to(selected, last);
            if next != selected
                && let (Some(pick), Some(value)) = (&pick, values.get(next))
            {
                pick(value, w, cx);
            }
        }
    }
}

/// A select key that closes the open list. Escape (`leave` false) stops there; Tab
/// (`leave`) always goes on to move the focus, and a closed list lets both go on.
fn closes<A: gpui::Action>(
    keys: &gpui::Entity<SelectState>,
    leave: bool,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    let keys = keys.clone();
    move |_, _, cx| {
        let open = keys.read(cx).open;
        if open {
            keys.update(cx, |s, cx| {
                s.open = false;
                cx.notify();
            });
        }
        if leave || !open {
            cx.propagate();
        }
    }
}
