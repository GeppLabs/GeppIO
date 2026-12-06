//! Widgets and edit mode on the main screen: the scene projected by `geppio-core`, drawn and
//! driven by the GeppUI Board component (`geppui_board_view`: frames with their edit chrome,
//! every gesture, the picture, flights, FLIP, drop zones, guides and edge scrolling) over
//! GeppIO's model seam (`edit_board`), the format slots, the catalog column, the banner and
//! keyboard shortcuts.
use std::rc::Rc;

use geppio_core::layout::regions;
use geppio_core::layout::{PerRegion, Region, Size};
use geppio_core::shell::{self, ShellLayout};
use geppio_core::workbench::compositions::SlotIntention;
use geppio_core::workbench::model::{Operation, PlacementRefusal, evaluate_placement};
use geppio_core::workbench::presentations::panel_ids;
use geppio_core::workbench::{
    EditSession, Presence, SessionSlot, SessionSurfaces, WorkbenchSnapshot, active_placements,
};
use geppui::{Accessible, AutomationId, Metrics, Rect, Theme, motion};
use geppui_board_view::{self as board_view, Entering, WidgetFrame};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder,
};

use crate::catalog::{
    self, Area, CatalogActions, CatalogExtra, CatalogMotion, CatalogState, CatalogTab, Destination,
    Tile,
};
use crate::edit::{FocusRequest, area, flips_between, region};
use crate::edit_board::zones_for;
use crate::edit_chrome::{self, BannerActions};
use crate::i18n::{Msg, Text};
use crate::identity::kebab;
use crate::search_view::Surface;
use crate::widgets;
use crate::workbench::Workbench;

/// Window-space ports of the three regions and the solver surfaces measured from them.
#[derive(Clone, Copy, Debug)]
pub struct Ports {
    pub main: Rect,
    pub sidebar: Rect,
    pub bottom: Rect,
    pub surfaces: SessionSurfaces,
}

impl Ports {
    /// Each port is its region's container inset by the region's area inset
    /// (`geppio_core::layout::regions`): Main's padded region, the Sidebar's list below its
    /// 40px heading at the requested width, and the Bottom tray with its border.
    pub fn of(s: &ShellLayout, sidebar_width: f64) -> Self {
        let port = |region: Region, x: f64, y: f64, w: f64, h: f64| {
            board_view::port(x, y, w, h, regions::area(region).inset)
        };
        let main = port(Region::Main, s.main.x, s.main.y, s.main.w, s.main.h);
        let body = s.sidebar_body;
        let sidebar = port(Region::Sidebar, body.x, body.y, sidebar_width, body.h);
        let tray = s.bottom_surface;
        let bottom = port(Region::Bottom, tray.x, tray.y, tray.w, tray.h);
        let size = |p: Rect| Size::new(p.w as f64, p.h as f64);
        Self {
            main,
            sidebar,
            bottom,
            surfaces: SessionSurfaces {
                sizes: PerRegion {
                    main: size(main),
                    sidebar: size(sidebar),
                    bottom: size(bottom),
                },
                expanded: false,
            },
        }
    }
    pub fn port(&self, region: Region) -> Rect {
        match region {
            Region::Main => self.main,
            Region::Sidebar => self.sidebar,
            Region::Bottom => self.bottom,
        }
    }
}

/// One visible frame of the scene.
#[derive(Clone, Debug)]
pub struct Frame {
    pub id: String,
    pub fixture: String,
    pub region: Region,
    /// Content coordinates inside the region port.
    pub rect: Rect,
}

pub fn scene(
    session: &EditSession,
    surfaces: &SessionSurfaces,
) -> (WorkbenchSnapshot, Vec<Frame>, f32) {
    let (view, _) = session.view(surfaces);
    let registry = session.registry();
    // Saved Docked/Floating presentations stay out of the normal frames (`visible`); their
    // panels arrive with the presentation layer.
    let panels = panel_ids(&view);
    let frames: Vec<Frame> = active_placements(&view, true)
        .into_iter()
        .filter(|p| !panels.contains(&p.id))
        .filter_map(|p| {
            let fixture = view
                .type_of(&p.id)
                .and_then(|t| registry.get(t))
                .and_then(widgets::render_key)?;
            Some(Frame {
                id: p.id.clone(),
                fixture,
                region: p.region,
                rect: Rect::new(p.x as f32, p.y as f32, p.width as f32, p.height as f32),
            })
        })
        .collect();
    let sidebar_world = frames
        .iter()
        .filter(|f| f.region == Region::Sidebar)
        .map(|f| f.rect.bottom())
        .fold(0.0f32, f32::max);
    (view, frames, sidebar_world)
}

impl Workbench {
    pub(crate) fn editing(&self) -> bool {
        self.session.editing()
    }

    pub(crate) fn scroll(&self, region: Region) -> (f32, f32) {
        match region {
            Region::Sidebar => (
                0.0,
                -f32::from(self.sidebar_scroll.offset().y) / self.metrics.zoom,
            ),
            Region::Main => (
                -f32::from(self.main_scroll.offset().x) / self.metrics.zoom,
                -f32::from(self.main_scroll.offset().y) / self.metrics.zoom,
            ),
            Region::Bottom => (0.0, 0.0),
        }
    }

    /// Window rectangle of a frame (content rect + port origin − scroll).
    pub(crate) fn window_rect(&self, f: &Frame) -> Rect {
        board_view::to_window(self.ports.port(f.region), self.scroll(f.region), f.rect)
    }

    pub(crate) fn frame_rects(&self) -> Vec<(String, Rect)> {
        let (_, frames, _) = scene(&self.session, &self.ports.surfaces);
        frames
            .iter()
            .map(|f| (f.id.clone(), self.window_rect(f)))
            .collect()
    }

    /// Runs an intention and plays the FLIP of every frame it moved; only a refusal shows a
    /// message (the session's reason).
    pub(crate) fn flip_quietly(
        &mut self,
        now: f64,
        reduced: bool,
        action: impl FnOnce(&mut Self) -> bool,
    ) {
        let before = self.frame_rects();
        let done = action(self);
        let after = self.frame_rects();
        self.edit.board.flips = flips_between(&before, &after, now, reduced, None);
        if !done {
            let message = self.session.message().clone();
            self.edit.toast(&message, now);
        }
    }

    /// Applies a composition: frames move over 380ms and the new ones fade in, 8px up
    /// (`{ duration: 380, entering: true }`); only a refusal shows a message.
    pub(crate) fn flip_applied(
        &mut self,
        now: f64,
        reduced: bool,
        action: impl FnOnce(&mut Self) -> bool,
    ) {
        let before = self.frame_rects();
        let done = action(self);
        let after = self.frame_rects();
        let mut flips = flips_between(&before, &after, now, reduced, None);
        for f in &mut flips {
            f.tween.duration_ms = 380.0;
        }
        self.edit.board.flips = flips;
        let entering: Vec<String> = after
            .iter()
            .filter(|(id, _)| !before.iter().any(|(b, _)| b == id))
            .map(|(id, _)| id.clone())
            .collect();
        if !reduced && !entering.is_empty() {
            let easing = self.edit.board.motion.flip_easing;
            self.edit.board.entering = Some(Entering::new(now, 380.0, entering, easing));
        }
        if !done {
            let message = self.session.message().clone();
            self.edit.toast(&message, now);
        }
    }

    // ---- format slots -------------------------------------------------------------------

    /// The draft's slots shown now: Sidebar slots only for their bar, projected to the
    /// measured region (`sessionSlots`).
    pub(crate) fn session_slots(&self) -> Vec<SessionSlot> {
        crate::edit_board::session_slots(&self.session, &self.ports.surfaces)
    }

    /// "Espaço N" of a slot within its region.
    fn slot_index(&self, slot: &SessionSlot) -> usize {
        self.session_slots()
            .iter()
            .filter(|s| s.region == slot.region)
            .position(|s| s.id == slot.id)
            .map_or(1, |i| i + 1)
    }

