//! The splitter: the handle between two panes that sets the size of one of them, for a
//! split along either axis.
//!
//! The host keeps a [`SplitterState`] (the pane's size within its limits, [`SplitSize`])
//! and lays its panes out with [`SplitterState::size`]; [`splitter`] draws the handle. Sizes
//! are CSS pixels, the library's logical unit: the host places them with
//! [`crate::Metrics`]. The limits are enforced by the model, whatever moves the handle.
//!
//! The handle takes the focus and the keys ([`crate::keymap::layout::splitter`]): the arrows
//! along its axis move it a step (Shift: a long step), Home and End to its limits, Enter back
//! to its default size; a key that changes nothing neither redraws nor calls the host. The
//! pointer drags it, also outside the window (the pointer is captured until the button comes
//! up; the drag also ends when the button is found up or the window stops being the active
//! one), and a double click returns it to its default size. For assistive technology it is
//! a splitter with its name, orientation and its size as value between its limits.
mod model;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    App, Axis, Bounds, CursorStyle, DispatchPhase, Element, ElementId, EntityId, FocusHandle,
    GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, InteractiveElement, IntoElement,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    RenderOnce, SharedString, StatefulInteractiveElement, Style, StyleRefinement, Styled, Window,
    div, prelude::FluentBuilder, px, relative,
};

pub use model::SplitSize;

use crate::keymap::layout::splitter as keys;
use crate::{Accessible, AutomationId, metrics};

/// Which pane the splitter's size belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitSide {
    /// The pane before the handle (left or above): moving the handle forward grows it.
    Start,
    /// The pane after the handle (right or below): moving the handle forward shrinks it.
    End,
}

/// What a splitter calls with the pane's new size (CSS pixels).
pub type SizeHandler = Rc<dyn Fn(f32, &mut Window, &mut App)>;

/// A splitter's state; keep one per splitter in the owning view (clones share it).
#[derive(Clone)]
pub struct SplitterState(Rc<RefCell<Inner>>);

struct Inner {
    split: SplitSize,
    /// A drag: the pointer's position along the axis where it started (window pixels), the
    /// size then, and whether the window was the active one.
    drag: Option<(f32, f32, bool)>,
}

impl SplitterState {
    /// A splitter whose pane has this size and limits.
    pub fn new(split: SplitSize) -> Self {
        Self(Rc::new(RefCell::new(Inner { split, drag: None })))
    }

    /// The pane's size, CSS pixels.
    pub fn size(&self) -> f32 {
        self.0.borrow().split.size()
    }

    /// The size and its limits.
    pub fn split(&self) -> SplitSize {
        self.0.borrow().split
    }

    /// Sets the size, within the limits; whether it changed.
    pub fn set_size(&self, size: f32) -> bool {
        self.0.borrow_mut().split.set(size)
    }

    /// Sets the limits (the room the panes leave), the size kept within them; whether the
    /// size changed.
    pub fn set_limits(&self, min: f32, max: f32) -> bool {
        self.0.borrow_mut().split.set_limits(min, max)
    }

    /// Whether the pointer is dragging the handle.
    pub fn dragging(&self) -> bool {
        self.0.borrow().drag.is_some()
    }

    /// Changes the split with `f`; whether the size changed.
    fn change(&self, f: impl FnOnce(&mut SplitSize) -> bool) -> bool {
        f(&mut self.0.borrow_mut().split)
    }
}

/// A splitter's handle; build it with [`splitter`].
#[derive(IntoElement)]
pub struct Splitter {
    id: SharedString,
    state: SplitterState,
    axis: Axis,
    side: SplitSide,
    name: Option<SharedString>,
    steps: (f32, f32),
    thickness: f32,
    focus: Option<FocusHandle>,
    on_resize: Option<SizeHandler>,
    on_commit: Option<SizeHandler>,
    style: StyleRefinement,
}

/// The handle `id` of a split along `axis`: [`Axis::Horizontal`] for panes side by side (the
/// handle moves left and right), [`Axis::Vertical`] for panes one above the other. Its size
/// is the pane at the start; 6px thick, steps of 10px and 50px.
pub fn splitter(id: impl Into<SharedString>, state: &SplitterState, axis: Axis) -> Splitter {
    Splitter {
        id: id.into(),
        state: state.clone(),
        axis,
        side: SplitSide::Start,
        name: None,
        steps: (10.0, 50.0),
        thickness: 6.0,
        focus: None,
        on_resize: None,
        on_commit: None,
        style: StyleRefinement::default(),
    }
}

