//! The shared floating windows: one
//! internal window per shared view over the work area: "Alterações Git", "Busca no
//! projeto" and "Relatórios do projeto".
//!
//! - **Stack**: opening a view that is already open raises it; a pointer press or focus
//!   inside a window raises it (the last one is active and paints on top); closing removes
//!   it. The stack is transient: sessions, positions of other windows and the saved layout
//!   are untouched.
//! - **Placement**: `fitFloatingFrame` inside the layer right of the rail, 12px from its
//!   edges; each kind starts offset by −70·k, +54·k from the first placement (Git k=0,
//!   Search 1, Tools 2). The position lives only while the window is open.
//! - **Frame**: the title grip drags (a cover takes the pointer meanwhile, like pointer
//!   capture), "Mover janela" moves with the arrows (1px, 10px with Shift; Enter confirms,
//!   Escape restores, leaving the button confirms), "Fechar" and Escape close. Opening
//!   focuses the close button; closing returns focus to the opener (or the kind's fallback)
//!   when it was inside. A press on a background window's close button closes it without
//!   moving the focus.
use geppio_core::shell::{HEADER, RAIL, STATUS};
use geppui::{Accessible, AutomationId, Metrics, Theme, icon_button};
use gpui::{
    AnyElement, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div,
};

use crate::i18n::Msg;
use crate::workbench::Workbench;

/// A shared view that can float (`SHARED_VIEWS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Git,
    Search,
    /// "Relatórios do projeto" ([`crate::tools_view`]).
    Tools,
}

impl Kind {
    /// The trace's name and the element ids' prefix.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Git => "git",
            Kind::Search => "search",
            Kind::Tools => "tools",
        }
    }
    /// The window's title.
    pub fn title(self) -> &'static str {
        match self {
            Kind::Git => geppio_core::git::TITLE,
            Kind::Search => geppio_core::search::texts::TITLE,
            Kind::Tools => geppio_core::workspace_tools::texts::TITLE,
        }
    }
    /// `floatingSize` in CSS px.
    pub fn size(self) -> (f32, f32) {
        match self {
            Kind::Git => (
                geppio_core::git::FLOATING_SIZE.0 as f32,
                geppio_core::git::FLOATING_SIZE.1 as f32,
            ),
            Kind::Search => (410.0, 350.0),
            Kind::Tools => (480.0, 400.0),
        }
    }
    /// The start offset's step (`stagger`).
    fn stagger(self) -> f32 {
        match self {
            Kind::Git => 0.0,
            Kind::Search => 1.0,
            Kind::Tools => 2.0,
        }
    }
    pub fn id(self, part: &str) -> SharedString {
        if part.is_empty() {
            SharedString::from(format!("{}-window", self.key()))
        } else {
            SharedString::from(format!("{}-window-{part}", self.key()))
        }
    }
}

/// A pointer drag of a title: the frame's origin, the pointer's start and the position to
/// restore on cancel.
type Drag = ((f32, f32), (f32, f32), Option<(f32, f32)>);

