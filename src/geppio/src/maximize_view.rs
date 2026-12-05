//! Maximize and restore of a Main widget, for the Explorer,
//! file editor and terminal widgets, the surfaces this host can show maximized.
//!
//! - The frame header's "Maximizar {0}" / "Restaurar {0}" button (`.widget-surface-actions`,
//!   arrows pointing out/in) shows outside Edit and recovery on a surface the core rule
//!   `maximizable_surface` accepts (its type allows it, it sits in Main, Normal
//!   presentation) while no other surface is maximized.
//! - Expanded, the frame covers the whole Main viewport above the other Main frames and the
//!   panels; a backdrop between them takes the pointer. It blurs only while
//!   the frame moves (`backdrop-filter` animates to `blur(2px)` and back to its resting
//!   `blur(0px)`, so a settled backdrop is clear); GPUI has no backdrop blur, so the motion
//!   tints Main's other frames with the floating Sidebar's tint instead (a recorded
//!   difference). The bare workspace is never tinted (a blur leaves it unchanged), so the
//!   frame's rounded corners show the workspace, not a square, during and after the motion.
//! - The frame and the backdrop move on the region motion (340ms, region easing) from the
//!   frame's rectangle to the viewport and back; reduced motion jumps. A restore clears the
//!   state when it lands, and the frame returns to its region in that same render (the
//!   motion advances before the region frames are built). Nothing is saved, enters the
//!   history or duplicates a surface.
//! - The state clears when the experience changes, when Edit begins and as soon as the
//!   surface is no longer eligible; the frame then shows at its placement at once, without a
//!   motion (the flight is cancelled when the maximize motion goes
//!   away). Escape does not restore; the Main pair dividers
//!   and the docked panels' splitters are hidden meanwhile.
use geppio_core::layout::Region;
use geppio_core::workbench::maximize::{Maximize, Phase, maximizable_surface};
use geppui::{Accessible, AutomationId, Metrics, Rect, Theme, Tween, icon, motion};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};

use crate::edit_view::scene;
use crate::i18n::Msg;
use crate::widgets;
use crate::workbench::Workbench;

/// The widget types this host can show maximized.
const MAXIMIZE_TYPES: [&str; 4] = [
    "host:file-explorer",
    "host:file-editor",
    "host:terminal",
    geppio_core::git::WIDGET_TYPE,
];

/// The maximize presentation of this window.
#[derive(Default)]
pub struct MaximizeUi {
    pub state: Maximize,
    /// The frame's motion and the serial it belongs to.
    motion: Option<(u64, Tween)>,
    /// The rectangle painted last (window CSS px): the next motion starts there.
    drawn: Option<Rect>,
    /// The serial whose motion already ended.
    settled: Option<u64>,
    /// What this render draws (set by `maximize_advance`, before the region frames).
    shown: Option<Shown>,
}

/// The maximized frame of one render: its rectangle (window CSS px) and the backdrop's tint.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    rect: Rect,
    backdrop: f32,
    /// The frame is still moving (another animation frame is needed).
    moving: bool,
}

impl MaximizeUi {
    /// One render's step of the motion: starts the motion of a new toggle where the frame
    /// was painted (or at its placement), settles it when it lands (or when the geometry
    /// changes under it) and returns what to draw. A landed restore clears the state and
    /// returns nothing, so the region draws the frame in the same render. `normal` is the
    /// frame's placement and `full` the Main viewport (window CSS px).
    fn advance(&mut self, normal: Rect, full: Rect, now: f64, reduced: bool) -> Option<Shown> {
        let state = self.state.state()?.clone();
        let target = if state.expanded() { full } else { normal };
        let started = self.motion.as_ref().map(|(serial, _)| *serial);
        if started != Some(state.serial) && self.settled != Some(state.serial) {
            let from = self.drawn.unwrap_or(normal);
            if reduced || from == target || state.phase == Phase::Expanded {
                self.motion = None;
                self.settled = Some(state.serial);
                self.state.finish(state.serial);
            } else {
                self.motion = Some((
                    state.serial,
                    Tween {
                        from,
                        to: target,
                        start_ms: now,
                        duration_ms: motion::duration::REGION,
                        easing: motion::REGION,
                    },
                ));
            }
        }
        let mut shown = Shown {
            rect: target,
            backdrop: 0.0,
            moving: false,
        };
        if let Some((serial, tween)) = self.motion.as_ref() {
            // A geometry change during the motion (viewport, placement) settles at once.
            if tween.done(now) || reduced || tween.to != target {
                let serial = *serial;
                self.motion = None;
                self.settled = Some(serial);
                self.state.finish(serial);
            } else {
                let progress = tween.progress(now);
                shown.rect = tween.at(now);
                // The tint stands in for the blur, which exists only during the motion.
                shown.backdrop = if state.expanded() {
                    progress
                } else {
                    1.0 - progress
                };
                shown.moving = true;
            }
        }
        if self.state.state().is_none() {
            self.drawn = None;
            return None;
        }
        self.drawn = Some(shown.rect);
        Some(shown)
    }
}

