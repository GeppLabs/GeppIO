//! Pressable: the one implementation of what every pressable element shares.
//!
//! A [`Pressable`] is an element: a host styles it and adds its children as on a `div`,
//! without the window at hand:
//!
//! ```text
//! pressable("save").name("Save").on_click(save).px(m.px(11.0)).child("Save")
//! ```
//!
//! A component whose look follows the hover builds it with the window and reads the
//! [`PressState`] first:
//!
//! ```text
//! let (element, state) = pressable("save").name("Save").track_hover().build(window, cx);
//! element.bg(if state.hovered { hover } else { rest }).child("Save")
//! ```
//!
//! The element it builds carries:
//! - the automation id, the accessibility role (a button unless the caller says otherwise),
//!   the name and the selected, toggled, expanded and disabled states;
//! - the focus: the window's registered handle for the id ([`crate::focus::control`]) or the
//!   host's own, a tab stop while enabled, and the keyboard focus ring ([`FocusRing`]);
//! - activation: a pointer click, and the keymap's
//!   [`Activate`](crate::keymap::controls::pressable::Activate) action (Enter or Space by
//!   default) while the element itself holds the focus, once per press: the key's
//!   auto-repeat while it is held is ignored, also when the first press moved the focus to
//!   another pressable element. The action marks the press and the element's own key-down
//!   listener acts on it in the same dispatch, where the key event says whether it is a
//!   repeat; a binding of the same keys in an enclosing context therefore still sees the
//!   key, and the element acts only if none of them takes it. The framework's built-in
//!   keyboard click is ignored, so the keys are only those of the installed keymap;
//! - hover: a style applied while the pointer is over the enabled element
//!   ([`Pressable::hover_style`]), and, when asked for ([`Pressable::track_hover`]) or when
//!   the element has a tooltip, a tracked hover with an eased progress for icon motion
//!   (reduced motion makes it instant) and the press that quiets the tooltip until the
//!   pointer leaves;
//! - the disabled state: dimmed, not focusable, not clickable, without a tooltip.
use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, AnyView, App, AppContext, ClickEvent, Context, Div, ElementId, Entity, FocusHandle,
    InteractiveElement, Interactivity, IntoElement, KeyDownEvent, KeyboardButton,
    KeyboardClickEvent, ParentElement, Render, RenderOnce, Role, SharedString, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, Toggled, Window, div,
    prelude::FluentBuilder, px,
};

use crate::keymap::controls::pressable as keys;
use crate::{Accessible, AutomationId, appearance, metrics, motion, motion::Transition};

#[cfg(test)]
mod tests;

/// A click handler of a pressable element.
pub type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

type FocusStyle = Box<dyn FnOnce(StyleRefinement) -> StyleRefinement>;

/// Hover progress of one element, animated as the icon `scale` transition.
pub struct HoverState {
    /// The pointer is over the element.
    pub hovered: bool,
    /// A press happened since the pointer entered: like a native `title`, the tooltip stays
    /// hidden until the pointer leaves.
    pub pressed: bool,
    progress: Transition,
}

/// Hover states a test reads back by element id. Empty unless a test asked for an id with
/// [`probe_hover`].
#[cfg(any(test, feature = "test-support", feature = "automation"))]
#[derive(Default)]
struct HoverProbes(std::collections::HashMap<SharedString, Option<Entity<HoverState>>>);

#[cfg(any(test, feature = "test-support", feature = "automation"))]
impl gpui::Global for HoverProbes {}

/// Test builds: keeps the hover state of the element `id` readable through
/// [`probed_hover`].
#[cfg(any(test, feature = "test-support", feature = "automation"))]
pub fn probe_hover(id: impl Into<SharedString>, cx: &mut App) {
    cx.default_global::<HoverProbes>()
        .0
        .entry(id.into())
        .or_insert(None);
}

/// Test builds: the probed element's hover progress at `now` and whether it animates. Read
/// only: a pending change is applied by the element itself when it renders.
#[cfg(any(test, feature = "test-support", feature = "automation"))]
pub fn probed_hover(id: &str, now: f64, cx: &App) -> Option<(f32, bool)> {
    let state = cx
        .try_global::<HoverProbes>()?
        .0
        .get(id)?
        .as_ref()?
        .read(cx);
    Some((
        state.progress.value(now) as f32,
        state.progress.animating(now),
    ))
}

