//! Text actions and dialog buttons:
//! - [`TextAction`] is a 28px muted text button that darkens on hover;
//! - [`DialogButton`] is the 36px secondary or primary dialog button, with a destructive
//!   primary variant.
use std::rc::Rc;

use gpui::{
    App, ClickEvent, FocusHandle, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, prelude::FluentBuilder,
};

use crate::pressable::{ClickHandler, FocusRing, pressable};
use crate::{css_weight, icon, metrics};

/// The 28px muted text button; build it with [`text_action`].
#[derive(IntoElement)]
pub struct TextAction {
    id: SharedString,
    label: SharedString,
    icon: Option<SharedString>,
    trailing: Option<SharedString>,
    size: (f32, f32),
    disabled: bool,
    pressed: bool,
    destructive: bool,
    on_click: Option<ClickHandler>,
    focus: Option<FocusHandle>,
    /// Accessible name when it differs from the visible label (`aria-label`).
    aria: Option<SharedString>,
}

/// A text action with the given id and visible label.
pub fn text_action(id: impl Into<SharedString>, label: impl Into<SharedString>) -> TextAction {
    TextAction {
        id: id.into(),
        label: label.into(),
        icon: None,
        trailing: None,
        size: (11.0, 18.0),
        disabled: false,
        pressed: false,
        destructive: false,
        on_click: None,
        focus: None,
        aria: None,
    }
}

impl TextAction {
    /// A leading 15px icon.
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self {
        self.icon = Some(name.into());
        self
    }
    /// A trailing 13px icon (a chevron after "Details").
    pub fn trailing(mut self, name: impl Into<SharedString>) -> Self {
        self.trailing = Some(name.into());
        self
    }
    /// Font size and line height in CSS pixels.
    pub fn text(mut self, size: f32, line: f32) -> Self {
        self.size = (size, line);
        self
    }
    /// Whether the action is disabled: dimmed, not focusable and not clickable.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// `aria-pressed`: accent on accent-soft.
    pub fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = pressed;
        self
    }
    /// The muted destructive action (an "Archive" link): destructive text, text color on
    /// hover.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
    /// Accessible name when it differs from the visible label (`aria-label`).
    pub fn aria(mut self, label: impl Into<SharedString>) -> Self {
        self.aria = Some(label.into());
        self
    }
    /// Uses a host-owned focus handle (to move focus to this control programmatically).
    pub fn focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }
    /// The handler called on click; it is not called while the action is disabled.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for TextAction {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        let color = if self.pressed {
            t.accent
        } else if self.destructive {
            t.destructive
        } else {
            t.text_muted
        };
        let pressed = self.pressed;
        let (element, _) = pressable(self.id.clone())
            .name(self.aria.clone().unwrap_or_else(|| self.label.clone()))
            .disabled(self.disabled)
            .focus(self.focus.clone())
            .ring(FocusRing::Scaled(2.0))
            .hover_style(move |s| {
                s.bg(t.control_hover)
                    .text_color(if pressed { t.accent } else { t.text })
            })
            .click_handler(self.on_click.clone())
            .build(window, cx);
        element
            .flex()
            .flex_none()
            .items_center()
            .gap(m.px(5.0))
            .min_h(m.px(28.0))
            .px(m.px(6.0))
            .py(m.px(4.0))
            .rounded(m.px(6.0))
            .text_size(m.px(self.size.0))
            .line_height(m.px(self.size.1))
            .text_color(color)
            .whitespace_nowrap()
            .when(self.pressed, |el| el.bg(t.accent_soft))
            .when_some(self.icon.clone(), |el, name| {
                el.child(icon(&name, m).size(15.0).color(color))
            })
            .child(self.label.clone())
            .when_some(self.trailing.clone(), |el, name| {
                el.child(icon(&name, m).size(13.0).color(color))
            })
    }
}

/// The look of a [`DialogButton`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogButtonKind {
    /// Text on a transparent box with a border.
    Secondary,
    /// Primary-foreground text on the accent fill.
    Primary,
    /// White text on the destructive fill, slightly darker on hover.
    Destructive,
    /// `.workspace-secondary.is-destructive`: the secondary box with the destructive text.
    SecondaryDestructive,
}

/// The 36px dialog button; build it with [`dialog_button`].
#[derive(IntoElement)]
pub struct DialogButton {
    id: SharedString,
    label: SharedString,
    kind: DialogButtonKind,
    disabled: bool,
    shrink: bool,
    on_click: Option<ClickHandler>,
    focus: Option<FocusHandle>,
}

/// A dialog button with the given id, label and kind.
pub fn dialog_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    kind: DialogButtonKind,
) -> DialogButton {
    DialogButton {
        id: id.into(),
        label: label.into(),
        kind,
        disabled: false,
        shrink: false,
        on_click: None,
        focus: None,
    }
}

impl DialogButton {
    /// Whether the button is disabled: dimmed, not focusable and not clickable.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// A full action row shrinks the button and wraps its label (`flex: 0 1 auto`), as
    /// `.workspace-dialog-actions` does. GPUI measures text unwrapped at min-content, so only
    /// a multi-word label should take this: a one-word button keeps its width without it.
    pub fn shrink(mut self) -> Self {
        self.shrink = true;
        self
    }
    /// Uses a host-owned focus handle (to move focus to this control programmatically).
    pub fn focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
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
}

impl RenderOnce for DialogButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        let (fg, bg, border, hover) = match self.kind {
            DialogButtonKind::Secondary => {
                (t.text, gpui::transparent_black(), t.border, t.control_hover)
            }
            DialogButtonKind::SecondaryDestructive => (
                t.destructive,
                gpui::transparent_black(),
                t.border,
                t.control_hover,
            ),
            DialogButtonKind::Primary => (
                t.primary_foreground,
                t.accent,
                t.accent_border,
                t.primary_hover,
            ),
            // `filter: brightness(.94)` on hover.
            DialogButtonKind::Destructive => {
                let mut dim = t.destructive;
                dim.l *= 0.94;
                (gpui::white(), t.destructive, t.destructive, dim)
            }
        };
        let (element, _) = pressable(self.id.clone())
            .name(self.label.clone())
            .disabled(self.disabled)
            .focus(self.focus.clone())
            .ring(FocusRing::Scaled(2.0))
            .hover_style(move |s| s.bg(hover))
            .click_handler(self.on_click.clone())
            .build(window, cx);
        element
            .flex()
            .when(!self.shrink, |el| el.flex_none().whitespace_nowrap())
            .when(self.shrink, |el| el.flex_shrink_1().min_w_0().text_center())
            .items_center()
            .justify_center()
            .min_h(m.px(36.0))
            .px(m.px(13.0))
            .py(m.px(8.0))
            .rounded(m.px(8.0))
            .border(m.border(1.0))
            .border_color(border)
            .bg(bg)
            .text_color(fg)
            .text_size(m.px(12.0))
            .line_height(m.px(18.0))
            .font_weight(css_weight(600.0))
            .child(self.label.clone())
    }
}
