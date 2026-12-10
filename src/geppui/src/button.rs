//! Buttons: the 36px tool button and the square icon button, with their variants. Both are
//! [`crate::pressable`](mod@crate::pressable) elements: hover, press, focus, keyboard activation and their
//! accessibility come from there.
use std::rc::Rc;

use gpui::{
    App, ClickEvent, FocusHandle, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::pressable::{ClickHandler, FocusRing, pressable, tooltip};
pub use crate::pressable::{
    HoverState, drag_over_listener, hover_listener, hover_state, press_listener, tooltip_view,
};
#[cfg(any(test, feature = "test-support", feature = "automation"))]
pub use crate::pressable::{probe_hover, probed_hover};
use crate::{css_weight, icon, metrics};

/// A host element with a `title`-like tooltip: hidden after a press, or while a drag passes
/// over it, until the pointer leaves (see [`IconButton`]). The element must not set its own
/// hover listener.
#[derive(IntoElement)]
pub struct Titled {
    element: gpui::Stateful<gpui::Div>,
    key: SharedString,
    text: Option<SharedString>,
    still: bool,
}

/// Wraps `element` with the tooltip `text` (none: the element is returned unchanged).
pub fn titled(
    element: gpui::Stateful<gpui::Div>,
    key: impl Into<SharedString>,
    text: Option<SharedString>,
) -> Titled {
    Titled {
        element,
        key: key.into(),
        text,
        still: false,
    }
}

impl Titled {
    /// The hover only shows the tooltip: no eased progress, so the element asks for no frame
    /// as the pointer comes and goes (a list's rows, which may change under a resting
    /// pointer as the list scrolls).
    pub fn still(mut self) -> Self {
        self.still = true;
        self
    }
}

impl RenderOnce for Titled {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(text) = self.text.filter(|t| !t.is_empty()) else {
            return self.element;
        };
        let (state, _, _) = hover_state(&self.key, window, cx);
        let quiet = state.read(cx).pressed;
        let element = self
            .element
            .on_hover(crate::pressable::hover_listener_with(
                state.clone(),
                self.still,
            ))
            .on_any_mouse_down(press_listener(state.clone()))
            .on_mouse_move(drag_over_listener(state));
        if quiet {
            element
        } else {
            element.tooltip(tooltip(text))
        }
    }
}

/// Square icon button (`.ui-icon-button`): 32px box, 8px radius, 20px icon by default.
#[derive(IntoElement)]
pub struct IconButton {
    id: SharedString,
    icon: SharedString,
    label: Option<SharedString>,
    size: f32,
    icon_size: f32,
    radius: f32,
    color: Option<Hsla>,
    hover_bg: Option<Hsla>,
    hover_color: Option<Hsla>,
    selected: bool,
    /// `aria-pressed` without a visual state of its own.
    pressed: Option<bool>,
    /// `aria-expanded` of a popup trigger.
    expanded: Option<bool>,
    /// Icon rotation in half turns (a disclosure chevron).
    rotation: f32,
    destructive: bool,
    disabled: bool,
    /// Shows its hover state (off while another element holds the pointer).
    hoverable: bool,
    on_click: Option<ClickHandler>,
    focus: Option<FocusHandle>,
}

/// A square icon button with the given id and icon name.
pub fn icon_button(id: impl Into<SharedString>, icon: impl Into<SharedString>) -> IconButton {
    IconButton {
        id: id.into(),
        icon: icon.into(),
        label: None,
        size: 32.0,
        icon_size: 20.0,
        radius: 8.0,
        color: None,
        hover_bg: None,
        hover_color: None,
        selected: false,
        pressed: None,
        expanded: None,
        rotation: 0.0,
        destructive: false,
        disabled: false,
        hoverable: true,
        on_click: None,
        focus: None,
    }
}