impl Workbench {
    /// Whether the surface `id` may show the maximize button (outside Edit and recovery, for the types this host can maximize).
    pub(crate) fn maximizable(&self, id: &str) -> bool {
        let draft = self.session.draft();
        !self.editing()
            && !self.session.recovery()
            && draft
                .type_of(id)
                .is_some_and(|t| MAXIMIZE_TYPES.contains(&t))
            && maximizable_surface(draft, self.session.registry(), id)
    }

    /// The maximized surface while it is still eligible (`maximizedSurface`).
    pub(crate) fn maximized_surface(&self) -> Option<&str> {
        let state = self.maximize.state.state()?;
        (!self.code_active() && self.maximizable(&state.id)).then_some(state.id.as_str())
    }

    /// Drops the state of a surface that lost its eligibility (`useEffect` → `clear`).
    pub(crate) fn maximize_sync(&mut self) {
        if self.maximize.state.state().is_some() && self.maximized_surface().is_none() {
            self.maximize_clear();
        }
    }

    /// `maximize.clear()`: experience change, Edit, lost eligibility.
    pub(crate) fn maximize_clear(&mut self) {
        self.maximize.state.clear();
        self.maximize.motion = None;
        self.maximize.drawn = None;
        self.maximize.settled = None;
        self.maximize.shown = None;
    }

    /// Advances the maximize motion of this render. Runs before the region frames are built:
    /// a restore that lands here leaves the frame to its region in the same render (built
    /// after the region frames, the landing left Main without the frame until something
    /// else repainted the window).
    pub(crate) fn maximize_advance(
        &mut self,
        now: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.maximize.shown = None;
        let Some(id) = self.maximized_surface().map(str::to_owned) else {
            return;
        };
        let (_, frames, _) = scene(&self.session, &self.ports.surfaces);
        let Some(frame) = frames
            .into_iter()
            .find(|f| f.id == id && f.region == Region::Main)
        else {
            return;
        };
        let normal = self.window_rect(&frame);
        let full = self.edit.panel.full_main;
        let reduced = geppui::appearance(cx).reduced_motion;
        self.maximize.shown = self.maximize.advance(normal, full, now, reduced);
        if self.maximize.shown.is_some_and(|s| s.moving) {
            window.request_animation_frame();
        }
    }