/// One open window.
#[derive(Clone, Debug)]
pub struct FloatingWindow {
    pub kind: Kind,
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
    pub fn get(&self, kind: Kind) -> Option<&FloatingWindow> {
        self.stack.iter().find(|w| w.kind == kind)
    }
    pub fn get_mut(&mut self, kind: Kind) -> Option<&mut FloatingWindow> {
        self.stack.iter_mut().find(|w| w.kind == kind)
    }
    pub fn is_open(&self, kind: Kind) -> bool {
        self.get(kind).is_some()
    }
    /// The window on top.
    pub fn active(&self) -> Option<Kind> {
        self.stack.last().map(|w| w.kind)
    }
    /// The kinds bottom to top.
    pub fn kinds(&self) -> Vec<Kind> {
        self.stack.iter().map(|w| w.kind).collect()
    }
    /// `open(id, trigger)`: a new window on top, or the open one raised; either way its close
    /// button takes the focus and `opener` becomes its focus return.
    pub fn open(&mut self, kind: Kind, opener: Option<FocusHandle>) {
        match self.get_mut(kind) {
            Some(w) => {
                w.opener = opener;
                w.focus_close = true;
            }
            None => self.stack.push(FloatingWindow {
                kind,
                position: None,
                move_origin: None,
                drag: None,
                opener,
                focus_close: true,
            }),
        }
        self.raise(kind);
    }
    /// `raiseFloatingPresentation`: `true` when the order changed.
    pub fn raise(&mut self, kind: Kind) -> bool {
        let Some(at) = self.stack.iter().position(|w| w.kind == kind) else {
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
    pub fn close(&mut self, kind: Kind) -> Option<FloatingWindow> {
        let at = self.stack.iter().position(|w| w.kind == kind)?;
        Some(self.stack.remove(at))
    }
    /// The window being dragged.
    fn dragging(&self) -> Option<Kind> {
        self.stack.iter().find(|w| w.drag.is_some()).map(|w| w.kind)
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

/// A kind's bounds: its position, else the first placement offset by its stagger, fitted.
pub fn kind_bounds(
    kind: Kind,
    area: (f32, f32),
    position: Option<(f32, f32)>,
) -> (f32, f32, f32, f32) {
    let size = kind.size();
    let start = position.unwrap_or_else(|| {
        let (x, y, _, _) = floating_bounds(area, size, None);
        let k = kind.stagger();
        (x - 70.0 * k, y + 54.0 * k)
    });
    floating_bounds(area, size, Some(start))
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

/// The move hint (`aria-describedby` of "Mover janela").
pub const MOVE_HINT: &str = "Use as setas para mover um pixel, ou dez com Shift. Enter confirma e Escape restaura a posição.";

impl Workbench {
    /// Opens `kind` (or raises it) and focuses its close button.
    pub(crate) fn floating_open(
        &mut self,
        kind: Kind,
        opener: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        self.floating.open(kind, opener);
        cx.notify();
    }

    /// Close or Escape: the window goes, and focus returns to the opener or the fallback when
    /// it was inside.
    pub(crate) fn floating_close(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(floating) = self.floating.close(kind) else {
            return;
        };
        let frame = geppui::button::registered_focus(&kind.id(""), cx);
        let inside = frame.contains_focused(window, cx);
        let modal = kind == Kind::Git && self.git.comparison.is_some();
        if inside && !modal {
            let target = floating
                .opener
                .filter(|opener| self.floating_opener_shown(opener, cx))
                .unwrap_or_else(|| self.floating_fallback(kind, cx));
            window.focus(&target, cx);
        }
        cx.notify();
    }

    /// `focusAvailable(opener)`: the opener is still on screen. The project chip always
    /// shows, a panel's window button only with its activity shown.
    fn floating_opener_shown(&self, opener: &FocusHandle, cx: &mut Context<Self>) -> bool {
        use geppio_core::apps::code::{CodeActivity, SidebarPresence};
        if *opener == self.triggers.project {
            return true;
        }
        let shown = |activity: CodeActivity| {
            self.code_active()
                && self.apps.code.activity == activity
                && self.code_sidebar_presence() != SidebarPresence::Collapsed
        };
        for (id, activity) in [
            ("code-search-window", CodeActivity::Search),
            ("code-git-window", CodeActivity::Git),
        ] {
            if *opener == geppui::button::registered_focus(&SharedString::from(id), cx) {
                return shown(activity);
            }
        }
        true
    }

    /// The control a closing window gives focus to when its opener is gone: the project
    /// chip on the Workbench, the view's rail control in GeppIO Code.
    pub(crate) fn floating_fallback(&self, kind: Kind, cx: &mut Context<Self>) -> FocusHandle {
        if !self.code_active() {
            return self.triggers.project.clone();
        }
        let id = match kind {
            Kind::Git => "code-activity-git",
            Kind::Search => "code-activity-search",
            Kind::Tools => "code-tools-window",
        };
        geppui::button::registered_focus(&SharedString::from(id), cx)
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
    pub(crate) fn floating_bounds_of(&self, kind: Kind) -> Option<(f32, f32, f32, f32)> {
        let floating = self.floating.get(kind)?;
        let (_, _, w, h) = self.floating_area();
        Some(kind_bounds(kind, (w, h), floating.position))
    }

    /// The pointer moved with a title grip held; `true` when it took the move.
    pub(crate) fn floating_move(
        &mut self,
        pos: (f32, f32),
        pressed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let (_, _, w, h) = self.floating_area();
        let Some(kind) = self.floating.dragging() else {
            return false;
        };
        let Some(floating) = self.floating.get_mut(kind) else {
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
            kind.size(),
            Some((origin.0 + pos.0 - start.0, origin.1 + pos.1 - start.1)),
        );
        floating.position = Some((x, y));
        cx.notify();
        true
    }

    /// The pointer was released; `true` when it ended a window drag.
    pub(crate) fn floating_up(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(kind) = self.floating.dragging() else {
            return false;
        };
        if let Some(floating) = self.floating.get_mut(kind) {
            floating.drag = None;
        }
        cx.notify();
        true
    }

    /// While a title is dragged, a cover over the whole window takes the pointer
    /// (a pointer capture).
    pub(crate) fn floating_drag_cover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.floating.dragging()?;
        let cover = div()
            .automation_id("floating-window-drag-cover")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .occlude()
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
            );
        Some(gpui::deferred(cover).with_priority(5).into_any_element())
    }

    /// Keys inside a window: Escape restores a keyboard move, cancels a drag or closes;
    /// with "Mover janela" on, the arrows move and Enter confirms.
    fn floating_key(
        &mut self,
        kind: Kind,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = &event.keystroke;
        let (_, _, w, h) = self.floating_area();
        let bounds = self.floating_bounds_of(kind);
        let modal = kind == Kind::Git && self.git.comparison.is_some();
        let Some(floating) = self.floating.get_mut(kind) else {
            return;
        };
        if k.key == "escape" && !modal {
            cx.stop_propagation();
            if let Some(origin) = floating.move_origin.take() {
                floating.position = Some(origin);
            } else if let Some((_, _, previous)) = floating.drag.take() {
                floating.position = previous;
            } else {
                self.floating_close(kind, window, cx);
                return;
            }
            cx.notify();
            return;
        }
        let moving = geppui::button::registered_focus(&kind.id("move"), cx).is_focused(window);
        if floating.move_origin.is_none() || !moving {
            return;
        }
        if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
            return;
        }
        // Enter confirms through the button's own activation (GPUI clicks on key up), which
        // toggles the move off.
        if let Some((x, y, _, _)) = bounds
            && let Some(next) =
                move_with_arrow(&k.key, k.modifiers.shift, (x, y), (w, h), kind.size())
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
        for kind in self.floating.kinds() {
            let frame = geppui::button::registered_focus(&kind.id(""), cx);
            if frame.contains_focused(window, cx) && self.floating.raise(kind) {
                cx.notify();
            }
        }
        let kinds = self.floating.kinds();
        let active = self.floating.active();
        kinds
            .into_iter()
            .filter_map(|kind| self.floating_layer(kind, active == Some(kind), m, t, window, cx))
            .collect()
    }

    /// One window and its layer (`FloatingView`).
    fn floating_layer(
        &mut self,
        kind: Kind,
        active: bool,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (ax, ay, aw, ah) = self.floating_area();
        let (x, y, w, h) = self.floating_bounds_of(kind)?;
        // Leaving "Mover janela" (blur) confirms the keyboard move.
        let move_focus = geppui::button::registered_focus(&kind.id("move"), cx);
        let close_focus = geppui::button::registered_focus(&kind.id("close"), cx);
        let floating = self.floating.get_mut(kind)?;
        if floating.move_origin.is_some() && !move_focus.is_focused(window) {
            floating.move_origin = None;
        }
        if floating.focus_close {
            floating.focus_close = false;
            window.focus(&close_focus, cx);
        }
        let moving = floating.move_origin.is_some();
        let content = match kind {
            Kind::Git => self.git_panel(crate::git_view::Surface::Window, true, false, m, t, cx),
            Kind::Search => {
                self.search_panel(crate::search_view::Surface::Window, m, t, window, cx)
            }
            Kind::Tools => self.tools_panel(m, t, window, cx),
        };
        let title = kind.title();
        // `tabIndex=-1`: the frame holds focus for Escape but is not a tab stop.
        let frame_focus = geppui::button::registered_focus(&kind.id(""), cx).tab_stop(false);
        let grip_focus = frame_focus.clone();
        let frame_inside = frame_focus.clone();
        let grip = div()
            .automation_id(kind.id("grip"))
            .accessible_name(title)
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
                    if let Some(floating) = this.floating.get_mut(kind)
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
                    .child(title),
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
                    icon_button(kind.id("move"), "arrows-pointing-out")
                        .label("Mover janela")
                        .color(t.text)
                        .pressed(moving)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(floating) = this.floating.get_mut(kind)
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
                icon_button(kind.id("close"), "x-mark")
                    .label(crate::i18n::t(Msg::CommonClose))
                    .color(t.text)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.floating_close(kind, window, cx)
                    })),
            );
        // The close button's place in window CSS px (the titlebar's last 32px button, 4px
        // from the right edge), for the background-close rule.
        let close_rect = (ax + x + w - 1.0 - 4.0 - 32.0, ay + y + 1.0, 32.0, 36.0);
        let frame = div()
            .automation_id(kind.id(""))
            .track_focus(&frame_focus)
            .key_context("FloatingWindow")
            .accessible(gpui::Role::Dialog, title)
            .aria_description(MOVE_HINT)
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
                if this.floating.raise(kind) {
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                this.floating_key(kind, e, window, cx)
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

    /// The trace's view of the stack: kinds bottom to top with their bounds and moves.
    pub(crate) fn trace_windows(&self) -> serde_json::Value {
        serde_json::json!(
            self.floating
                .kinds()
                .into_iter()
                .map(|kind| {
                    let w = self.floating.get(kind);
                    serde_json::json!({
                        "kind": kind.key(),
                        "bounds": self.floating_bounds_of(kind).map(|(x, y, w, h)| [x, y, w, h]),
                        "moving": w.is_some_and(|w| w.move_origin.is_some()),
                        "dragging": w.is_some_and(|w| w.drag.is_some()),
                    })
                })
                .collect::<Vec<_>>()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn kinds_start_staggered_and_git_keeps_its_place() {
        let area = (1232.0, 690.0);
        assert_eq!(
            kind_bounds(Kind::Git, area, None),
            (740.0, 24.0, 460.0, 390.0)
        );
        // Search: 410×350, first placement x 790, y 24, then −70, +54.
        assert_eq!(
            kind_bounds(Kind::Search, area, None),
            (720.0, 78.0, 410.0, 350.0)
        );
        assert_eq!(
            kind_bounds(Kind::Tools, area, None),
            (580.0, 132.0, 480.0, 400.0)
        );
        // A chosen position is kept (fitted).
        assert_eq!(
            kind_bounds(Kind::Search, area, Some((5000.0, -3.0))),
            (810.0, 12.0, 410.0, 350.0)
        );
    }

    #[test]
    fn the_stack_raises_reopens_and_closes() {
        let mut f = Floating::default();
        assert_eq!(f.active(), None);
        f.open(Kind::Git, None);
        f.open(Kind::Search, None);
        assert_eq!(f.kinds(), [Kind::Git, Kind::Search]);
        assert_eq!(f.active(), Some(Kind::Search));
        assert!(f.raise(Kind::Git));
        assert!(!f.raise(Kind::Git));
        assert_eq!(f.active(), Some(Kind::Git));
        // Opening an open view raises it and keeps one window per kind.
        f.get_mut(Kind::Search).unwrap().position = Some((1.0, 2.0));
        f.open(Kind::Search, None);
        assert_eq!(f.kinds(), [Kind::Git, Kind::Search]);
        assert_eq!(f.get(Kind::Search).unwrap().position, Some((1.0, 2.0)));
        assert!(f.close(Kind::Search).is_some());
        assert!(f.close(Kind::Search).is_none());
        assert_eq!(f.kinds(), [Kind::Git]);
        assert!(!f.raise(Kind::Tools));
        assert_eq!(Kind::Search.id("close").as_ref(), "search-window-close");
        assert_eq!(Kind::Git.id("").as_ref(), "git-window");
    }
}
