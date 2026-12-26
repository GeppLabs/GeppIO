//! The floating windows: one internal window over the work area for each surface that can float
//! ([`crate::surfaces`]). One whose surface nobody registered any more is not drawn.
//!
//! - **Stack**: opening a surface that is already open raises it; a pointer press or focus
//!   inside a window raises it (the last one is active and paints on top); closing removes
//!   it. The stack is transient: sessions, positions of other windows and the saved layout
//!   are untouched.
//! - **Placement**: `fitFloatingFrame` inside the layer right of the rail, 12px from its
//!   edges; each surface starts offset by −70·k, +54·k from the first placement, its k being
//!   `Floating::step`. The position lives only while the window is open.
//! - **Frame**: the title grip drags (a cover takes the pointer meanwhile, like pointer
//!   capture), "Mover janela" moves with the arrows (1px, 10px with Shift; Enter confirms,
//!   Escape restores, leaving the button confirms), "Fechar" and Escape close. Opening
//!   focuses the close button; closing returns focus to the opener (or the surface's fallback)
//!   when it was inside. A press on a background window's close button closes it without
//!   moving the focus.
use geppio_app_core::surfaces::{self, Presentation, Showing, Surface, SurfaceId};
use geppio_core::shell::{HEADER, RAIL, STATUS};
use geppui::{Accessible, AutomationId, Metrics, Theme, icon_button};
use gpui::{
    AnyElement, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div,
};

use crate::i18n::Msg;
use crate::workbench::Workbench;

/// The id of an element of the window whose surface has the key `key`; of the window itself
/// without a `part`.
pub fn window_id(key: &str, part: &str) -> SharedString {
    if part.is_empty() {
        SharedString::from(format!("{key}-window"))
    } else {
        SharedString::from(format!("{key}-window-{part}"))
    }
}

/// A pointer drag of a title: the frame's origin, the pointer's start and the position to
/// restore on cancel.
type Drag = ((f32, f32), (f32, f32), Option<(f32, f32)>);

/// One open window.
#[derive(Clone, Debug)]
pub struct FloatingWindow {
    pub surface: SurfaceId,
    /// The chosen position (layer CSS px); `None` is the start placement.
    pub position: Option<(f32, f32)>,
    /// "Mover janela" is on: the position to restore on Escape.
    pub move_origin: Option<(f32, f32)>,
    pub drag: Option<Drag>,
    /// The control focus returns to (the opener).
    opener: Option<FocusHandle>,
    /// Focus the close button at the next render.
    focus_close: bool,
}

/// The stack of open windows, the active one last.
#[derive(Clone, Debug, Default)]
pub struct Floating {
    stack: Vec<FloatingWindow>,
}

impl Floating {
    pub fn get(&self, id: &SurfaceId) -> Option<&FloatingWindow> {
        self.stack.iter().find(|w| w.surface == *id)
    }
    pub fn get_mut(&mut self, id: &SurfaceId) -> Option<&mut FloatingWindow> {
        self.stack.iter_mut().find(|w| w.surface == *id)
    }
    pub fn is_open(&self, id: &SurfaceId) -> bool {
        self.get(id).is_some()
    }
    /// The surfaces bottom to top.
    pub fn surfaces(&self) -> Vec<SurfaceId> {
        self.stack.iter().map(|w| w.surface.clone()).collect()
    }
    /// `open(id, trigger)`: a new window on top, or the open one raised; either way its close
    /// button takes the focus and `opener` becomes its focus return.
    pub fn open(&mut self, id: &SurfaceId, opener: Option<FocusHandle>) {
        match self.get_mut(id) {
            Some(w) => {
                w.opener = opener;
                w.focus_close = true;
            }
            None => self.stack.push(FloatingWindow {
                surface: id.clone(),
                position: None,
                move_origin: None,
                drag: None,
                opener,
                focus_close: true,
            }),
        }
        self.raise(id);
    }
    /// `raiseFloatingPresentation`: `true` when the order changed.
    pub fn raise(&mut self, id: &SurfaceId) -> bool {
        let Some(at) = self.stack.iter().position(|w| w.surface == *id) else {
            return false;
        };
        if at + 1 == self.stack.len() {
            return false;
        }
        let window = self.stack.remove(at);
        self.stack.push(window);
        true
    }
    /// `closeFloatingPresentation`.
    pub fn close(&mut self, id: &SurfaceId) -> Option<FloatingWindow> {
        let at = self.stack.iter().position(|w| w.surface == *id)?;
        Some(self.stack.remove(at))
    }
    /// The window being dragged.
    fn dragging(&self) -> Option<&SurfaceId> {
        let dragged = self.stack.iter().find(|w| w.drag.is_some());
        dragged.map(|w| &w.surface)
    }
}