/// Returns the element's hover state and its eased progress at frame time.
pub fn hover_state(
    id: &SharedString,
    window: &mut Window,
    cx: &mut App,
) -> (Entity<HoverState>, bool, f32) {
    let key = ElementId::Name(SharedString::from(format!("{id}::hover")));
    let state = window.use_keyed_state(key, cx, |_, _| HoverState {
        hovered: false,
        pressed: false,
        progress: Transition::new(0.0),
    });
    #[cfg(any(test, feature = "test-support", feature = "automation"))]
    if cx
        .try_global::<HoverProbes>()
        .is_some_and(|p| p.0.contains_key(id))
    {
        cx.global_mut::<HoverProbes>()
            .0
            .insert(id.clone(), Some(state.clone()));
    }
    let now = appearance(cx).clock.now();
    let (hovered, progress, animating) = state.update(cx, |s, _| {
        let p = s.progress.sample(now) as f32;
        (s.hovered, p, s.progress.animating(now))
    });
    if animating {
        window.request_animation_frame();
    }
    (state, hovered, progress)
}

/// Hover listener that animates a [`HoverState`] for the icon scale.
pub fn hover_listener(
    state: Entity<HoverState>,
) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    hover_listener_with(state, false)
}

/// [`hover_listener`], or when `still`, one that moves the progress at once: for an element
/// whose hover only shows its tooltip, which then asks for no frame while the pointer moves.
pub(crate) fn hover_listener_with(
    state: Entity<HoverState>,
    still: bool,
) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    move |hovered, _window, cx| {
        let duration = appearance(cx).duration(motion::duration::ICON_HOVER);
        let reduced = appearance(cx).reduced_motion || still;
        state.update(cx, |s, cx| {
            s.hovered = *hovered;
            if !*hovered {
                s.pressed = false;
            }
            // Icon scale has `transition: none` under reduced motion.
            s.progress.request(
                if *hovered { 1.0 } else { 0.0 },
                if reduced { 0.0 } else { duration },
                motion::EASE_OUT,
            );
            cx.notify();
        });
    }
}

/// Mouse-down listener that hides the element's tooltip until the pointer leaves.
pub fn press_listener(
    state: Entity<HoverState>,
) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    move |_, _, cx| {
        state.update(cx, |s, cx| {
            if !s.pressed {
                s.pressed = true;
                cx.notify();
            }
        });
    }
}

/// Mouse-move listener: a pointer arriving with a button held (a drag passing over) hides
/// the tooltip too, as no tooltip shows while a button is down.
pub fn drag_over_listener(
    state: Entity<HoverState>,
) -> impl Fn(&gpui::MouseMoveEvent, &mut Window, &mut App) + 'static {
    move |e, _, cx| {
        if e.pressed_button.is_some() {
            state.update(cx, |s, cx| {
                if !s.pressed {
                    s.pressed = true;
                    cx.notify();
                }
            });
        }
    }
}

struct TooltipView {
    text: SharedString,
}

impl Render for TooltipView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        div()
            .font_family(crate::fonts(cx).ui.name.clone())
            .text_size(m.px(12.0))
            .line_height(m.px(16.0))
            .px(m.px(8.0))
            .py(m.px(4.0))
            .rounded(m.px(6.0))
            .border(m.border(1.0))
            .border_color(t.border)
            .bg(t.elevated)
            .text_color(t.text)
            .shadow(vec![m.shadow(t.shadow_popover)])
            .child(self.text.clone())
    }
}

/// The GeppUI tooltip view, for hosts that attach tooltips to their own elements.
pub fn tooltip_view(text: impl Into<SharedString>, cx: &mut App) -> AnyView {
    let text = text.into();
    cx.new(|_| TooltipView { text }).into()
}

/// The tooltip builder of `text`, for `.tooltip(...)`.
pub(crate) fn tooltip(text: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| cx.new(|_| TooltipView { text: text.clone() }).into()
}

/// The keyboard focus look of a pressable element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FocusRing {
    /// No ring of its own (the caller draws one with [`Pressable::focus_style`], or none).
    None,
    /// A ring of the theme's ring colour this many logical pixels wide around the box, the
    /// same width at every zoom.
    Fixed(f32),
    /// A ring of the theme's ring colour this many CSS pixels wide around the box, scaled
    /// with the zoom.
    Scaled(f32),
}

/// What a pressable element shows at this frame, for the caller to choose its look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PressState {
    /// The pointer is over the element (tracked hover only; see [`Pressable::track_hover`]).
    /// It is reported even while the element is disabled: the caller decides what a hover
    /// over a disabled element shows.
    pub hovered: bool,
    /// The eased hover progress from 0 (out) to 1 (over), for icon motion; instant with
    /// reduced motion (tracked hover only).
    pub progress: f32,
    /// A press happened since the pointer entered: the tooltip stays hidden until the
    /// pointer leaves (tracked hover only).
    pub pressed: bool,
    /// The element is disabled.
    pub disabled: bool,
}