    /// Chooses (or clears) the slot the catalog fills: the catalog opens on Widgets filtered
    /// by the slot's region with the search focused, and the previous filters return when
    /// the choice ends.
    pub(crate) fn choose_slot(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        let now = geppui::now(cx);
        let reduced = geppui::appearance(cx).reduced_motion;
        let catalog = &mut self.edit.catalog;
        catalog.destination = None;
        catalog.moving = None;
        match id {
            None => {
                if catalog.slot.take().is_some()
                    && let Some(saved) = catalog.saved.take()
                {
                    *catalog = CatalogState {
                        slot: None,
                        saved: None,
                        ..*saved
                    };
                    let text = catalog.search.clone();
                    self.edit
                        .search
                        .update(cx, |field, cx| field.set_text(&text, cx));
                }
                self.edit.slot_motion = None;
            }
            Some(id) => {
                let Some(slot) = self.session.slots().iter().find(|s| s.id == id).cloned() else {
                    return;
                };
                if catalog.saved.is_none() {
                    catalog.saved = Some(Box::new(CatalogState {
                        saved: None,
                        slot: None,
                        ..catalog.clone()
                    }));
                }
                // The search is focused in the same effect that switches to the
                // Widgets tab: while that tab is still `hidden` (Composições was showing, as
                // after choosing a format), `focus()` does nothing and focus stays put.
                let search_shown = catalog.tab == CatalogTab::Widgets;
                catalog.slot = Some(id);
                catalog.tab = CatalogTab::Widgets;
                catalog.search.clear();
                catalog.areas = vec![area(slot.region)];
                catalog.category = None;
                self.edit
                    .search
                    .update(cx, |field, cx| field.set_text("", cx));
                if !self.edit.catalog_open {
                    self.edit.set_catalog(true, now, reduced);
                }
                if search_shown {
                    self.edit.focus = Some(FocusRequest::Search);
                }
                self.edit.slot_motion = (!reduced).then_some(now);
            }
        }
        cx.notify();
    }

    /// Ends a slot choice from its banner or Escape, returning focus to the slot (`cancelChoice`).
    pub(crate) fn cancel_slot_choice(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.edit.catalog.slot.clone() {
            self.choose_slot(None, cx);
            self.edit.focus = Some(FocusRequest::Control(format!(
                "session-slot-{}",
                kebab(&id)
            )));
        }
    }

    /// Fills the chosen slot (or `slot`) with a catalog widget (`add` with a target).
    fn fill_chosen(
        &mut self,
        slot: &str,
        intention: SlotIntention,
        baseline: Option<&WorkbenchSnapshot>,
        cx: &mut Context<Self>,
    ) -> bool {
        let now = geppui::now(cx);
        let reduced = geppui::appearance(cx).reduced_motion;
        let surfaces = self.ports.surfaces;
        let mut ok = false;
        self.flip_quietly(now, reduced, |w| {
            ok = w
                .session
                .fill_slot(slot, &intention, baseline, &surfaces)
                .is_ok();
            ok
        });
        if ok {
            let message = self.session.message().clone();
            self.edit.toast(&message, now);
            if self.edit.catalog.slot.as_deref() == Some(slot) || self.edit.catalog.slot.is_some() {
                self.choose_slot(None, cx);
            }
        }
        cx.notify();
        ok
    }

    pub(crate) fn begin_edit(&mut self, cx: &mut Context<Self>) {
        // Every way into Edit returns to the Workbench first (`begin`).
        if !self.editing()
            && self.code_active()
            && !self.select_experience(geppio_core::apps::WORKBENCH_ID, cx)
        {
            return;
        }
        let now = geppui::now(cx);
        let reduced = geppui::appearance(cx).reduced_motion;
        if self.editing() {
            let open = !self.edit.catalog_open;
            self.edit.set_catalog(open, now, reduced);
        } else if self.session.begin(&self.ports.surfaces).is_ok() {
            self.maximize_clear();
            self.pending_focus = Some(true);
            self.edit.catalog = Default::default();
            self.edit
                .search
                .update(cx, |field, cx| field.set_text("", cx));
            self.edit.set_catalog(true, now, reduced);
            self.edit.toast(&Text::new(Msg::EditStarted), now);
        } else if self.session.recovery() {
            // Edit stays closed: the recovery message keeps showing (`begin` returns).
            let message = self.session.message().clone();
            self.edit.rearm(&message, now);
        } else {
            let message = self.session.message().clone();
            self.edit.toast(&message, now);
        }
        cx.notify();
    }

    fn leave_edit(&mut self, now: f64, reduced: bool) {
        self.edit.catalog.slot = None;
        self.edit.catalog.saved = None;
        self.edit.catalog.destination = None;
        self.edit.catalog.moving = None;
        self.edit.dwell = None;
        self.edit.queued.clear();
        self.edit.slot_motion = None;
        let library = &mut self.compositions;
        library.options = None;
        library.drag = None;
        library.form = None;
        library.confirm = None;
        library.replace = None;
        library.import = None;
        library.mapping = None;
        self.pending_focus = Some(false);
        self.removing = None;
        self.edit.set_catalog(false, now, reduced);
        self.edit.search_focused = false;
    }

    pub(crate) fn edit_command(&mut self, command: &str, cx: &mut Context<Self>) {
        let now = geppui::now(cx);
        let reduced = geppui::appearance(cx).reduced_motion;
        if matches!(command, "undo" | "redo") {
            // Refused while a gesture or a splitter drag runs; a pending keyboard resize is
            // its own intention first; during a drop flight it waits for the landing.
            if self.edit.gesture_running()
                || self.regions.dragging()
                || self.edit.panel.drag.is_some()
                || self.pairs_active()
            {
                return;
            }
            self.clear_swap_selection();
            self.settle_splitter_keyboard(cx);
            if self.edit.board.flight.is_some() {
                self.edit
                    .queued
                    .push(if command == "undo" { "undo" } else { "redo" });
                return;
            }
            let before = self.frame_rects();
            let done = if command == "undo" {
                self.session.undo()
            } else {
                self.session.redo()
            };
            let after = self.frame_rects();
            self.edit.board.flips = flips_between(&before, &after, now, reduced, None);
            if done {
                self.edit.board.blocked = None;
                self.apply_local_state(cx);
            }
            cx.notify();
            return;
        }
        if self.edit.gesture_running() || self.edit.board.flight.is_some() {
            return;
        }
        match command {
            "save" => {
                let surfaces = self.ports.surfaces;
                let _ = self.session.save(&surfaces, &mut self.store.waited());
                let message = self.session.message().clone();
                self.edit.toast(&message, now);
            }
            "conclude" => {
                let (surfaces, store) = (self.ports.surfaces, &mut self.store.waited());
                if self.session.conclude(&surfaces, store).is_ok() {
                    self.leave_edit(now, reduced);
                }
                let message = self.session.message().clone();
                self.edit.toast(&message, now);
            }
            "cancel" => {
                self.session.cancel();
                self.apply_local_state(cx);
                self.leave_edit(now, reduced);
                let message = self.session.message().clone();
                self.edit.toast(&message, now);
            }
            _ => {}
        }
        cx.notify();
    }

    /// A short click on a frame's grip: the catalog opens on Widgets with the destination
    /// box moving this view (`select`, `moveRequest`).
    pub(crate) fn select_for_move(&mut self, view: &str, cx: &mut Context<Self>) {
        let now = geppui::now(cx);
        let reduced = geppui::appearance(cx).reduced_motion;
        let Some(type_id) = self.session.draft().type_of(view).map(str::to_owned) else {
            return;
        };
        if self.edit.catalog.slot.is_some() {
            self.choose_slot(None, cx);
        }
        if !self.edit.catalog_open {
            self.edit.set_catalog(true, now, reduced);
        }
        let catalog = &mut self.edit.catalog;
        catalog.tab = CatalogTab::Widgets;
        catalog.destination = Some(type_id.into());
        catalog.moving = Some(view.to_owned());
        self.edit.focus = Some(FocusRequest::Destination);
        cx.notify();
    }