impl IconButton {
    /// Accessible name, also shown as the tooltip.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Box size and icon size in CSS pixels (32 and 20 by default).
    pub fn size(mut self, size: f32, icon_size: f32) -> Self {
        self.size = size;
        self.icon_size = icon_size;
        self
    }
    /// Corner radius in CSS pixels (8 by default).
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }
    /// The icon colour at rest (the theme text by default).
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
    /// The hover background (the theme control hover by default).
    pub fn hover_bg(mut self, color: Hsla) -> Self {
        self.hover_bg = Some(color);
        self
    }
    /// The icon colour on hover when the button is not selected (the theme text by default).
    pub fn hover_color(mut self, color: Hsla) -> Self {
        self.hover_color = Some(color);
        self
    }
    /// Current/selected (`aria-current`): accent on accent-soft.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    /// A toggle (`aria-pressed`) that looks like a plain icon button: hosts that style only
    /// the current item (the Code activity rail) keep the rest colours.
    pub fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = Some(pressed);
        self
    }
    /// Whether the popup this button opens is shown (`aria-expanded`).
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }
    /// Rotates the icon by `turns` half turns (1.0 = 180°), e.g. an open disclosure chevron.
    pub fn rotate_half_turns(mut self, turns: f32) -> Self {
        self.rotation = turns;
        self
    }
    /// Close-button variant: destructive background and white glyph on hover.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
    /// `false` drops the hover look, as the page does while a pointer capture elsewhere
    /// (a drag) keeps `:hover` off this button.
    pub fn hoverable(mut self, hoverable: bool) -> Self {
        self.hoverable = hoverable;
        self
    }
    /// Whether the button is disabled: dimmed, not focusable, not clickable and without a
    /// tooltip.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// The handler called on click; it is not called while the button is disabled.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
    /// Uses a host-owned focus handle (to move focus to this control programmatically).
    pub fn focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        let (element, state) = pressable(self.id.clone())
            .name_opt(self.label.clone())
            .tooltip(self.label.clone())
            .disabled(self.disabled)
            .when(self.selected, |p| p.selected(true))
            .toggled(self.pressed)
            .expanded(self.expanded)
            .focus(self.focus.clone())
            .ring(FocusRing::Fixed(2.0))
            .track_hover()
            .click_handler(self.on_click.clone())
            .build(window, cx);
        let progress = state.progress;
        let hovered = state.hovered && !self.disabled && self.hoverable;
        let rest = self.color.unwrap_or(t.text);
        let (bg, fg) = match (hovered, self.selected, self.destructive) {
            (true, _, true) => (Some(t.destructive), gpui::white()),
            // Hover wins over the selected background, the selected foreground stays accent.
            (true, true, false) => (Some(self.hover_bg.unwrap_or(t.control_hover)), t.accent),
            (true, false, false) => (
                Some(self.hover_bg.unwrap_or(t.control_hover)),
                self.hover_color.unwrap_or(t.text),
            ),
            (false, true, _) => (Some(t.accent_soft), t.accent),
            (false, false, _) => (None, rest),
        };
        let scale = if self.disabled || !self.hoverable {
            1.0
        } else {
            1.0 + 0.1 * progress
        };
        element
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(m.px(self.size))
            .rounded(m.px(self.radius))
            .when_some(bg, |el, bg| el.bg(bg))
            .when(self.selected && hovered, |el| {
                el.shadow(vec![
                    gpui::BoxShadow::new(m.px(0.0), m.px(0.0), t.accent_soft)
                        .spread_radius(m.px(1.0)),
                ])
            })
            .child(
                icon(&self.icon, m)
                    .size(self.icon_size)
                    .color(fg)
                    .scale(scale)
                    .rotate_half_turns(self.rotation),
            )
    }
}

/// The 36px tool button (`.tool-button`), its pressed toggle (the experience switch) and the
/// bare `.ui-button` ([`Button::plain`]).
#[derive(IntoElement)]
pub struct Button {
    id: SharedString,
    label: Option<SharedString>,
    icon: Option<(SharedString, f32)>,
    width: Option<f32>,
    height: f32,
    radius: f32,
    /// `aria-pressed`; `None` is not a toggle.
    pressed: Option<bool>,
    primary: bool,
    accent: bool,
    plain: bool,
    text_size: f32,
    weight: f32,
    padding_x: f32,
    /// Space between the icon and the label (11 by default).
    gap: f32,
    foreground: Option<Hsla>,
    disabled: bool,
    tooltip: Option<SharedString>,
    /// `aria-label` when it differs from the visible label.
    name: Option<SharedString>,
    /// `aria-expanded` of a popup or disclosure trigger.
    expanded: Option<bool>,
    /// `max-width` with `min-width: 0`: shrinks in a flex row, the label ends with "…".
    max_width: Option<f32>,
    on_click: Option<ClickHandler>,
    focus: Option<FocusHandle>,
}

/// A 36px tool button with the given id and no label or icon yet.
pub fn button(id: impl Into<SharedString>) -> Button {
    Button {
        id: id.into(),
        label: None,
        icon: None,
        width: None,
        height: 36.0,
        radius: 10.0,
        pressed: None,
        primary: false,
        accent: false,
        plain: false,
        text_size: 13.0,
        weight: 400.0,
        padding_x: 11.0,
        gap: 11.0,
        foreground: None,
        disabled: false,
        tooltip: None,
        name: None,
        expanded: None,
        max_width: None,
        on_click: None,
        focus: None,
    }
}