/// A pressable element; build it with [`pressable`]. It is styled, given children and
/// listened to as a `div` is; [`Pressable::build`] finishes it with the window at hand.
#[derive(IntoElement)]
pub struct Pressable {
    base: Stateful<Div>,
    id: SharedString,
    role: Role,
    name: Option<SharedString>,
    tooltip: Option<SharedString>,
    disabled: bool,
    dimmed: Option<f32>,
    focusable: bool,
    focus: Option<FocusHandle>,
    ring: FocusRing,
    focus_style: Option<FocusStyle>,
    hover_style: Option<FocusStyle>,
    track_hover: bool,
    selected: Option<bool>,
    toggled: Option<Toggled>,
    expanded: Option<bool>,
    on_click: Option<ClickHandler>,
}

/// A pressable element whose automation id is `id`: a button by default, focusable, with a
/// 2px fixed focus ring, dimmed to half opacity while disabled.
pub fn pressable(id: impl Into<SharedString>) -> Pressable {
    let id: SharedString = id.into();
    Pressable {
        base: div().automation_id(id.clone()),
        id,
        role: Role::Button,
        name: None,
        tooltip: None,
        disabled: false,
        dimmed: Some(0.5),
        focusable: true,
        focus: None,
        ring: FocusRing::Fixed(2.0),
        focus_style: None,
        hover_style: None,
        track_hover: false,
        selected: None,
        toggled: None,
        expanded: None,
        on_click: None,
    }
}

impl Styled for Pressable {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl ParentElement for Pressable {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.base.extend(elements)
    }
}

impl InteractiveElement for Pressable {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Pressable {}

impl RenderOnce for Pressable {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.build(window, cx).0
    }
}

impl Pressable {
    /// The accessibility role (a button by default).
    pub fn role(mut self, role: Role) -> Self {
        self.role = role;
        self
    }
    /// The accessible name.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// The accessible name, when there is one.
    pub fn name_opt(mut self, name: Option<SharedString>) -> Self {
        self.name = name;
        self
    }
    /// A `title`-like tooltip: shown while the pointer rests over the enabled element,
    /// hidden after a press until the pointer leaves. It tracks the hover.
    pub fn tooltip(mut self, text: Option<SharedString>) -> Self {
        self.tooltip = text;
        self
    }
    /// Whether the element is disabled: dimmed, not focusable, not clickable and without a
    /// tooltip; reported as disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// The opacity while disabled (half by default); `None` leaves the dimming to the
    /// caller.
    pub fn dimmed(mut self, opacity: Option<f32>) -> Self {
        self.dimmed = opacity;
        self
    }
    /// Whether the element takes the keyboard focus while enabled (it does by default). An
    /// element that does not is still clicked by the pointer and reported to assistive
    /// technology.
    pub fn focusable(mut self, focusable: bool) -> Self {
        self.focusable = focusable;
        self
    }
    /// Uses a host-owned focus handle (to move focus to this element programmatically)
    /// instead of the window's registered one.
    pub fn focus(mut self, handle: Option<FocusHandle>) -> Self {
        self.focus = handle;
        self
    }
    /// The keyboard focus ring.
    pub fn ring(mut self, ring: FocusRing) -> Self {
        self.ring = ring;
        self
    }
    /// A focus look of the caller's own, in place of the ring.
    pub fn focus_style(
        mut self,
        style: impl FnOnce(StyleRefinement) -> StyleRefinement + 'static,
    ) -> Self {
        self.focus_style = Some(Box::new(style));
        self
    }
    /// A style applied while the pointer is over the enabled element.
    pub fn hover_style(
        mut self,
        style: impl FnOnce(StyleRefinement) -> StyleRefinement + 'static,
    ) -> Self {
        self.hover_style = Some(Box::new(style));
        self
    }
    /// Tracks the hover in the element's state, so [`PressState`] reports it with its
    /// eased progress and the press since the pointer entered.
    pub fn track_hover(mut self) -> Self {
        self.track_hover = true;
        self
    }
    /// Whether the element is the selected one of its set (reported only when called).
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }
    /// The pressed or checked state of a toggle (reported only when called).
    pub fn toggled(mut self, toggled: Option<bool>) -> Self {
        self.toggled = toggled.map(|on| if on { Toggled::True } else { Toggled::False });
        self
    }
    /// Whether the content this element opens is shown (reported only when called).
    pub fn expanded(mut self, expanded: Option<bool>) -> Self {
        self.expanded = expanded;
        self
    }
    /// The handler called on a click or on [`Activate`](keys::Activate); it is not called
    /// while the element is disabled.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
    /// The handler of [`Pressable::on_click`], when there is one.
    pub fn click_handler(mut self, handler: Option<ClickHandler>) -> Self {
        self.on_click = handler;
        self
    }

    /// The element with its id, accessibility, focus, activation and hover, and its state at
    /// this frame. The caller adds its layout, colours and children.
    pub fn build(self, window: &mut Window, cx: &mut App) -> (Stateful<Div>, PressState) {
        let disabled = self.disabled;
        let tracked =
            (self.track_hover || self.tooltip.is_some()).then(|| hover_state(&self.id, window, cx));
        let mut state = PressState {
            disabled,
            ..PressState::default()
        };
        if let Some((hover, hovered, progress)) = &tracked {
            state.hovered = *hovered;
            state.progress = *progress;
            state.pressed = hover.read(cx).pressed;
        }
        let focus = crate::focus::control(&self.id, self.focus.clone(), window, cx);
        let ring_color = crate::theme(cx).ring;
        let focus_look: Option<FocusStyle> = match (self.focus_style, self.ring) {
            (Some(style), _) => Some(style),
            (None, FocusRing::None) => None,
            (None, FocusRing::Fixed(width)) => Some(ring_style(ring_color, px(width))),
            (None, FocusRing::Scaled(width)) => {
                Some(ring_style(ring_color, metrics(window, cx).px(width)))
            }
        };
        let focusable = self.focusable && !disabled;
        let handler = self.on_click.filter(|_| !disabled);
        let element = self
            .base
            .accessible_role(self.role)
            .when(disabled, |el| el.accessible_disabled())
            .when_some(self.name, |el, name| el.accessible_name(name))
            .when_some(self.selected, |el, selected| {
                el.accessible_selected(selected)
            })
            .when_some(self.toggled, |el, toggled| el.accessible_toggled(toggled))
            .when_some(self.expanded, |el, expanded| {
                el.accessible_expanded(expanded)
            })
            .when(focusable, |el| el.track_focus(&focus))
            .when_some(focus_look, |el, style| el.focus_visible(style))
            .when_some(self.dimmed.filter(|_| disabled), |el, opacity| {
                el.opacity(opacity)
            })
            .when(!disabled, |el| el.cursor_pointer())
            .when_some(self.hover_style.filter(|_| !disabled), |el, style| {
                el.hover(style)
            })
            .when_some(tracked.map(|(hover, _, _)| hover), |el, hover| {
                el.on_hover(hover_listener(hover.clone()))
                    .on_any_mouse_down(press_listener(hover.clone()))
                    .on_mouse_move(drag_over_listener(hover))
            })
            .when_some(
                self.tooltip.filter(|_| !state.pressed && !disabled),
                |el, text| el.tooltip(tooltip(text)),
            )
            .when_some(handler, |el, handler| {
                let pointer = handler.clone();
                el.on_click(move |event, window, cx| {
                    // Keys reach the element through the keymap's `Activate` only.
                    if !event.is_keyboard() {
                        pointer(event, window, cx);
                    }
                })
                .when(focusable, |el| {
                    let asked = Rc::new(Cell::new(false));
                    el.key_context(keys::CONTEXT)
                        .on_action(ask(focus.clone(), asked.clone()))
                        .on_key_down(activate(focus.clone(), asked, handler))
                })
            });
        (element, state)
    }
}