    /// Escape: cancel a gesture (flying back), then the search, the slot choice, the
    /// destination box and the peek, and finally leave Edit.
    pub(crate) fn edit_escape(&mut self, cx: &mut Context<Self>) -> bool {
        if self.edit_cancel_gesture(cx) {
            return true;
        }
        if self.edit.search_focused {
            // `input[type=search]`: Escape clears the text first, then leaves the field.
            if self.edit.search.read(cx).text().is_empty() {
                self.edit.focus = Some(FocusRequest::Workbench);
            } else {
                self.edit
                    .search
                    .update(cx, |field, cx| field.set_text("", cx));
                self.edit.catalog.search.clear();
            }
            cx.notify();
            return true;
        }
        if self.edit.catalog.slot.is_some() {
            self.cancel_slot_choice(cx);
            return true;
        }
        if self.edit.catalog.destination.is_some() {
            self.edit.catalog.destination = None;
            self.edit.catalog.moving = None;
            cx.notify();
            return true;
        }
        if self.clear_swap_selection() {
            cx.notify();
            return true;
        }
        if self.regions.peek {
            return false;
        }
        if self.editing() {
            self.edit_command("cancel", cx);
            return true;
        }
        false
    }

    /// Keyboard of edit mode. Returns true when the key was handled. Text fields keep their
    /// own Ctrl+Z.
    pub(crate) fn edit_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let k = &e.keystroke;
        if !self.editing() {
            return false;
        }
        let ctrl = k.modifiers.control || k.modifiers.platform;
        match (k.key.as_str(), ctrl, k.modifiers.shift) {
            ("z", true, false) => self.edit_command("undo", cx),
            ("y", true, _) | ("z", true, true) => self.edit_command("redo", cx),
            _ => return false,
        }
        true
    }

    // ---- catalog ----------------------------------------------------------------------------

    /// Catalog entries of the widget types with live availability per area, the presences
    /// and the reasons.
    pub(crate) fn tiles(&self) -> Vec<Tile> {
        let registry = self.session.registry();
        let surfaces = self.ports.surfaces;
        let (view, _) = self.session.view(&surfaces);
        let draft = self.session.draft();
        let panel_active = !panel_ids(draft).is_empty();
        let active_bar = draft.organization.active_bar.clone();
        let bar_members: Vec<String> = draft
            .organization
            .bars
            .iter()
            .find(|b| b.id == active_bar)
            .map(|b| b.members.clone())
            .unwrap_or_default();
        let slots = self.session.slots().to_vec();
        let chosen = self
            .edit
            .catalog
            .slot
            .as_ref()
            .and_then(|id| self.session_slots().into_iter().find(|s| s.id == *id));
        let placements = geppio_core::workbench::model::surface_placements(&view);
        registry
            .types()
            .iter()
            .filter(|t| widgets::render_key(t).is_some())
            .filter(|t| {
                chosen
                    .as_ref()
                    .is_none_or(|s| t.constraint.allows(s.region))
            })
            .map(|t| {
                let allowed: Vec<Area> = Region::ALL
                    .into_iter()
                    .filter(|r| t.constraint.allows(*r))
                    .map(area)
                    .collect();
                let mut presences: Vec<(String, Area)> = placements
                    .iter()
                    .filter(|p| {
                        view.type_of(&p.id) == Some(t.id.as_str())
                            && (p.region != Region::Sidebar || bar_members.contains(&t.id))
                    })
                    .map(|p| (p.id.clone(), area(p.region)))
                    .collect();
                presences.sort_by_key(|(_, a)| *a);
                let available: Vec<Area> = Region::ALL
                    .into_iter()
                    .filter(|r| !(panel_active && *r == Region::Main))
                    .filter(|r| {
                        geppio_core::workbench::commands::add_widget(
                            &view,
                            registry,
                            &t.id,
                            &surfaces.surface(*r),
                            None,
                            None,
                        )
                        .is_some()
                            || slots.iter().any(|s| {
                                s.region == *r
                                    && self.session.slot_accepts(
                                        &s.id,
                                        &SlotIntention::Catalog(t.id.clone()),
                                        &surfaces,
                                    )
                            })
                    })
                    .map(area)
                    .collect();
                let eval = |r: Region| {
                    evaluate_placement(&view, registry, &t.id, r, Operation::Catalog, &[])
                };
                let limit = Region::ALL
                    .into_iter()
                    .filter(|r| t.constraint.allows(*r))
                    .any(|r| eval(r) == Err(PlacementRefusal::Limit));
                let occupied = !Region::ALL
                    .into_iter()
                    .filter(|r| t.constraint.allows(*r))
                    .any(|r| eval(r).is_ok());
                let unavailable = if limit {
                    Msg::EditViewLimit
                } else if occupied {
                    Msg::EditWidgetEverywhere
                } else {
                    Msg::EditNoAreaWithSpace
                };
                let reason = chosen.as_ref().and_then(|s| {
                    let min =
                        geppio_core::freeform::constraint_in_region(&t.constraint, s.region).min;
                    let text = match eval(s.region) {
                        Err(PlacementRefusal::Limit) => Msg::EditViewLimit,
                        Err(_) => Msg::EditAlreadyInArea,
                        Ok(()) if min.width > s.width || min.height > s.height => {
                            Msg::EditSlotTooSmall
                        }
                        Ok(()) => {
                            if self.session.slot_accepts(
                                &s.id,
                                &SlotIntention::Catalog(t.id.clone()),
                                &surfaces,
                            ) {
                                return None;
                            }
                            Msg::EditNoSpaceForMinimum
                        }
                    };
                    Some(text)
                });
                Tile {
                    id: t.id.clone().into(),
                    title: crate::i18n::current().arg(&t.title),
                    title_pt_br: t.title.render(crate::i18n::Locale::PtBr),
                    category: t.category,
                    owner: "host".into(),
                    reason,
                    available,
                    allowed,
                    presences,
                    unavailable,
                }
            })
            .collect()
    }

    /// The destination box of the chosen tile or of a view being moved (`destinationReason`).
    pub(crate) fn destination(&self, tiles: &[Tile]) -> Option<Destination> {
        let id = self.edit.catalog.destination.clone()?;
        let tile = tiles.iter().find(|t| t.id == id)?;
        let registry = self.session.registry();
        let ty = registry.get(&id)?;
        let surfaces = self.ports.surfaces;
        let (view, _) = self.session.view(&surfaces);
        let moving = self.edit.catalog.moving.clone();
        let ignored: Vec<&str> = moving.iter().map(String::as_str).collect();
        let operation = if moving.is_some() {
            Operation::Move
        } else {
            Operation::Catalog
        };
        let reasons = Area::ALL.map(|a| {
            let r = region(a);
            let text = match evaluate_placement(&view, registry, &id, r, operation, &ignored) {
                Err(PlacementRefusal::Incompatible) => Some(Msg::EditIncompatibleArea),
                Err(PlacementRefusal::Limit) => Some(Msg::EditViewLimit),
                Err(PlacementRefusal::Occupied) => Some(if r == Region::Sidebar {
                    Msg::EditAlreadyInBar
                } else {
                    Msg::EditAlreadyInArea
                }),
                Ok(()) => {
                    let fits = match &moving {
                        Some(v) => geppio_core::workbench::commands::move_view(
                            &view,
                            registry,
                            v,
                            &surfaces.surface(r),
                            None,
                            None,
                            None,
                        )
                        .is_some(),
                        None => tile.available.contains(&a),
                    };
                    (!fits).then_some(Msg::EditNoSpaceForMinimum)
                }
            };
            text.map(crate::i18n::t)
        });
        Some(Destination {
            title: crate::i18n::t(Msg::EditDestinationTitle)
                .replace("{0}", &tile.title)
                .into(),
            policy: crate::i18n::t(if moving.is_some() || ty.presence == Presence::SingleView {
                Msg::EditSinglePresenceHint
            } else {
                Msg::EditSharedPresenceHint
            }),
            reasons,
        })
    }

    /// The first enabled destination area (focus goes there when the box opens).
    pub(crate) fn first_destination(&self, tiles: &[Tile]) -> Option<Area> {
        let d = self.destination(tiles)?;
        Area::ALL
            .into_iter()
            .zip(d.reasons)
            .find(|(_, reason)| reason.is_none())
            .map(|(a, _)| a)
    }

    /// Places the destination's widget (`add`) or moves the selected view (`transferTo`).
    /// A refusal keeps the box open with the reason.
    fn place_destination(&mut self, a: Area, cx: &mut Context<Self>) {
        let Some(id) = self.edit.catalog.destination.clone() else {
            return;
        };
        let now = geppui::now(cx);
        let reduced = geppui::appearance(cx).reduced_motion;
        let surfaces = self.ports.surfaces;
        let r = region(a);
        let moving = self.edit.catalog.moving.clone();
        let before = self.frame_rects();
        let result = match &moving {
            Some(view) => self.session.transfer_view(view, r, None, &surfaces),
            None => self.session.add_widget(&id, r, None, &surfaces),
        };
        let after = self.frame_rects();
        self.edit.board.flips = flips_between(&before, &after, now, reduced, None);
        match result {
            Ok(()) => {
                self.edit.catalog.destination = None;
                self.edit.catalog.moving = None;
                if let Some(view) = &moving {
                    self.edit.board.blocked = None;
                    let message = self.session.message().clone();
                    self.edit.toast(&message, now);
                    // The Sidebar scrolls to the moved frame.
                    if r == Region::Sidebar
                        && let Some(f) = scene(&self.session, &self.ports.surfaces)
                            .1
                            .into_iter()
                            .find(|f| f.id == *view)
                    {
                        let m = self.metrics;
                        self.sidebar_scroll
                            .set_offset(gpui::point(gpui::px(0.0), -m.px(f.rect.y)));
                    }
                }
            }
            Err(_) => {
                if let Some(view) = moving {
                    self.edit.board.blocked = Some(view);
                }
                let message = self.session.message().clone();
                self.edit.toast(&message, now);
            }
        }
        cx.notify();
    }

    fn catalog_actions(&self, cx: &mut Context<Self>) -> CatalogActions {
        let view = cx.entity().downgrade();
        let w = |f: fn(&mut Workbench, &mut Context<Workbench>)| -> catalog::Click {
            let view = view.clone();
            Rc::new(move |_, _, cx| {
                let _ = view.update(cx, f);
            })
        };
        let (v1, v2, v3, v4, v5, v6, v7) = (
            view.clone(),
            view.clone(),
            view.clone(),
            view.clone(),
            view.clone(),
            view.clone(),
            view.clone(),
        );
        CatalogActions {
            select_tab: Rc::new(move |tab, _, cx| {
                let _ = v1.update(cx, |this, cx| {
                    if let Some(saved) = &mut this.edit.catalog.saved {
                        saved.tab = tab;
                    }
                    if this.edit.catalog.slot.is_some() {
                        this.choose_slot(None, cx);
                    }
                    this.edit.catalog.tab = tab;
                    cx.notify();
                });
            }),
            explore: w(|this, cx| {
                this.set_menu(Some(crate::panels::Menu::Plugins), None, None, cx)
            }),
            cancel_slot: w(|this, cx| this.cancel_slot_choice(cx)),
            clear_filters: w(|this, cx| {
                let region = this
                    .edit
                    .catalog
                    .slot
                    .as_ref()
                    .and_then(|id| this.session.slots().iter().find(|s| s.id == *id))
                    .map(|s| area(s.region));
                let c = &mut this.edit.catalog;
                c.search.clear();
                c.areas = region.into_iter().collect();
                c.category = None;
                this.edit
                    .search
                    .update(cx, |field, cx| field.set_text("", cx));
                cx.notify();
            }),
            toggle_area: Rc::new(move |a, _, cx| {
                let _ = v2.update(cx, |this, cx| {
                    let areas = &mut this.edit.catalog.areas;
                    match a {
                        None => areas.clear(),
                        Some(a) => {
                            if let Some(i) = areas.iter().position(|x| *x == a) {
                                areas.remove(i);
                            } else {
                                areas.push(a);
                            }
                            if areas.len() == 3 {
                                areas.clear();
                            }
                        }
                    }
                    cx.notify();
                });
            }),
            choose_category: Rc::new(move |c, _, cx| {
                let _ = v3.update(cx, |this, cx| {
                    this.edit.catalog.category = c;
                    cx.notify();
                });
            }),
            choose_tile: Rc::new(move |id, _, cx| {
                let _ = v4.update(cx, |this, cx| {
                    // The click that ends a drag (or a refused lift) is not a choice.
                    if std::mem::take(&mut this.edit.suppress_click) {
                        return;
                    }
                    if let Some(slot) = this.edit.catalog.slot.clone() {
                        this.fill_chosen(&slot, SlotIntention::Catalog(id.to_owned()), None, cx);
                        return;
                    }
                    let tile = this.tiles().into_iter().find(|t| t.id.as_ref() == id);
                    match tile {
                        Some(t) if !t.available.is_empty() => {
                            this.edit.catalog.destination = Some(t.id);
                            this.edit.catalog.moving = None;
                            this.edit.focus = Some(FocusRequest::Destination);
                        }
                        Some(t) => {
                            let now = geppui::now(cx);
                            this.edit.toast(&Text::new(t.unavailable), now);
                        }
                        None => {}
                    }
                    cx.notify();
                });
            }),
            place: Rc::new(move |a, _, cx| {
                let _ = v5.update(cx, |this, cx| this.place_destination(a, cx));
            }),
            press_tile: Rc::new(move |id, e: &MouseDownEvent, _, cx| {
                let _ = v6.update(cx, |this, cx| {
                    let z = this.metrics.zoom;
                    this.tile_down(
                        id,
                        (f32::from(e.position.x) / z, f32::from(e.position.y) / z),
                        cx,
                    );
                });
            }),
            remove_presence: Rc::new(move |id, _, cx| {
                let _ = v7.update(cx, |this, cx| {
                    if let Some(saved) = &mut this.edit.catalog.saved {
                        saved.tab = CatalogTab::Widgets;
                    }
                    if this.edit.catalog.slot.is_some() {
                        this.choose_slot(None, cx);
                    }
                    this.removing = Some(id);
                    cx.notify();
                });
            }),
            inside: {
                let view = view.clone();
                Rc::new(move |_, cx| {
                    let _ = view.update(cx, |this, _| this.edit.keep_destination = true);
                })
            },
            close_destination: w(|this, cx| {
                if std::mem::take(&mut this.edit.keep_destination) {
                    return;
                }
                if this.edit.catalog.destination.is_some() {
                    this.edit.catalog.destination = None;
                    this.edit.catalog.moving = None;
                    cx.notify();
                }
            }),
        }
    }

    // ---- rendering --------------------------------------------------------------------------

    pub(crate) fn scroll_handle(&mut self, id: &str) -> ScrollHandle {
        self.scrolls.entry(id.to_owned()).or_default().clone()
    }

    /// The dashed "Adicionar widget · Espaço N" buttons of a region's slots
    /// (`.layout-empty-slot`), in content coordinates.
    fn slot_buttons(
        &mut self,
        region: Region,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if !self.editing() {
            return Vec::new();
        }
        let tr = crate::i18n::tr(cx);
        let chosen = self.edit.catalog.slot.clone();
        // A slot under a drag is highlighted only when it accepts it (`data-drag-hover`).
        let over = self
            .edit
            .board
            .target()
            .filter(|(_, takes)| *takes)
            .map(|(id, _)| id.to_owned());
        let now = geppui::now(cx);
        // The chosen slot pulses once (box-shadow 0 → 5px → 0 over 520ms).
        let pulse = self.edit.slot_motion.map(|at| {
            let p = ((now - at) / 520.0).clamp(0.0, 1.0);
            let e = motion::REGION.ease(p) as f32;
            if e < 0.35 {
                e / 0.35 * 5.0
            } else {
                (1.0 - (e - 0.35) / 0.65) * 5.0
            }
        });
        let slots: Vec<SessionSlot> = self
            .session_slots()
            .into_iter()
            .filter(|s| s.region == region)
            .collect();
        slots
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let selected = chosen.as_deref() == Some(slot.id.as_str())
                    || over.as_deref() == Some(slot.id.as_str());
                let p = m.place(Rect::new(
                    slot.x as f32,
                    slot.y as f32,
                    slot.width as f32,
                    slot.height as f32,
                ));
                let id = slot.id.clone();
                let color = if selected { t.accent } else { t.text_muted };
                let group = SharedString::from(format!("slot-{id}"));
                let key = format!("session-slot-{}", kebab(&id));
                let focus = catalog::control_focus(&key, window, cx);
                let ring = t.ring;
                let spread = pulse.filter(|_| chosen.as_deref() == Some(slot.id.as_str()));
                div()
                    .automation_id(key)
                    .accessible(gpui::Role::Button, tr.t(Msg::EditAddWidget))
                    .track_focus(&focus)
                    .focus_visible(move |s| {
                        s.shadow(vec![
                            gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), ring)
                                .spread_radius(gpui::px(2.0)),
                        ])
                    })
                    .when_some(spread, |el, spread| {
                        el.shadow(vec![
                            gpui::BoxShadow::new(m.px(0.0), m.px(0.0), t.accent_soft)
                                .spread_radius(m.px(spread)),
                        ])
                    })
                    .group(group.clone())
                    .absolute()
                    .left(p.left)
                    .top(p.top)
                    .w(p.width)
                    .h(p.height)
                    .rounded(m.px(11.0))
                    .overflow_hidden()
                    .bg(if selected {
                        t.accent_soft
                    } else {
                        t.surface.opacity(0.55)
                    })
                    .hover(move |s| s.bg(t.accent_soft))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let now = geppui::now(cx);
                        let reduced = geppui::appearance(cx).reduced_motion;
                        if !this.edit.catalog_open {
                            this.edit.set_catalog(true, now, reduced);
                            if this.edit.catalog.slot.as_deref() != Some(id.as_str()) {
                                this.choose_slot(Some(id.clone()), cx);
                            }
                        } else if this.edit.catalog.slot.as_deref() == Some(id.as_str()) {
                            this.choose_slot(None, cx);
                        } else {
                            this.choose_slot(Some(id.clone()), cx);
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .absolute()
                            .size_full()
                            // `.layout-empty-slot { border: 1px dashed; border-radius: 11px }`.
                            .child(geppui::css_dashed_border(
                                11.0,
                                m,
                                if selected { t.accent } else { t.text_muted },
                            ))
                            .group_hover(group.clone(), |s| s.opacity(0.0)),
                    )
                    .child(
                        div()
                            .absolute()
                            .size_full()
                            .opacity(0.0)
                            .group_hover(group.clone(), |s| s.opacity(1.0))
                            .child(geppui::css_dashed_border(11.0, m, t.accent)),
                    )
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(m.px(9.0))
                            .text_color(color)
                            .group_hover(group, move |s| s.text_color(t.accent))
                            .child(geppui::icon("plus", m).size(24.0).color(color))
                            .child(
                                div()
                                    .text_size(m.px(13.0))
                                    .font_weight(geppui::css_weight(500.0))
                                    .child(tr.t(Msg::EditAddWidget)),
                            )
                            .child(
                                div()
                                    .text_size(m.px(11.0))
                                    .child(tr.f(Msg::EditSlotNamed, &[&(i + 1).to_string()])),
                            ),
                    )
                    .into_any_element()
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn region_frames(
        &mut self,
        region: Region,
        m: Metrics,
        t: Theme,
        now: f64,
        editing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (_, frames, _) = scene(&self.session, &self.ports.surfaces);
        let own: Vec<WidgetFrame<Region>> = frames
            .iter()
            .filter(|f| f.region == region)
            .map(|f| WidgetFrame {
                id: f.id.clone(),
                area: f.region,
                rect: f.rect,
            })
            .collect();
        let areas = self.board_areas();
        let board_scene = board_view::Scene {
            areas: &areas,
            m,
            now,
            reduced: geppui::appearance(cx).reduced_motion,
        };
        // The board: each frame where it shows now (FLIP, entering), hidden while the
        // picture or a flight stands for it, with its state.
        let shown = self
            .edit
            .board
            .shown(region, &board_scene, &own, window, cx);
        let constraints = editing.then(|| {
            geppio_core::freeform::constraints_for(
                &self.ports.surfaces.surface(region),
                &geppio_core::workbench::model::snapshot_constraints(
                    self.session.draft(),
                    self.session.registry(),
                ),
            )
        });
        // The maximized surface is drawn by the maximize layer; while one shows, no other
        // frame offers the button.
        let maximized = self.maximized_surface().map(str::to_owned);
        let mut out = Vec::new();
        for (s, f) in shown
            .iter()
            .zip(frames.iter().filter(|f| f.region == region))
        {
            if region == Region::Main && maximized.as_deref() == Some(f.id.as_str()) {
                continue;
            }
            let maximize =
                (region == Region::Main && maximized.is_none() && self.maximizable(&f.id))
                    .then(|| self.maximize_button(&f.id, &f.fixture, false, m, t, cx));
            let local = s.rect;
            let scroll = self.scroll_handle(&f.id);
            let explorer = f.fixture == widgets::FILE_EXPLORER;
            let content = if explorer {
                // One live copy: a docked Sidebar painted under the floating peek is static.
                let live = !(region == Region::Sidebar && self.regions.floating);
                self.explorer_panel(local.w - 2.0, local.h - 2.0 - 42.0, live, editing, m, t, cx)
            } else if f.fixture == widgets::FILE_EDITOR {
                // Main only: one live copy (the maximized surface is drawn by its layer).
                self.document_card(local.w - 2.0, editing, m, t, window, cx)
                    .into_any_element()
            } else if f.fixture == widgets::TERMINAL {
                // Main or Bottom, single view: one live copy; inert while editing.
                self.terminal_panel(editing, m, t, cx)
            } else if f.fixture == widgets::GIT_CHANGES {
                // One live copy: a docked Sidebar painted under the floating peek is static.
                let live = !(region == Region::Sidebar && self.regions.floating);
                self.git_panel(crate::git_view::Surface::Widget, live, editing, m, t, cx)
            } else {
                self.widget_content(
                    &f.fixture,
                    region == Region::Bottom,
                    local.w.into(),
                    !editing,
                    editing,
                    m,
                    t,
                    cx,
                )
            };
            let look = widgets::FrameLook {
                selected: s.state.selected,
                invalid: s.state.blocked,
                focused: s.state.focused,
                locked: editing,
                fill: widgets::host_drawn(&f.fixture),
                surface_actions: maximize.is_some(),
                ..Default::default()
            };
            let frame = widgets::frame(
                &f.fixture,
                region == Region::Bottom,
                m,
                t,
                content,
                &scroll,
                look,
            );
            let id = f.id.clone();
            let group = self.edit.board.group(&id);
            let title = widgets::title(&f.fixture);
            // The component's chrome: the move heading, the resize zones the region's
            // constraint allows and the grip (a short click opens the move destination; it
            // is the widget's keyboard handle).
            let chrome = editing.then(|| {
                let constraint = constraints.as_ref().and_then(|cs| cs.get(&id)).cloned();
                let zones = constraint.as_ref().map(zones_for).unwrap_or_default();
                self.board_chrome(&id, &title, region, zones, cx)
            });
            let body = std::iter::once(frame.into_any_element()).chain(maximize);
            let mut el = self
                .edit
                .board
                .frame_element(s, body, chrome, &board_scene, window, cx);
            if editing {
                // Ctrl+click adds or removes the frame from the swap selection
                // (`onClickCapture` on the workbench).
                let sid = id.clone();
                el = el.capture_any_mouse_down(cx.listener(
                    move |this, e: &MouseDownEvent, _, cx| {
                        if e.button == MouseButton::Left
                            && (e.modifiers.control || e.modifiers.platform)
                        {
                            this.toggle_swap_selection(&sid, cx);
                            cx.stop_propagation();
                        }
                    },
                ));
                let swap_ring = self.edit.pairs.selected.contains(&id)
                    || self
                        .edit
                        .pairs
                        .swap
                        .as_ref()
                        .is_some_and(|d| d.target.as_deref() == Some(id.as_str()));
                let swap_control = self.swap_control(&id, &title, m, t, cx);
                let presentation = if region == Region::Main {
                    self.presentation_control(&id, false, false, m, t, cx)
                } else {
                    None
                };
                let menu_open = self
                    .edit
                    .panel
                    .menu
                    .as_ref()
                    .is_some_and(|(view, _)| *view == id);
                let rid = id.clone();
                // The remove control (top-right) appears on frame hover, like the grip.
                el = el
                    // `.widget-local-controls`: the presentation control of a Main widget
                    // and the remove control, shown on hover or while the menu is open.
                    .child(
                        div()
                            .absolute()
                            .top(m.px(9.0))
                            .right(m.px(9.0))
                            .flex()
                            .items_center()
                            .gap(m.px(4.0))
                            .when(!menu_open, |el| {
                                el.opacity(0.0)
                                    .group_hover(group.clone(), |s| s.opacity(1.0))
                            })
                            .children(presentation)
                            .child(
                                div()
                                    .automation_id(format!("remove-{}", kebab(&id)))
                                    .accessible_role(gpui::Role::Button)
                                    .accessible_name(
                                        crate::i18n::t(Msg::CommonRemoveNamed)
                                            .replace("{0}", &title),
                                    )
                                    .size(m.px(24.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(m.px(8.0))
                                    .bg(gpui::rgb(0xd72c42))
                                    .hover(|s| s.bg(gpui::rgb(0xb92639)))
                                    .cursor_pointer()
                                    .occlude()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.removing = Some(rid.clone());
                                        cx.notify();
                                    }))
                                    .child(
                                        geppui::icon("x-mark", m).size(14.0).color(gpui::white()),
                                    ),
                            ),
                    );
                // `[data-swap-selected]` / `[data-swap-over]`: a 2px accent ring inside.
                if swap_ring {
                    el = el.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(m.px(12.0))
                            .border(m.border(2.0))
                            .border_color(t.accent),
                    );
                }
                el = el.children(swap_control);
            }
            out.push(el.into_any_element());
        }
        out.extend(self.slot_buttons(region, m, t, window, cx));
        out
    }

    /// Non-interactive frames of the floating Sidebar, projected at the panel width.
    pub(crate) fn floating_frames(
        &mut self,
        width: f32,
        height: f32,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, f32) {
        let mut surfaces = self.ports.surfaces;
        surfaces.sizes.sidebar = Size::new(width as f64, height as f64);
        let (_, frames, world) = scene(&self.session, &surfaces);
        let mut out = Vec::new();
        for f in frames.into_iter().filter(|f| f.region == Region::Sidebar) {
            let scroll = self.scroll_handle(&format!("floating-{}", f.id));
            let explorer = f.fixture == widgets::FILE_EXPLORER;
            let git = f.fixture == widgets::GIT_CHANGES;
            let content = if explorer {
                self.explorer_panel(f.rect.w - 2.0, f.rect.h - 2.0 - 42.0, true, false, m, t, cx)
            } else if git {
                self.git_panel(crate::git_view::Surface::Widget, true, false, m, t, cx)
            } else {
                self.widget_content(&f.fixture, false, f.rect.w.into(), false, false, m, t, cx)
            };
            let p = m.place(f.rect);
            out.push(
                div()
                    .absolute()
                    .left(p.left)
                    .top(p.top)
                    .w(p.width)
                    .h(p.height)
                    .child(widgets::frame(
                        &f.fixture,
                        false,
                        m,
                        t,
                        content,
                        &scroll,
                        widgets::FrameLook {
                            fill: explorer || git,
                            ..Default::default()
                        },
                    ))
                    .into_any_element(),
            );
        }
        (out, world)
    }

    /// The remove confirmation ("Remover widget?", `Confirm`): Cancelar and a destructive
    /// Confirmar; focus returns to the widget's catalog tile, or to the catalog toggle.
    pub(crate) fn remove_dialog(
        &mut self,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = self.removing.clone()?;
        let view = cx.entity().downgrade();
        let confirm = {
            let view = view.clone();
            let id = id.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                let _ = view.update(cx, |this, cx| {
                    let now = geppui::now(cx);
                    let reduced = geppui::appearance(cx).reduced_motion;
                    this.removing = None;
                    let type_id = this.session.draft().type_of(&id).map(str::to_owned);
                    let before = this.frame_rects();
                    let _ = this.session.remove_view(&id);
                    let after = this.frame_rects();
                    this.edit.board.flips = flips_between(&before, &after, now, reduced, None);
                    this.edit.focus = Some(FocusRequest::Control(
                        match type_id.filter(|_| this.edit.catalog_open) {
                            Some(t) => format!("catalog-tile-{}", kebab(&t)),
                            None => "catalog-toggle".to_owned(),
                        },
                    ));
                    cx.notify();
                });
            }
        };
        let close = move |_: &mut Window, cx: &mut gpui::App| {
            let _ = view.update(cx, |this, cx| {
                this.removing = None;
                cx.notify();
            });
        };
        let cancel = close.clone();
        Some(
            geppui::dialog("remove-widget", crate::i18n::t(Msg::EditRemoveWidgetTitle))
                .on_dismiss(close)
                .child(
                    div()
                        .mt(m.px(9.0))
                        .text_color(t.text_muted)
                        .line_height(m.px(13.0 * 1.6))
                        .child(crate::i18n::t(Msg::EditRemoveWidgetMessage)),
                )
                .child(
                    div()
                        .mt(m.px(22.0))
                        .flex()
                        .justify_end()
                        .gap(m.px(9.0))
                        .child(
                            geppui::dialog_button(
                                "remove-cancel",
                                crate::i18n::t(Msg::CommonCancel),
                                geppui::DialogButtonKind::Secondary,
                            )
                            .on_click(move |_, w, cx| cancel(w, cx)),
                        )
                        .child(
                            geppui::dialog_button(
                                "remove-confirm",
                                crate::i18n::t(Msg::CommonConfirm),
                                geppui::DialogButtonKind::Destructive,
                            )
                            .on_click(confirm),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The sidebar world height for its scroll area.
    /// Extent of the Main scene (an infeasible projection keeps the nominal geometry and scrolls).
    pub(crate) fn main_world(&self) -> (f32, f32) {
        let (_, frames, _) = scene(&self.session, &self.ports.surfaces);
        frames
            .iter()
            .filter(|f| f.region == Region::Main)
            .fold((0.0f32, 0.0f32), |(w, h), f| {
                (w.max(f.rect.right()), h.max(f.rect.bottom()))
            })
    }

    /// Regions below their minimums while they hold widgets (the geometry warning).
    /// Whether Main fits its widgets' minimums.
    pub(crate) fn main_feasible(&self) -> bool {
        self.session.view(&self.ports.surfaces).1.main
    }

    pub(crate) fn geometry_warning(&self) -> bool {
        let (view, feasible) = self.session.view(&self.ports.surfaces);
        let panels = panel_ids(self.session.shown());
        Region::ALL.into_iter().any(|r| {
            !*feasible.get(r)
                && view
                    .placements
                    .iter()
                    .any(|p| p.region == r && !panels.contains(&p.id))
        })
    }

    pub(crate) fn sidebar_world(&self) -> f32 {
        scene(&self.session, &self.ports.surfaces).2
    }

    /// Edit overlays above the regions (drop zones, guides), the catalog column and the
    /// picture/flight/label layer, the banner and window frame, and the toast.
    pub(crate) fn edit_layers(
        &mut self,
        s: &ShellLayout,
        m: Metrics,
        t: Theme,
        now: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let mut top = Vec::new();
        // The board's overlays: under the catalog column, the origin placeholder, drop zones,
        // guides and the Sidebar's insertion line; over everything, the picture, its label
        // and the flight.
        let overlays = self.board_overlays(s, m, t, now, window, cx);
        let mut below_header = overlays.under;
        // Catalog column.
        if s.catalog.w > 0.5 {
            let tiles = self.tiles();
            if self.edit.catalog.normalize(&tiles) {
                cx.notify();
            }
            let key = self.edit.catalog.filter_key();
            if key != self.edit.filter_key {
                self.edit.filter_key = key;
                self.edit
                    .grid_scroll
                    .set_offset(gpui::point(gpui::px(0.0), gpui::px(0.0)));
            }
            for tile in &tiles {
                self.edit.tile_anchors.entry(tile.id.clone()).or_default();
            }
            let actions = self.catalog_actions(cx);
            let compositions = (self.edit.catalog.tab == CatalogTab::Compositions)
                .then(|| self.compositions_panel(m, t, window, cx));
            let slot_label = self
                .edit
                .catalog
                .slot
                .as_ref()
                .and_then(|id| self.session_slots().into_iter().find(|s| s.id == *id))
                .map(|slot| {
                    let tr = crate::i18n::tr(cx);
                    tr.f(
                        Msg::EditSlotInArea,
                        &[
                            &tr.t(area(slot.region).label()),
                            &self.slot_index(&slot).to_string(),
                        ],
                    )
                });
            let destination = if self.edit.catalog.slot.is_none() {
                self.destination(&tiles)
            } else {
                None
            };
            // The slot banner and the grid entering after a slot was chosen (280 / 260ms).
            let entering = |at: f64, duration: f64, from: f32, offset: f32| {
                let k = motion::REGION.ease(((now - at) / duration).clamp(0.0, 1.0)) as f32;
                (from + (1.0 - from) * k, offset * (1.0 - k))
            };
            let motion = CatalogMotion {
                banner: self
                    .edit
                    .slot_motion
                    .map(|at| entering(at, 280.0, 0.25, -6.0)),
                grid: self
                    .edit
                    .slot_motion
                    .map(|at| entering(at, 260.0, 0.62, 6.0)),
                shake: self.edit.shake.clone().and_then(|(id, at)| {
                    catalog::shake_offset(now - at).map(|offset| (id, offset))
                }),
            };
            let search_focused = self.edit.search_focused;
            let search = div()
                .id("catalog-search")
                .flex_1()
                .flex()
                .items_center()
                .gap(m.px(9.0))
                .h(m.px(36.0))
                .px(m.px(11.0))
                .rounded(m.px(8.0))
                .border(m.border(1.0))
                .border_color(t.input_border)
                .bg(t.input)
                .when(search_focused, |el| {
                    el.shadow(vec![
                        gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), t.ring)
                            .spread_radius(m.px(2.0)),
                    ])
                })
                .cursor_text()
                .child(
                    geppui::icon("magnifying-glass", m)
                        .size(16.0)
                        .color(t.text_muted),
                )
                .child(div().flex_1().min_w_0().child(self.edit.search.clone()))
                .into_any_element();
            let extra = CatalogExtra {
                compositions,
                slot_label,
                search,
                destination,
                grid_scroll: self.edit.grid_scroll.clone(),
                category_scroll: self.edit.category_scroll.clone(),
                anchors: self.edit.tile_anchors.clone(),
                motion,
            };
            let panel =
                catalog::render(&self.edit.catalog, &tiles, m, t, actions, extra, window, cx);
            let p = m.place(Rect::new(
                s.catalog.x as f32,
                s.catalog.y as f32,
                s.catalog.w as f32,
                s.catalog.h as f32,
            ));
            below_header.push(
                div()
                    .absolute()
                    .left(p.left)
                    .top(p.top)
                    .w(p.width)
                    .h(p.height)
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .w(m.px(480.0))
                            .h_full()
                            .child(panel),
                    )
                    .into_any_element(),
            );
        }
        if self.editing() {
            // Catalog toggle at the column edge ("Recolher editor" / "Mostrar editor").
            let open = self.edit.catalog_open;
            let toggle_x = s.viewport.w - s.catalog.w - 6.0 - 30.0;
            let toggle_y = s.main.y + (s.status.y - s.main.y) / 2.0 - 15.0;
            let tip = crate::i18n::t(if open {
                Msg::EditCollapseCatalog
            } else {
                Msg::EditShowCatalog
            });
            let toggle = catalog::focusable(
                div()
                    .automation_id("catalog-toggle")
                    .accessible(gpui::Role::Button, tip.clone())
                    .absolute()
                    .left(m.px(toggle_x as f32))
                    .top(m.px(toggle_y as f32))
                    .size(m.px(30.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(m.px(8.0))
                    .border(m.border(1.0))
                    .border_color(t.border)
                    .bg(t.surface)
                    .opacity(0.25)
                    .hover(|s| s.opacity(1.0))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        let now = geppui::now(cx);
                        let reduced = geppui::appearance(cx).reduced_motion;
                        let open = !this.edit.catalog_open;
                        // The column changes the measured regions: a running gesture ends.
                        this.edit_cancel_gesture(cx);
                        this.edit.set_catalog(open, now, reduced);
                        cx.notify();
                    }))
                    .child(
                        geppui::icon("chevron-right", m)
                            .size(16.0)
                            .color(t.text)
                            .rotate_half_turns(if open { 0.0 } else { 1.0 }),
                    ),
                "catalog-toggle",
                true,
                t,
                window,
                cx,
            )
            // `:is(:hover, :focus-visible)`: the focus Edit moves here after a pointer action
            // keeps it faint (this replaces the ring style `focusable` set, so both are here).
            .focus_visible({
                let ring = t.ring;
                move |s| {
                    s.opacity(1.0).shadow(vec![
                        gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), ring)
                            .spread_radius(gpui::px(2.0)),
                    ])
                }
            });
            below_header
                .push(geppui::titled(toggle, "catalog-toggle", Some(tip)).into_any_element());
            top.push(board_view::edit_outline(&t, m).into_any_element());
            let view = cx.entity().downgrade();
            let handler = |command: &'static str| -> catalog::Click {
                let view = view.clone();
                Rc::new(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.edit_command(command, cx));
                })
            };
            let (label, hint) = {
                let tr = crate::i18n::tr(cx);
                let fixed = tr.t(Msg::EditSidebarPinned);
                match self
                    .session
                    .format_id()
                    .and_then(|id| self.session.composition(id))
                {
                    Some(item) => {
                        let name = geppio_core::workbench::names::composition_name(&item);
                        let name = tr.arg(&name);
                        let draft = self.session.draft();
                        let mode = if self.session.format_mode()
                            == Some(geppio_core::workbench::ApplyMode::Widgets)
                        {
                            Msg::EditModeFormatAndWidgets
                        } else if draft
                            .placements
                            .iter()
                            .any(|p| item.scopes.contains(&p.region))
                        {
                            Msg::EditModeFormatCurrentWidgets
                        } else {
                            Msg::EditModeFormatEmpty
                        };
                        (
                            tr.f(Msg::EditEditingNamed, &[&name]),
                            SharedString::from(format!("{} · {fixed}", tr.t(mode))),
                        )
                    }
                    None => (tr.t(Msg::EditEditingActive), fixed),
                }
            };
            let actions = BannerActions {
                can_undo: self.session.can_undo() && !self.edit.gesture_running(),
                can_redo: self.session.can_redo() && !self.edit.gesture_running(),
                saving: false,
                undo: handler("undo"),
                redo: handler("redo"),
                cancel: handler("cancel"),
                save: handler("save"),
                conclude: handler("conclude"),
                save_focus: self.save_focus.clone(),
                label,
                hint,
            };
            top.push(
                BannerSlot {
                    actions: Some(actions),
                    width: s.viewport.w,
                }
                .into_any_element(),
            );
        }
        if let Some(dialog) = self.remove_dialog(m, t, cx) {
            top.push(dialog);
        }
        top.extend(overlays.over);
        // The geometry warning stays while a region is infeasible; a transaction message joins it.
        // An App's presentation shows only the transaction messages: the Workbench's geometry,
        // recovery and panel notices stay with the hidden Workbench (`workbenchVisible &&`).
        let workbench = !self.code_active();
        let warning = (workbench && self.geometry_warning()).then_some(Msg::EditRegionTooSmall);
        // Toast texts are messages; they are rendered in the current language as they show.
        // While the warning shows, the transaction's latest message stays with it
        // whenever the toast is visible.
        // In recovery the toast stays up with the latest message.
        let recovery = workbench && self.session.recovery() && !self.editing();
        let notice = self.panel_notice().filter(|_| workbench);
        let latest = if warning.is_some() || recovery || notice.is_some() {
            match &self.edit.toast {
                Some((message, _)) => message.clone(),
                None => Some(self.session.message().clone()),
            }
        } else {
            self.edit.toast_text(now).cloned()
        };
        let parts: Vec<String> = [notice.map(Text::new), warning.map(Text::new), latest]
            .into_iter()
            .flatten()
            .map(|text| crate::i18n::text(&text).to_string())
            .filter(|text| !text.is_empty())
            .collect();
        let text = (!parts.is_empty()).then(|| parts.join(" "));
        if let Some(text) = text {
            top.push(
                geppui::toast("toast", text, (shell::STATUS + 16.0) as f32).into_any_element(),
            );
        }
        (below_header, top)
    }
}