impl Splitter {
    /// The accessible name.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// Which pane the size belongs to (the start one by default).
    pub fn side(mut self, side: SplitSide) -> Self {
        self.side = side;
        self
    }
    /// The step of an arrow and of Shift with an arrow, CSS pixels.
    pub fn steps(mut self, step: f32, far: f32) -> Self {
        self.steps = (step, far);
        self
    }
    /// The handle's thickness across its axis, CSS pixels (6 by default).
    pub fn thickness(mut self, thickness: f32) -> Self {
        self.thickness = thickness;
        self
    }
    /// Uses a host-owned focus handle instead of the window's registered one for the id.
    pub fn focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }
    /// Called with the new size whenever it changes.
    pub fn on_resize(mut self, handler: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_resize = Some(Rc::new(handler));
        self
    }
    /// Called with the size once a change is complete: a key, a double click, or the end of
    /// a drag that changed it (to keep it, for example).
    pub fn on_commit(mut self, handler: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_commit = Some(Rc::new(handler));
        self
    }
}

impl Styled for Splitter {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// What the handle's keys and pointer share.
#[derive(Clone)]
struct Shared {
    state: SplitterState,
    axis: Axis,
    side: SplitSide,
    view: Option<EntityId>,
    focus: FocusHandle,
    on_resize: Option<SizeHandler>,
    on_commit: Option<SizeHandler>,
}

impl Shared {
    /// Redraws the handle's view.
    fn redraw(&self, window: &mut Window, cx: &mut App) {
        match self.view {
            Some(view) => cx.notify(view),
            None => window.refresh(),
        }
    }

    /// After a change of the size: redraws and tells the host; `commit` when complete.
    fn changed(&self, commit: bool, window: &mut Window, cx: &mut App) {
        self.redraw(window, cx);
        let size = self.state.size();
        if let Some(handler) = &self.on_resize {
            handler(size, window, cx);
        }
        if commit && let Some(handler) = &self.on_commit {
            handler(size, window, cx);
        }
    }

    /// A key's change of the split, when the handle holds the focus; the key goes on
    /// otherwise, or when it is not along the handle's axis.
    fn key<A: gpui::Action>(
        &self,
        along: Option<Axis>,
        f: impl Fn(&mut SplitSize) -> bool + 'static,
    ) -> impl Fn(&A, &mut Window, &mut App) + 'static {
        let shared = self.clone();
        move |_, window, cx| {
            if !shared.focus.is_focused(window) || along.is_some_and(|a| a != shared.axis) {
                cx.propagate();
                return;
            }
            if shared.state.change(&f) {
                shared.changed(true, window, cx);
            }
        }
    }

    /// The sign that turns a move forward along the axis into a change of the size.
    fn sign(&self) -> f32 {
        match self.side {
            SplitSide::Start => 1.0,
            SplitSide::End => -1.0,
        }
    }
}

impl RenderOnce for Splitter {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        let focus = crate::focus::control(&self.id, self.focus.clone(), window, cx);
        let shared = Shared {
            state: self.state.clone(),
            axis: self.axis,
            side: self.side,
            view: Some(window.current_view()),
            focus: focus.clone(),
            on_resize: self.on_resize.clone(),
            on_commit: self.on_commit.clone(),
        };
        let split = self.state.split();
        let (min, max) = split.limits();
        let lit = focus.is_focused(window) || self.state.dragging();
        let across = self.axis == Axis::Horizontal;
        let sign = shared.sign();
        let (step, far) = self.steps;
        let (back, forward) = (-sign, sign);
        let group = SharedString::from(format!("{}-handle", self.id));
        let line = div()
            .absolute()
            .bg(if lit { t.accent } else { t.border })
            .group_hover(group.clone(), move |s| s.bg(t.accent))
            .when(across, |el| {
                el.top_0().bottom_0().left(relative(0.5)).w(m.border(1.0))
            })
            .when(!across, |el| {
                el.left_0().right_0().top(relative(0.5)).h(m.border(1.0))
            });
        let mut handle = div()
            .automation_id(self.id.clone())
            .accessible_role(gpui::Role::Splitter)
            .when_some(self.name, |el, name| el.accessible_name(name))
            .aria_orientation(if across {
                gpui::Orientation::Vertical
            } else {
                gpui::Orientation::Horizontal
            })
            .aria_min_numeric_value(f64::from(min))
            .aria_max_numeric_value(f64::from(max))
            .aria_numeric_value(f64::from(split.size()))
            .track_focus(&focus)
            .key_context(keys::CONTEXT)
            .on_action(
                shared.key::<keys::Left>(Some(Axis::Horizontal), move |s| s.step(back * step)),
            )
            .on_action(
                shared.key::<keys::Right>(Some(Axis::Horizontal), move |s| s.step(forward * step)),
            )
            .on_action(shared.key::<keys::Up>(Some(Axis::Vertical), move |s| s.step(back * step)))
            .on_action(
                shared.key::<keys::Down>(Some(Axis::Vertical), move |s| s.step(forward * step)),
            )
            .on_action(
                shared.key::<keys::FarLeft>(Some(Axis::Horizontal), move |s| s.step(back * far)),
            )
            .on_action(
                shared
                    .key::<keys::FarRight>(Some(Axis::Horizontal), move |s| s.step(forward * far)),
            )
            .on_action(shared.key::<keys::FarUp>(Some(Axis::Vertical), move |s| s.step(back * far)))
            .on_action(
                shared.key::<keys::FarDown>(Some(Axis::Vertical), move |s| s.step(forward * far)),
            )
            .on_action(shared.key::<keys::Smallest>(None, SplitSize::to_min))
            .on_action(shared.key::<keys::Largest>(None, SplitSize::to_max))
            .on_action(shared.key::<keys::Reset>(None, SplitSize::reset))
            .group(group)
            .relative()
            .flex_none()
            .when(across, |el| el.w(m.px(self.thickness)).h_full())
            .when(!across, |el| el.h(m.px(self.thickness)).w_full())
            .child(line)
            .child(Grip { shared });
        gpui::prelude::Refineable::refine(handle.style(), &self.style);
        handle
    }
}