/// `fitFloatingFrame` on one axis: the size within 12px edges and the clamped start.
fn floating_axis(available: f32, desired: f32, offset: Option<f32>, align_end: bool) -> (f32, f32) {
    let edge = 12f32.min(available / 2.0);
    let size = desired.min(available - 2.0 * edge);
    let end = available - size - edge;
    let start = offset.unwrap_or(if align_end { end - 20.0 } else { edge + 12.0 });
    (start.min(end).max(edge), size)
}

/// `fitFloatingFrame(area, preferred, position)`: x, y, width, height in the layer.
pub fn floating_bounds(
    area: (f32, f32),
    size: (f32, f32),
    position: Option<(f32, f32)>,
) -> (f32, f32, f32, f32) {
    let (x, w) = floating_axis(area.0, size.0, position.map(|p| p.0), true);
    let (y, h) = floating_axis(area.1, size.1, position.map(|p| p.1), false);
    (x, y, w, h)
}

/// The id of the control of GeppIO Code that opens a window: in the activity's panel, or in the
/// rail.
fn in_code(window: &surfaces::Floating) -> SharedString {
    format!("code-{}-window", window.key).into()
}

/// A window's bounds: its position, else the first placement offset by its step, fitted.
pub fn window_bounds(
    window: &surfaces::Floating,
    area: (f32, f32),
    position: Option<(f32, f32)>,
) -> (f32, f32, f32, f32) {
    let start = position.unwrap_or_else(|| {
        let (x, y, _, _) = floating_bounds(area, window.size, None);
        (x - 70.0 * window.step, y + 54.0 * window.step)
    });
    floating_bounds(area, window.size, Some(start))
}

/// `moveWithArrow`: one pixel, or ten with Shift, within the same bounds.
pub fn move_with_arrow(
    key: &str,
    shifted: bool,
    origin: (f32, f32),
    area: (f32, f32),
    size: (f32, f32),
) -> Option<(f32, f32)> {
    let (dx, dy) = match key {
        "left" => (-1.0, 0.0),
        "right" => (1.0, 0.0),
        "up" => (0.0, -1.0),
        "down" => (0.0, 1.0),
        _ => return None,
    };
    let step = if shifted { 10.0 } else { 1.0 };
    let (x, y, _, _) = floating_bounds(
        area,
        size,
        Some((origin.0 + step * dx, origin.1 + step * dy)),
    );
    Some((x, y))
}

impl Workbench {
    /// What the surface `id` says of its window, when it can float.
    fn floating_of(&self, id: &SurfaceId) -> Option<&surfaces::Floating> {
        self.surfaces.get(id).and_then(Surface::floating)
    }

    /// Whether the surface `id` has a dialog of its own open.
    fn floating_dialog(&self, id: &SurfaceId) -> bool {
        self.surfaces.get(id).is_some_and(|s| (s.dialog)(self))
    }

    /// Opens the window of the surface `id` (or raises it) and focuses its close button. A surface
    /// that cannot float opens none.
    pub(crate) fn floating_open(
        &mut self,
        id: &SurfaceId,
        opener: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        if self.floating_of(id).is_none() {
            return;
        }
        self.floating.open(id, opener);
        cx.notify();
    }

    /// Opens the window of the surface `id` from its control in GeppIO Code ([`in_code`]).
    pub(crate) fn floating_open_in_code(&mut self, id: &SurfaceId, cx: &mut Context<Self>) {
        let control = self.floating_of(id).map(in_code);
        let opener = control.map(|control| self.controls.handle(control, cx));
        self.floating_open(id, opener, cx);
    }

    /// The close button of the window of the surface `id`, while it is open.
    pub(crate) fn floating_close_button(
        &self,
        id: &SurfaceId,
        cx: &mut Context<Self>,
    ) -> Option<FocusHandle> {
        let own = self.floating_of(id).filter(|_| self.floating.is_open(id))?;
        Some(self.controls.handle(window_id(&own.key, "close"), cx))
    }