impl Workbench {
    /// What holds keyboard focus, by control id (automated flows only).
    pub(crate) fn focus_name(&self, window: &Window, cx: &gpui::App) -> Option<String> {
        if let Some(id) = geppui::focus::focused(window, cx) {
            return Some(id.to_string());
        }
        let triggers = [
            ("trigger:project", &self.triggers.project),
            ("trigger:plugins", &self.triggers.plugins),
            ("trigger:bell", &self.triggers.bell),
            ("trigger:profile", &self.triggers.profile),
            ("trigger:apps", &self.triggers.apps),
            ("edit-layout", &self.edit_focus),
            ("save-layout", &self.save_focus),
            ("sidebar-scroll", &self.sidebar_scroll_focus),
            ("main-port", &self.main_port_focus),
            ("splitter:sidebar", &self.splitter_focus[0]),
            ("splitter:bottom", &self.splitter_focus[1]),
            ("root", &self.focus),
        ];
        if let Some((name, _)) = triggers.iter().find(|(_, h)| h.is_focused(window)) {
            return Some((*name).to_owned());
        }
        let fields = [
            ("field:catalog-search", &self.edit.search),
            ("field:rename", &self.panels.rename_field),
            (
                "field:code-search",
                &self.search.fields(Surface::Panel).query,
            ),
            (
                "field:code-search-path",
                &self.search.fields(Surface::Panel).path,
            ),
            (
                "field:code-search-extensions",
                &self.search.fields(Surface::Panel).extensions,
            ),
            (
                "field:window-search",
                &self.search.fields(Surface::Window).query,
            ),
            (
                "field:window-search-path",
                &self.search.fields(Surface::Window).path,
            ),
            (
                "field:window-search-extensions",
                &self.search.fields(Surface::Window).extensions,
            ),
            (
                "field:code-search-replacement",
                &self.search.fields(Surface::Panel).replacement,
            ),
            (
                "field:window-search-replacement",
                &self.search.fields(Surface::Window).replacement,
            ),
            ("field:quick-open", &self.quick_open.field),
        ];
        // The Properties sample's name field (the test-only build).
        #[cfg(feature = "automation")]
        let fields: Vec<_> = fields
            .into_iter()
            .chain([("field:name", &self.samples.name_field)])
            .collect();
        if let Some(name) = fields
            .iter()
            .find(|(_, f)| f.read(cx).is_focused(window))
            .map(|(name, _)| (*name).to_owned())
        {
            return Some(name);
        }
        // The documents' editor views and the terminal (no registered id of their own).
        if self
            .documents
            .active_editor()
            .is_some_and(|e| e.read(cx).is_focused(window))
        {
            return Some("editor".to_owned());
        }
        if self.terminal.read(cx).focus.is_focused(window) {
            return Some("terminal".to_owned());
        }
        None
    }
}