/// The handle's pointer: its hitbox, the press, the captured drag and its end.
struct Grip {
    shared: Shared,
}

impl Element for Grip {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style {
            position: gpui::Position::Absolute,
            ..Style::default()
        };
        style.inset.top = px(0.0).into();
        style.inset.left = px(0.0).into();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        // A drag ends when the window stops being the active one (after this frame).
        let started_active = self.shared.state.0.borrow().drag.is_some_and(|d| d.2);
        if started_active && !window.is_window_active() {
            let shared = self.shared.clone();
            window.defer(cx, move |window, cx| end(&shared, window, cx));
        }
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        _: &mut App,
    ) {
        let cursor = if self.shared.axis == Axis::Horizontal {
            CursorStyle::ResizeLeftRight
        } else {
            CursorStyle::ResizeUpDown
        };
        window.set_cursor_style(cursor, hitbox);
        let axis = self.shared.axis;
        let along = move |p: gpui::Point<Pixels>| {
            f32::from(if axis == Axis::Horizontal { p.x } else { p.y })
        };
        let (shared, down) = (self.shared.clone(), hitbox.clone());
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble
                || e.button != MouseButton::Left
                || !down.is_hovered(window)
            {
                return;
            }
            cx.stop_propagation();
            window.focus(&shared.focus, cx);
            if e.click_count == 2 {
                if shared.state.change(SplitSize::reset) {
                    shared.changed(true, window, cx);
                }
                return;
            }
            let size = shared.state.size();
            let active = window.is_window_active();
            shared.state.0.borrow_mut().drag = Some((along(e.position), size, active));
            window.capture_pointer(down.id);
            shared.redraw(window, cx);
        });
        let shared = self.shared.clone();
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
            let drag = shared.state.0.borrow().drag;
            let Some((start, size, _)) = drag.filter(|_| phase == DispatchPhase::Bubble) else {
                return;
            };
            if e.pressed_button != Some(MouseButton::Left) {
                // The button came up where the window did not see it.
                end(&shared, window, cx);
                return;
            }
            let scale = f32::from(metrics(window, cx).px(1.0)).max(f32::EPSILON);
            let to = size + shared.sign() * (along(e.position) - start) / scale;
            if shared.state.change(|s| s.set(to)) {
                shared.changed(false, window, cx);
            }
        });
        let shared = self.shared.clone();
        window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                end(&shared, window, cx);
            }
        });
    }
}

/// Ends a drag: the host hears the size once if the drag changed it.
fn end(shared: &Shared, window: &mut Window, cx: &mut App) {
    let Some((_, before, _)) = shared.state.0.borrow_mut().drag.take() else {
        return;
    };
    window.release_pointer();
    let moved = shared.state.size() != before;
    shared.redraw(window, cx);
    if moved && let Some(handler) = &shared.on_commit {
        handler(shared.state.size(), window, cx);
    }
}