    /// Close or Escape: the window goes, and focus returns to the opener or the fallback when
    /// it was inside.
    pub(crate) fn floating_close(
        &mut self,
        id: &SurfaceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(floating) = self.floating.close(id) else {
            return;
        };
        let frame = self.floating_of(id).map(|own| window_id(&own.key, ""));
        let frame = frame.map(|frame| self.controls.handle(frame, cx));
        let inside = frame.is_some_and(|frame| frame.contains_focused(window, cx));
        if inside && !self.floating_dialog(id) {
            let target = floating
                .opener
                .filter(|opener| self.floating_opener_shown(opener, cx))
                .unwrap_or_else(|| self.floating_fallback(id, cx));
            window.focus(&target, cx);
        }
        cx.notify();
    }

    /// `focusAvailable(opener)`: the opener is still on screen. The project chip always
    /// shows, a panel's window button only with its activity shown.
    fn floating_opener_shown(&self, opener: &FocusHandle, cx: &mut Context<Self>) -> bool {
        use geppio_core::apps::code::SidebarPresence;
        if *opener == self.triggers.project {
            return true;
        }
        for surface in self.surfaces.iter() {
            if let (Some(own), Some(activity)) = (surface.floating(), surface.activity())
                && *opener == self.controls.handle(in_code(own), cx)
            {
                return self.code_active()
                    && activity.key == self.apps.code.activity.as_str()
                    && self.code_sidebar_presence() != SidebarPresence::Collapsed;
            }
        }
        true
    }

    /// The control a closing window gives focus to when its opener is gone: the project
    /// chip on the Workbench; in GeppIO Code its control in the rail, which is its activity or,
    /// without one, what opens the window.
    pub(crate) fn floating_fallback(&self, id: &SurfaceId, cx: &mut Context<Self>) -> FocusHandle {
        let surface = self.surfaces.get(id).filter(|_| self.code_active());
        let control = surface.and_then(|surface| {
            let activity = surface.activity();
            let activity = activity.map(|a| format!("code-activity-{}", a.key).into());
            activity.or_else(|| surface.floating().map(in_code))
        });
        match control {
            Some(control) => self.controls.handle(control, cx),
            None => self.triggers.project.clone(),
        }
    }

    /// The layer the windows live in (`.internal-view-layer`): the work area right of the
    /// rail, in window CSS px.
    pub(crate) fn floating_area(&self) -> (f32, f32, f32, f32) {
        let (w, h) = self.viewport;
        let top = HEADER as f32;
        (
            RAIL as f32,
            top,
            (w as f32 - RAIL as f32).max(0.0),
            (h as f32 - STATUS as f32 - top).max(0.0),
        )
    }

    /// An open window's bounds in the layer.
    pub(crate) fn floating_bounds_of(&self, id: &SurfaceId) -> Option<(f32, f32, f32, f32)> {
        let floating = self.floating.get(id)?;
        let (_, _, w, h) = self.floating_area();
        Some(window_bounds(
            self.floating_of(id)?,
            (w, h),
            floating.position,
        ))
    }

    /// The pointer moved with a title grip held; `true` when it took the move.
    pub(crate) fn floating_move(
        &mut self,
        pos: (f32, f32),
        pressed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let (_, _, w, h) = self.floating_area();
        let Some(id) = self.floating.dragging().cloned() else {
            return false;
        };
        let size = self.floating_of(&id).map(|own| own.size);
        let (Some(size), Some(floating)) = (size, self.floating.get_mut(&id)) else {
            return false;
        };
        let Some((origin, start, _)) = floating.drag else {
            return false;
        };
        if !pressed {
            floating.drag = None;
            cx.notify();
            return true;
        }
        let (x, y, _, _) = floating_bounds(
            (w, h),
            size,
            Some((origin.0 + pos.0 - start.0, origin.1 + pos.1 - start.1)),
        );
        floating.position = Some((x, y));
        cx.notify();
        true
    }

    /// The pointer was released; `true` when it ended a window drag.
    pub(crate) fn floating_up(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.floating.dragging().cloned() else {
            return false;
        };
        if let Some(floating) = self.floating.get_mut(&id) {
            floating.drag = None;
        }
        cx.notify();
        true
    }