/// Defers the banner to render time (it needs the window for its hover states).
#[derive(IntoElement)]
struct BannerSlot {
    actions: Option<BannerActions>,
    width: f64,
}

impl gpui::RenderOnce for BannerSlot {
    fn render(mut self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let t = geppui::theme(cx);
        let m = geppui::metrics(window, cx);
        let actions = self.actions.take().expect("banner actions");
        let banner = edit_chrome::edit_banner(&t, m, self.width, actions, window, cx);
        let compact_bottom = self.width <= 1100.0;
        div()
            .absolute()
            .left_0()
            .w_full()
            .flex()
            .justify_center()
            // 3px inside the 2px edit frame.
            .when(!compact_bottom, |el| el.top(m.px(5.0)))
            .when(compact_bottom, |el| el.bottom(m.px(34.0)))
            .child(banner)
    }
}

#[cfg(test)]
mod tests {
    use geppio_core::shell::{BOTTOM_LIMITS, SIDEBAR_LIMITS, Tracks};

    use super::*;

    /// The ports the shell constants gave before the Board component read the area insets.
    fn shell_ports(s: &ShellLayout, sidebar_width: f64) -> [Rect; 3] {
        let r = |x: f64, y: f64, w: f64, h: f64| {
            Rect::new(x as f32, y as f32, w.max(0.0) as f32, h.max(0.0) as f32)
        };
        let tray = s.bottom_surface;
        [
            r(s.main_port.x, s.main_port.y, s.main_port.w, s.main_port.h),
            r(
                shell::RAIL + shell::SIDEBAR_INSET,
                shell::HEADER + shell::SIDEBAR_HEADER + shell::SPACE_Y,
                sidebar_width - 2.0 * shell::SIDEBAR_INSET,
                s.sidebar_clip.h - shell::SIDEBAR_HEADER - 2.0 * shell::SPACE_Y,
            ),
            r(
                tray.x + 1.0 + shell::SPACE_X,
                tray.y + 1.0 + shell::SPACE_Y,
                tray.w - 2.0 - 2.0 * shell::SPACE_X,
                tray.h - 2.0 - 2.0 * shell::SPACE_Y,
            ),
        ]
    }

    #[test]
    fn ports_from_area_insets_keep_the_shell_pixels() {
        // Animated (fractional) tracks, catalog columns and window sizes, including tiny ones.
        let mut checked = 0;
        for (w, h) in [
            (1280.0, 800.0),
            (1350.0, 820.0),
            (1600.0, 1000.0),
            (300.0, 120.0),
        ] {
            for i in 0..=400 {
                let k = i as f64 / 400.0;
                let width = SIDEBAR_LIMITS.min + (SIDEBAR_LIMITS.max - SIDEBAR_LIMITS.min) * k;
                let tracks = Tracks {
                    sidebar: shell::RAIL + (width + 0.37) * k,
                    bottom: BOTTOM_LIMITS.initial * (1.0 - k) + 0.123 * k,
                    sidebar_width: width,
                    bottom_height: BOTTOM_LIMITS.min + 125.0 * k,
                    catalog: 480.0 * (1.0 - k) * k * 4.0,
                };
                let s = ShellLayout::compute(w, h, tracks);
                let ports = Ports::of(&s, width);
                assert_eq!(
                    [ports.main, ports.sidebar, ports.bottom],
                    shell_ports(&s, width),
                    "{w}x{h} step {i}"
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 4 * 401);
    }
}