    fn maximize_toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.maximizable(id) {
            return;
        }
        self.maximize.state.toggle(id);
        cx.notify();
    }

    /// The header button (`.widget-surface-actions .ui-icon-button`: 24px, bordered, on the
    /// surface colour, 9px from the top and right edges).
    pub(crate) fn maximize_button(
        &self,
        id: &str,
        fixture: &str,
        expanded: bool,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = crate::i18n::t(widgets::title(fixture));
        let label: SharedString = crate::i18n::t(if expanded {
            Msg::WidgetsRestoreNamed
        } else {
            Msg::WidgetsMaximizeNamed
        })
        .replace("{0}", &title)
        .into();
        let key = SharedString::from(format!("maximize-{}", crate::identity::kebab(id)));
        let surface = id.to_owned();
        let ring = t.ring;
        let button = div()
            .automation_id(key.clone())
            .accessible(gpui::Role::Button, label.clone())
            .track_focus(&geppui::button::registered_focus(&key, cx))
            .focus_visible(move |s| {
                s.shadow(vec![
                    gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), ring)
                        .spread_radius(gpui::px(2.0)),
                ])
            })
            .size(m.px(24.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(m.px(5.0))
            .border(m.border(1.0))
            .border_color(t.border)
            .bg(t.surface)
            .hover(move |s| s.bg(t.control_hover))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| this.maximize_toggle(&surface, cx)))
            .child(
                icon(
                    if expanded {
                        "arrows-pointing-in"
                    } else {
                        "arrows-pointing-out"
                    },
                    m,
                )
                .size(16.0)
                .color(t.text),
            );
        div()
            .absolute()
            .top(m.px(9.0))
            .right(m.px(9.0))
            .child(geppui::titled(button, key, Some(label)))
            .into_any_element()
    }

    /// The backdrop and the maximized frame, above Main's frames and panels, as
    /// `maximize_advance` placed them in this render.
    pub(crate) fn maximize_layer(
        &mut self,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(id) = self.maximized_surface().map(str::to_owned) else {
            return Vec::new();
        };
        let (Some(state), Some(drawn)) =
            (self.maximize.state.state().cloned(), self.maximize.shown)
        else {
            return Vec::new();
        };
        let (_, frames, _) = scene(&self.session, &self.ports.surfaces);
        let Some(frame) = frames
            .iter()
            .find(|f| f.id == id && f.region == Region::Main)
            .cloned()
        else {
            return Vec::new();
        };
        let full = self.edit.panel.full_main;
        let (shown, backdrop) = (drawn.rect, drawn.backdrop);
        // The tint stands in for the blur where the blur shows: over Main's other frames
        // (rounded like them), never over the bare workspace, where a blur changes nothing.
        // A tint over the whole viewport drew its square corners behind the moving frame's
        // rounded ones, since the frame's box meets the viewport's corners.
        let tints: Vec<AnyElement> = if backdrop > 0.0 {
            frames
                .iter()
                .filter(|f| f.region == Region::Main && f.id != id)
                .map(|f| {
                    let r = self.window_rect(f);
                    let at = m.place(Rect::new(r.x - full.x, r.y - full.y, r.w, r.h));
                    div()
                        .absolute()
                        .left(at.left)
                        .top(at.top)
                        .w(at.width)
                        .h(at.height)
                        .rounded(m.px(12.0))
                        .bg(t.peek_backdrop.opacity(backdrop))
                        .into_any_element()
                })
                .collect()
        } else {
            Vec::new()
        };
        let content = if frame.fixture == widgets::FILE_EDITOR {
            self.document_card(shown.w - 2.0, false, m, t, window, cx)
                .into_any_element()
        } else if frame.fixture == widgets::TERMINAL {
            self.terminal_panel(false, m, t, cx)
        } else if frame.fixture == widgets::GIT_CHANGES {
            self.git_panel(crate::git_view::Surface::Widget, true, false, m, t, cx)
        } else {
            self.explorer_panel(shown.w - 2.0, shown.h - 2.0 - 42.0, true, false, m, t, cx)
        };
        let scroll = self.scroll_handle(&format!("maximized-{id}"));
        let card = widgets::frame(
            &frame.fixture,
            false,
            m,
            t,
            content,
            &scroll,
            widgets::FrameLook {
                fill: true,
                surface_actions: true,
                ..Default::default()
            },
        );
        let button = self.maximize_button(&id, &frame.fixture, state.expanded(), m, t, cx);
        let viewport = m.place(full);
        let at = m.place(Rect::new(
            shown.x - full.x,
            shown.y - full.y,
            shown.w,
            shown.h,
        ));
        vec![
            // `.maximize-backdrop` over the Main viewport: it takes the pointer.
            div()
                .id("maximize-backdrop")
                .absolute()
                .left(viewport.left)
                .top(viewport.top)
                .w(viewport.width)
                .h(viewport.height)
                .overflow_hidden()
                .occlude()
                .children(tints)
                .into_any_element(),
            // The frame, clipped to the Main viewport like every Main frame.
            div()
                .absolute()
                .left(viewport.left)
                .top(viewport.top)
                .w(viewport.width)
                .h(viewport.height)
                .overflow_hidden()
                .child(
                    div()
                        .id(SharedString::from(format!("maximized-{id}")))
                        .absolute()
                        .left(at.left)
                        .top(at.top)
                        .w(at.width)
                        .h(at.height)
                        .occlude()
                        .child(card)
                        .child(button),
                )
                .into_any_element(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NORMAL: Rect = Rect {
        x: 342.0,
        y: 105.0,
        w: 180.0,
        h: 255.0,
    };
    const FULL: Rect = Rect {
        x: 342.0,
        y: 105.0,
        w: 927.0,
        h: 494.0,
    };

    fn phase(ui: &MaximizeUi) -> Option<Phase> {
        ui.state.state().map(|s| s.phase)
    }

    #[test]
    fn the_motion_tints_only_while_moving_and_a_landed_restore_leaves_nothing_to_draw() {
        let mut ui = MaximizeUi::default();
        ui.state.toggle("a");
        let first = ui.advance(NORMAL, FULL, 0.0, false).expect("expanding");
        assert_eq!(
            (first.rect, first.backdrop, first.moving),
            (NORMAL, 0.0, true)
        );
        let mid = ui.advance(NORMAL, FULL, 170.0, false).expect("expanding");
        assert!(mid.moving && mid.backdrop > 0.0 && mid.backdrop < 1.0);
        assert!(mid.rect.w > NORMAL.w && mid.rect.w < FULL.w);
        // Settled: the full viewport with a clear backdrop (no square behind the corners).
        let settled = ui.advance(NORMAL, FULL, 400.0, false).expect("expanded");
        assert_eq!(
            (settled.rect, settled.backdrop, settled.moving),
            (FULL, 0.0, false)
        );
        assert_eq!(phase(&ui), Some(Phase::Expanded));
        assert_eq!(ui.advance(NORMAL, FULL, 900.0, false), Some(settled));
        // Restore: from the viewport back to the placement, the tint fading out.
        ui.state.toggle("a");
        let back = ui.advance(NORMAL, FULL, 1000.0, false).expect("restoring");
        assert_eq!((back.rect, back.backdrop, back.moving), (FULL, 1.0, true));
        let back_mid = ui.advance(NORMAL, FULL, 1170.0, false).expect("restoring");
        assert!(back_mid.moving && back_mid.rect.w < FULL.w && back_mid.rect.w > NORMAL.w);
        // Landing clears the state in this step, so the region draws the frame in this render.
        assert_eq!(ui.advance(NORMAL, FULL, 1340.0, false), None);
        assert_eq!(ui.state.state(), None);
        assert_eq!(ui.drawn, None);
        assert_eq!(ui.advance(NORMAL, FULL, 1400.0, false), None);
    }

    #[test]
    fn reduced_motion_jumps_and_a_geometry_change_settles_the_motion() {
        let mut ui = MaximizeUi::default();
        ui.state.toggle("a");
        let jumped = ui
            .advance(NORMAL, FULL, 0.0, true)
            .expect("expanded at once");
        assert_eq!(
            (jumped.rect, jumped.backdrop, jumped.moving),
            (FULL, 0.0, false)
        );
        assert_eq!(phase(&ui), Some(Phase::Expanded));
        ui.state.toggle("a");
        assert_eq!(ui.advance(NORMAL, FULL, 10.0, true), None);
        assert_eq!(ui.state.state(), None);
        // A viewport change under a running expansion settles it on the new viewport.
        ui.state.toggle("a");
        assert!(
            ui.advance(NORMAL, FULL, 100.0, false)
                .is_some_and(|s| s.moving)
        );
        let wider = Rect { w: 1000.0, ..FULL };
        let settled = ui.advance(NORMAL, wider, 150.0, false).expect("expanded");
        assert_eq!((settled.rect, settled.moving), (wider, false));
        assert_eq!(phase(&ui), Some(Phase::Expanded));
    }
}