    /// While a title is dragged, a cover over the whole window takes the pointer
    /// (a pointer capture).
    pub(crate) fn floating_drag_cover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.floating.dragging()?;
        let cover = crate::layers::cover("floating-window-drag-cover", |cover| {
            cover
                .cursor_grabbing()
                .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, _, cx| {
                    let m = this.metrics;
                    let pressed = e.pressed_button == Some(MouseButton::Left);
                    this.floating_move((m.css(e.position.x), m.css(e.position.y)), pressed, cx);
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _: &gpui::MouseUpEvent, _, cx| {
                        this.floating_up(cx);
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _: &gpui::MouseUpEvent, _, cx| {
                        this.floating_up(cx);
                    }),
                )
        });
        Some(cover.into_any_element())
    }

    /// Keys inside a window: Escape restores a keyboard move, cancels a drag or closes;
    /// with "Mover janela" on, the arrows move and Enter confirms.
    fn floating_key(
        &mut self,
        id: &SurfaceId,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = &event.keystroke;
        let (_, _, w, h) = self.floating_area();
        let bounds = self.floating_bounds_of(id);
        let dialog = self.floating_dialog(id);
        let Some((key, size)) = self.floating_of(id).map(|own| (own.key.clone(), own.size)) else {
            return;
        };
        let Some(floating) = self.floating.get_mut(id) else {
            return;
        };
        if k.key == "escape" && !dialog {
            cx.stop_propagation();
            if let Some(origin) = floating.move_origin.take() {
                floating.position = Some(origin);
            } else if let Some((_, _, previous)) = floating.drag.take() {
                floating.position = previous;
            } else {
                self.floating_close(id, window, cx);
                return;
            }
            cx.notify();
            return;
        }
        let grip = self.controls.handle(window_id(&key, "move"), cx);
        let moving = grip.is_focused(window);
        if floating.move_origin.is_none() || !moving {
            return;
        }
        if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
            return;
        }
        // Enter confirms through the button's own activation (GPUI clicks on key up), which
        // toggles the move off.
        if let Some((x, y, _, _)) = bounds
            && let Some(next) = move_with_arrow(&k.key, k.modifiers.shift, (x, y), (w, h), size)
        {
            cx.stop_propagation();
            floating.position = Some(next);
            cx.notify();
        }
    }

    /// The open windows, bottom to top, each in its own layer above the work area.
    pub(crate) fn floating_layers(
        &mut self,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        // Focus inside a window raises it (`onFocusCapture`).
        for id in self.floating.surfaces() {
            let frame = self.floating_of(&id).map(|own| window_id(&own.key, ""));
            let frame = frame.map(|frame| self.controls.handle(frame, cx));
            let inside = frame.is_some_and(|frame| frame.contains_focused(window, cx));
            if inside && self.floating.raise(&id) {
                cx.notify();
            }
        }
        // The one on top is the last that is drawn: one whose surface went away is not.
        let mut open = self.floating.surfaces();
        open.retain(|id| self.floating_of(id).is_some());
        let active = open.last();
        open.iter()
            .filter_map(|id| self.floating_layer(id, active == Some(id), m, t, window, cx))
            .collect()
    }

    /// One window and its layer (`FloatingView`).
    fn floating_layer(
        &mut self,
        id: &SurfaceId,
        active: bool,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (ax, ay, aw, ah) = self.floating_area();
        let (x, y, w, h) = self.floating_bounds_of(id)?;
        let surface = self.surfaces.get(id)?;
        let (title, key) = (surface.title(), surface.floating()?.key.clone());
        let part = |part: &str| window_id(&key, part);
        // Leaving "Mover janela" (blur) confirms the keyboard move.
        let move_focus = self.controls.handle(part("move"), cx);
        let close_focus = self.controls.handle(part("close"), cx);
        let floating = self.floating.get_mut(id)?;
        if floating.move_origin.is_some() && !move_focus.is_focused(window) {
            floating.move_origin = None;
        }
        if floating.focus_close {
            floating.focus_close = false;
            window.focus(&close_focus, cx);
        }
        let moving = floating.move_origin.is_some();
        // Without the border and the title bar.
        let showing = Showing {
            at: Presentation::Floating,
            width: w - 2.0,
            height: h - 2.0 - 36.0,
            m,
            t,
        };
        let content = self.surface_content(id, showing, window, cx);
        let tr = crate::i18n::tr(cx);
        // `tabIndex=-1`: the frame holds focus for Escape but is not a tab stop.
        let frame_focus = self.controls.handle(part(""), cx).tab_stop(false);
        let grip_focus = frame_focus.clone();
        let own = || id.clone();
        let (held, moved, closed, raised, typed) = (own(), own(), own(), own(), own());
        let frame_inside = frame_focus.clone();
        let grip = div()
            .automation_id(part("grip"))
            .accessible_name(title.clone())
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .px(m.px(10.0))
            .cursor_grab()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    let z = this.metrics.zoom;
                    let pos = (f32::from(e.position.x) / z, f32::from(e.position.y) / z);
                    if let Some(floating) = this.floating.get_mut(&held)
                        && floating.drag.is_none()
                    {
                        floating.drag = Some(((x, y), pos, floating.position));
                    }
                    // A drag takes the window's focus unless it already holds it.
                    if !grip_focus.contains_focused(window, cx) {
                        window.focus(&grip_focus, cx);
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(m.px(13.0))
                    .line_height(m.px(18.0))
                    .child(title.clone()),
            );
        let titlebar = div()
            .flex()
            .flex_none()
            .h(m.px(36.0))
            .items_center()
            .pr(m.px(4.0))
            .border_b(m.border(1.0))
            .border_color(t.border)
            .child(grip)
            .child(
                div().relative().child(
                    icon_button(part("move"), "arrows-pointing-out")
                        .label(tr.t(Msg::CommonMoveWindow))
                        .color(t.text)
                        .pressed(moving)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(floating) = this.floating.get_mut(&moved)
                                && floating.drag.is_none()
                            {
                                floating.move_origin = if floating.move_origin.is_some() {
                                    None
                                } else {
                                    Some((x, y))
                                };
                                cx.notify();
                            }
                        })),
                ),
            )
            .child(
                icon_button(part("close"), "x-mark")
                    .label(tr.t(Msg::CommonClose))
                    .color(t.text)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.floating_close(&closed, window, cx)
                    })),
            );
        // The close button's place in window CSS px (the titlebar's last 32px button, 4px
        // from the right edge), for the background-close rule.
        let close_rect = (ax + x + w - 1.0 - 4.0 - 32.0, ay + y + 1.0, 32.0, 36.0);
        let frame = div()
            .automation_id(part(""))
            .track_focus(&frame_focus)
            .key_context("FloatingWindow")
            .accessible(gpui::Role::Dialog, title)
            // The move hint (`aria-describedby` of "Mover janela").
            .aria_description(tr.t(Msg::CommonMoveWindowHint))
            .absolute()
            .left(m.px(x))
            .top(m.px(y))
            .w(m.px(w))
            .h(m.px(h))
            .flex()
            .flex_col()
            .occlude()
            .border(m.border(1.0))
            .border_color(t.border)
            .rounded(m.px(12.0))
            .bg(t.surface)
            .text_color(t.text)
            .shadow(vec![m.shadow(t.shadow_side)])
            .overflow_hidden()
            .capture_any_mouse_down(cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                // Clicking Close on a background window must leave the current editor,
                // field or sibling window focused.
                let z = this.metrics.zoom;
                let (px, py) = (f32::from(e.position.x) / z, f32::from(e.position.y) / z);
                let (cx0, cy0, cw, ch) = close_rect;
                let on_close = px >= cx0 && px < cx0 + cw && py >= cy0 && py < cy0 + ch;
                if !active && on_close && !frame_inside.contains_focused(window, cx) {
                    window.prevent_default();
                    return;
                }
                if this.floating.raise(&raised) {
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                this.floating_key(&typed, e, window, cx)
            }))
            .child(titlebar)
            .child(div().flex_1().min_h_0().child(content));
        Some(
            div()
                .absolute()
                .left(m.px(ax))
                .top(m.px(ay))
                .w(m.px(aw))
                .h(m.px(ah))
                .child(frame)
                .into_any_element(),
        )
    }

    /// The trace's view of the stack: the windows bottom to top with their bounds and moves.
    pub(crate) fn trace_windows(&self) -> serde_json::Value {
        serde_json::json!(
            self.floating
                .surfaces()
                .into_iter()
                .filter_map(|id| {
                    let kind = self.floating_of(&id)?.key.to_string();
                    let w = self.floating.get(&id);
                    Some(serde_json::json!({
                        "kind": kind,
                        "bounds": self.floating_bounds_of(&id).map(|(x, y, w, h)| [x, y, w, h]),
                        "moving": w.is_some_and(|w| w.move_origin.is_some()),
                        "dragging": w.is_some_and(|w| w.drag.is_some()),
                    }))
                })
                .collect::<Vec<_>>()
        )
    }
}