/// The focus ring: a `width` spread of `color` around the box.
fn ring_style(color: gpui::Hsla, width: gpui::Pixels) -> FocusStyle {
    Box::new(move |s: StyleRefinement| {
        s.shadow(vec![
            gpui::BoxShadow::new(px(0.0), px(0.0), color).spread_radius(width),
        ])
    })
}

/// The [`Activate`](keys::Activate) handler of the element focused through `own`: it marks
/// the press in `asked` for the element's key-down listener ([`activate`]), which sees
/// whether the key is a repeat, and lets the key go on to it. The mark lasts until the end
/// of this dispatch. With the focus elsewhere (a control inside) the key just goes on.
fn ask(
    own: FocusHandle,
    asked: Rc<Cell<bool>>,
) -> impl Fn(&keys::Activate, &mut Window, &mut App) + 'static {
    move |_, window, cx| {
        cx.propagate();
        if own.is_focused(window) {
            asked.set(true);
            let asked = asked.clone();
            cx.defer(move |_| asked.set(false));
        }
    }
}

/// The key-down listener of the element focused through `own`: a key marked by [`ask`] is a
/// keyboard click, once per press. The key's auto-repeat while held is taken and ignored.
fn activate(
    own: FocusHandle,
    asked: Rc<Cell<bool>>,
    handler: ClickHandler,
) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        if !asked.replace(false) || !own.is_focused(window) {
            return;
        }
        cx.stop_propagation();
        if event.is_held {
            return;
        }
        let click = ClickEvent::Keyboard(KeyboardClickEvent {
            button: KeyboardButton::Enter,
            bounds: gpui::Bounds::default(),
        });
        handler(&click, window, cx);
    }
}