impl Button {
    /// The visible label, also the accessible name unless one is set.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Leading icon and its size in CSS pixels.
    pub fn icon(mut self, name: impl Into<SharedString>, size: f32) -> Self {
        self.icon = Some((name.into(), size));
        self
    }
    /// Fixed width in CSS pixels (square buttons pass the height).
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// Caps the width and lets the button shrink. `text-overflow: ellipsis` never reaches
    /// the label (an anonymous flex item): a longer label stays centred and is clipped at
    /// both edges.
    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = Some(width);
        self
    }
    /// Height and corner radius in CSS pixels (36 and 10 by default).
    pub fn height(mut self, height: f32, radius: f32) -> Self {
        self.height = height;
        self.radius = radius;
        self
    }
    /// `aria-pressed`: a pressed tool button has accent text and a 1px accent ring inside its
    /// border (`box-shadow: inset 0 0 0 1px currentColor`).
    pub fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = Some(pressed);
        self
    }
    /// The primary look: primary-foreground text on the accent fill with the primary border.
    pub fn primary(mut self) -> Self {
        self.primary = true;
        self
    }
    /// Accent-soft surface with an accent border and icon (the header Plugins button).
    pub fn accent(mut self) -> Self {
        self.accent = true;
        self
    }
    /// The bare `.ui-button`: no border, background, padding or fixed height; the text takes
    /// the host's size and colour (see [`Button::foreground`]). A pressed plain button only
    /// reports its state; hosts draw their own pressed look.
    pub fn plain(mut self) -> Self {
        self.plain = true;
        self
    }
    /// Horizontal padding in CSS pixels (11 by default).
    pub fn padding_x(mut self, padding: f32) -> Self {
        self.padding_x = padding;
        self
    }
    /// Space between the icon and the label in CSS pixels (11 by default).
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }
    /// Font size and CSS weight of the label.
    pub fn text(mut self, size: f32, weight: f32) -> Self {
        self.text_size = size;
        self.weight = weight;
        self
    }
    /// The text colour the button inherits from its host (the theme text by default).
    pub fn foreground(mut self, color: Hsla) -> Self {
        self.foreground = Some(color);
        self
    }
    /// Whether the button is disabled: dimmed, not focusable, not clickable and without a
    /// tooltip.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// The tooltip text, also the accessible name when there is no label or explicit name.
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }
    /// The accessible name when it differs from the visible label (`aria-label`).
    pub fn accessible_name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// Whether the popup or section this button opens is shown (`aria-expanded`).
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }
    /// The handler called on click; it is not called while the button is disabled.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
    /// Uses a host-owned focus handle (to move focus to this control programmatically).
    pub fn focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }
}

/// `aria-pressed` as an accessibility toggle state.
pub(crate) fn toggled(pressed: bool) -> gpui::Toggled {
    if pressed {
        gpui::Toggled::True
    } else {
        gpui::Toggled::False
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        let name = self
            .name
            .clone()
            .or(self.label.clone())
            .or(self.tooltip.clone());
        let (element, state) = pressable(self.id.clone())
            .name_opt(name)
            .tooltip(self.tooltip.clone())
            .disabled(self.disabled)
            .toggled(self.pressed)
            .expanded(self.expanded)
            .focus(self.focus.clone())
            .ring(FocusRing::Fixed(2.0))
            .track_hover()
            .click_handler(self.on_click.clone())
            .build(window, cx);
        let (hovered, progress) = (state.hovered && !self.disabled, state.progress);
        let pressed = self.pressed == Some(true);
        let inherited = self.foreground.unwrap_or(t.text);
        let mut icon_color = None;
        let mut ring = None;
        let (bg, border, fg) = if self.plain {
            (None, None, inherited)
        } else if self.primary {
            (
                Some(if hovered { t.primary_hover } else { t.accent }),
                Some(t.primary_border),
                t.primary_foreground,
            )
        } else if self.accent {
            icon_color = Some(t.accent);
            (
                Some(if hovered {
                    t.brand_soft_hover
                } else {
                    t.accent_soft
                }),
                Some(t.accent_border),
                t.text,
            )
        } else {
            if pressed {
                ring = Some(t.accent);
            }
            (
                Some(if hovered { t.control_hover } else { t.surface }),
                Some(t.input_border),
                if pressed { t.accent } else { inherited },
            )
        };
        let scale = 1.0 + 0.1 * progress;
        let line = (self.text_size * 1.33).round();
        element
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(m.px(self.gap))
            .when(!self.plain, |el| {
                el.h(m.px(self.height))
                    .when_some(self.width, |el, w| el.w(m.px(w)))
                    .when(self.width.is_none(), |el| el.px(m.px(self.padding_x)))
                    .rounded(m.px(self.radius))
            })
            .when(self.plain, |el| el.min_h(m.px(line)))
            .when_some(border, |el, color| {
                el.border(m.border(1.0)).border_color(color)
            })
            .when_some(bg, |el, bg| el.bg(bg))
            .text_color(fg)
            .text_size(m.px(self.text_size))
            .line_height(m.px(line))
            .font_weight(css_weight(self.weight))
            .whitespace_nowrap()
            // The inset ring sits inside the border, out of the flex flow.
            .when_some(ring, |el, color| {
                el.relative().child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(m.px((self.radius - 1.0).max(0.0)))
                        .border(m.border(1.0))
                        .border_color(color),
                )
            })
            .when_some(self.icon.clone(), |el, (name, size)| {
                el.child(
                    icon(&name, m)
                        .size(size)
                        .color(icon_color.unwrap_or(fg))
                        .scale(scale),
                )
            })
            .when_some(self.max_width, |el, w| {
                el.max_w(m.px(w))
                    .flex_shrink(1.0)
                    .min_w_0()
                    .overflow_hidden()
            })
            .when_some(self.label.clone(), |el, label| {
                if self.max_width.is_some() {
                    el.child(div().flex_none().whitespace_nowrap().child(label))
                } else {
                    el.child(label)
                }
            })
    }
}