#[cfg(test)]
mod tests {
    use geppio_app_core::surfaces::{GIT_CHANGES, PROJECT_REPORTS, PROJECT_SEARCH};

    use super::*;

    /// The first place of the surface's window, or the fitted `position`.
    fn place(id: &SurfaceId, position: Option<(f32, f32)>) -> (f32, f32, f32, f32) {
        let surfaces = crate::surfaces::built_in(false);
        let own = surfaces.get(id).and_then(Surface::floating);
        window_bounds(own.expect("it can float"), (1232.0, 690.0), position)
    }

    /// `fitFloatingFrame` and `moveWithArrow`: the first placement sits 20px from the right
    /// and 24px from the top inside 12px edges; moves clamp to the same edges.
    #[test]
    fn s81_floating_bounds_and_arrow_moves() {
        let area = (1232.0, 690.0);
        let size = (460.0, 390.0);
        assert_eq!(
            floating_bounds(area, size, None),
            (740.0, 24.0, 460.0, 390.0)
        );
        assert_eq!(
            move_with_arrow("left", false, (740.0, 24.0), area, size),
            Some((739.0, 24.0))
        );
        assert_eq!(
            move_with_arrow("down", true, (740.0, 24.0), area, size),
            Some((740.0, 34.0))
        );
        assert_eq!(
            move_with_arrow("up", true, (740.0, 14.0), area, size),
            Some((740.0, 12.0))
        );
        assert_eq!(
            move_with_arrow("right", true, (758.0, 24.0), area, size),
            Some((760.0, 24.0))
        );
        assert_eq!(
            move_with_arrow("enter", false, (740.0, 24.0), area, size),
            None
        );
        // A small area shrinks the frame to fit inside the edges.
        assert_eq!(
            floating_bounds((300.0, 200.0), size, None),
            (12.0, 12.0, 276.0, 176.0)
        );
    }

    #[test]
    fn windows_start_staggered_and_git_keeps_its_place() {
        assert_eq!(place(&GIT_CHANGES, None), (740.0, 24.0, 460.0, 390.0));
        // Search: 410×350, first placement x 790, y 24, then −70, +54.
        assert_eq!(place(&PROJECT_SEARCH, None), (720.0, 78.0, 410.0, 350.0));
        assert_eq!(place(&PROJECT_REPORTS, None), (580.0, 132.0, 480.0, 400.0));
        // A chosen position is kept (fitted).
        assert_eq!(
            place(&PROJECT_SEARCH, Some((5000.0, -3.0))),
            (810.0, 12.0, 410.0, 350.0)
        );
    }

    #[test]
    fn the_stack_raises_reopens_and_closes() {
        let mut f = Floating::default();
        let top = |f: &Floating| f.surfaces().last().cloned();
        assert_eq!(top(&f), None);
        f.open(&GIT_CHANGES, None);
        f.open(&PROJECT_SEARCH, None);
        assert_eq!(f.surfaces(), [GIT_CHANGES, PROJECT_SEARCH]);
        assert_eq!(top(&f), Some(PROJECT_SEARCH));
        assert!(f.raise(&GIT_CHANGES));
        assert!(!f.raise(&GIT_CHANGES));
        assert_eq!(top(&f), Some(GIT_CHANGES));
        // Opening one that is open raises it: a surface has one window.
        f.get_mut(&PROJECT_SEARCH).unwrap().position = Some((1.0, 2.0));
        f.open(&PROJECT_SEARCH, None);
        assert_eq!(f.surfaces(), [GIT_CHANGES, PROJECT_SEARCH]);
        assert_eq!(f.get(&PROJECT_SEARCH).unwrap().position, Some((1.0, 2.0)));
        assert!(f.close(&PROJECT_SEARCH).is_some());
        assert!(f.close(&PROJECT_SEARCH).is_none());
        assert_eq!(f.surfaces(), [GIT_CHANGES]);
        assert!(!f.raise(&PROJECT_REPORTS));
        assert_eq!(window_id("search", "close").as_ref(), "search-window-close");
        assert_eq!(window_id("git", "").as_ref(), "git-window");
    }
}
