//! The Workbench's board: the GeppUI Board component (`geppui_board_view`) drawn and driven
//! over the edit session ([`crate::edit_board::SessionModel`]). The component runs every
//! widget gesture (moves and resizes by pointer and by keyboard, catalog drags, drops on
//! format slots, the Sidebar's insertion line, edge scroll, the picture and its flight);
//! this module gives it the regions as its areas, its chrome and pictures, and turns what it
//! reports into the edit UI's messages. Switching rail bars while a drag hovers them stays
//! here (`dwell`): it changes the bar, then the drag's drop zones.

use std::rc::Rc;

use geppio_app_core::surfaces::{Presentation, SurfaceId};
use geppio_core::layout::{Direction, Region, regions};
use geppio_core::shell::ShellLayout;
use geppio_core::workbench::Presence;
use geppui::{Metrics, Rect, Theme};
use geppui_board_view::{
    AreaView, BoardEvent, BoardIds, BoardView, Chrome, DragKind, EdgeScroll, EdgeTrigger, Grip,
    KeyInput, KeyboardChrome, Overlays, Place, Press, Scene, Shown, WidgetContent,
};
use gpui::{AnyElement, App, Context, IntoElement, MouseDownEvent, SharedString, Window, div};

use crate::edit::{FocusRequest, region};
use crate::edit_board::SessionModel;
use crate::i18n::{Msg, Text, TextArg};
use crate::labels::{gesture_label, zone_label};
use crate::scene::Frame;
use crate::workbench::Workbench;
use crate::{whose, widgets};

/// The id of no surface: what a picture without a widget has.
const NONE: SurfaceId = SurfaceId::new_static("");

/// What the edit UI says after a gesture: the gesture as it was before it ended, and
/// whether it was a pointer gesture over a format slot.
#[derive(Clone)]
struct Ended {
    kind: DragKind,
    lifted: bool,
    slot: bool,
}

impl Workbench {
    /// The three regions as the board's areas: Main scrolls sideways under a widget taken
    /// from it while it is expanded (measured on its port), the Sidebar's list under what is
    /// held over it; a keyboard step is the regions' gap.
    pub(crate) fn board_areas(&self) -> [AreaView<Region>; 3] {
        let area = |region: Region| {
            let config = regions::area(region);
            let port = self.ports.port(region);
            AreaView {
                key: region,
                port,
                inset: config.inset,
                arrangement: config.arrangement,
                handle: None,
                edge_x: None,
                edge_y: None,
                edges: port,
                trigger: EdgeTrigger::Hovered,
                step: config.gap,
            }
        };
        let mut main = area(Region::Main);
        main.handle = Some(self.main_scroll.clone());
        main.edge_x = self.ports.surfaces.expanded.then_some(EdgeScroll::FREE);
        main.trigger = EdgeTrigger::Origin;
        let mut sidebar = area(Region::Sidebar);
        sidebar.handle = Some(self.sidebar_scroll.clone());
        sidebar.edge_y = Some(EdgeScroll::STACK);
        sidebar.edges = sidebar.container();
        [main, sidebar, area(Region::Bottom)]
    }

    /// Runs `f` on the board with its areas, the frame time and the session as its model.
    pub(crate) fn with_board<R>(
        &mut self,
        cx: &App,
        f: impl FnOnce(&mut BoardView<Region>, &Scene<Region>, &mut SessionModel) -> R,
    ) -> R {
        let areas = self.board_areas();
        let scene = Scene {
            areas: &areas,
            m: self.metrics,
            now: geppui::now(cx),
            reduced: geppui::appearance(cx).reduced_motion,
        };
        let mut model = SessionModel {
            session: &mut self.session,
            surfaces: self.ports.surfaces,
            shown: &self.surfaces,
        };
        f(&mut self.edit.board, &scene, &mut model)
    }

    /// Per frame: the board follows Edit (its chrome and gestures only while the session
    /// edits), then finished motion is dropped.
    pub(crate) fn settle_edit(&mut self, now: f64, cx: &App) {
        let editing = self.editing();
        if self.edit.board.editing() != editing {
            self.with_board(cx, |board, scene, model| {
                board.set_editing(editing, scene, model)
            });
        }
        self.edit.settle(now);
    }

    /// The regions a catalog type can be dropped into now.
    pub(crate) fn catalog_zones(&self, type_id: &str) -> Vec<Region> {
        self.tiles()
            .into_iter()
            .find(|t| t.id == type_id)
            .map(|t| t.available.iter().map(|a| region(*a)).collect())
            .unwrap_or_default()
    }

    /// A press on a frame's edit chrome.
    pub(crate) fn frame_down(&mut self, press: &Press, pos: (f32, f32), cx: &mut Context<Self>) {
        if !self.editing() || self.edit.board.drag.is_some() || self.edit.board.flight.is_some() {
            return;
        }
        self.settle_splitter_keyboard(cx);
        self.end_board_keys(cx);
        self.with_board(cx, |board, scene, model| {
            board.press(press, pos, scene, model)
        });
        cx.notify();
    }

    /// A keyboard gesture in progress ends before a pointer gesture starts.
    fn end_board_keys(&mut self, cx: &mut Context<Self>) {
        let events = self.with_board(cx, |board, scene, model| board.end_keys(scene, model));
        self.keys_ended(&events, geppui::now(cx));
    }

    /// A press on a catalog tile: a drag of the type, or of the single view already placed.
    pub(crate) fn tile_down(&mut self, type_id: &str, pos: (f32, f32), cx: &mut Context<Self>) {
        if !self.editing() || self.edit.board.drag.is_some() || self.edit.board.flight.is_some() {
            return;
        }
        self.settle_splitter_keyboard(cx);
        self.edit.suppress_click = false;
        let Some(ty) = self.session.registry().contributed(type_id) else {
            return;
        };
        let single = ty.presence == Presence::SingleView;
        let z = self.metrics.zoom;
        let tile = self
            .edit
            .tile_anchors
            .get(type_id)
            .and_then(|a| a.bounds())
            .map(|b| {
                Rect::new(
                    f32::from(b.origin.x) / z,
                    f32::from(b.origin.y) / z,
                    f32::from(b.size.width) / z,
                    f32::from(b.size.height) / z,
                )
            });
        // A single-view widget that is already placed moves: the picture is its frame.
        let (_, frames, _) = self.scene();
        let draft = self.session.draft();
        let source = single
            .then(|| {
                frames
                    .iter()
                    .find(|f| draft.type_of(&f.id) == Some(type_id))
            })
            .flatten();
        let (origin, stands_for) = match source {
            Some(f) => (self.window_rect(f), Some((f.id.clone(), f.region))),
            None => {
                let at = tile.map_or((pos.0 - 40.0, pos.1 - 30.0), |t| (t.x, t.y));
                (Rect::new(at.0, at.1, 238.0, 200.0), None)
            }
        };
        let zones = self.catalog_zones(type_id);
        self.end_board_keys(cx);
        self.with_board(cx, |board, scene, model| {
            board.press_external(type_id, zones, pos, origin, tile, stands_for, scene, model)
        });
        cx.notify();
    }

    /// Whether the pointer carries a widget, a composition's card or a bar of the rail. The
    /// Workbench hears its moves, so what the pointer crosses meanwhile does not keep them.
    pub(crate) fn dragging(&self) -> bool {
        self.edit.board.drag.is_some()
            || self.compositions.drag.is_some()
            || self.bars.reorder.is_some()
            || self.bars.restore.is_some()
    }

    /// The focus for the widget of the type `type_id` that the area `r` shows: on its grip.
    pub(crate) fn grip_focus(&self, r: Region, type_id: &str) -> Option<FocusRequest> {
        let (_, frames, _) = self.scene();
        let draft = self.session.draft();
        let own = |f: &&Frame| f.region == r && draft.type_of(&f.id) == Some(type_id);
        let grip = BoardIds::sole().grip(&frames.iter().find(own)?.id);
        Some(FocusRequest::Control(grip.into()))
    }

    /// Pointer move during an edit gesture. `pressed`: the left button is still down (a
    /// release the window never saw ends the gesture like a lost pointer capture).
    pub(crate) fn edit_move(
        &mut self,
        pos: (f32, f32),
        pressed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(external) = self.edit.board.drag.as_ref().map(|g| g.external()) else {
            return false;
        };
        if !pressed {
            self.edit_cancel_gesture(cx);
            return true;
        }
        let now = geppui::now(cx);
        let events = self.with_board(cx, |board, scene, model| {
            board.pointer_move(pos, true, scene, model)
        });
        for e in &events {
            match e {
                // The click that ends a catalog drag (or a refused lift) is not a choice.
                BoardEvent::Started { .. } if external => self.edit.suppress_click = true,
                BoardEvent::Refused { id, .. } if external => {
                    // A refused lift shakes the tile (`rejection`).
                    self.edit.suppress_click = true;
                    if !geppui::appearance(cx).reduced_motion {
                        self.edit.shake = Some((id.clone().into(), now));
                    }
                    self.toasts.show(&Text::new(Msg::EditNoAreaWithSpace), now);
                }
                _ => {}
            }
        }
        self.dwell(pos, now);
        cx.notify();
        true
    }

    /// Hovering another rail bar for 250 ms during a lifted drag switches to it
    /// (`hoverBar`): the bar under the pointer and since when.
    fn dwell(&mut self, pos: (f32, f32), now: f64) {
        if !self
            .edit
            .board
            .drag
            .as_ref()
            .is_some_and(|g| g.lifted && !g.resizing())
        {
            return;
        }
        let bar = self.rail_bar_at(pos);
        if bar.as_deref() != self.edit.dwell.as_ref().map(|(b, _)| b.as_str()) {
            let active = self.session.draft().organization.active_bar.clone();
            self.edit.dwell = bar.map(|b| {
                let at = if b == active { f64::INFINITY } else { now };
                (b, at)
            });
        }
    }

    /// Per frame while a drag is lifted: the 250 ms bar switch (the drag's zones follow the
    /// new bar), then the board's edge scroll. Returns whether to keep requesting frames.
    pub(crate) fn edit_tick(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((kind, pointer)) = self
            .edit
            .board
            .drag
            .as_ref()
            .filter(|g| g.lifted)
            .map(|g| (g.kind.clone(), g.pointer))
        else {
            return false;
        };
        let now = geppui::now(cx);
        if let Some((bar, since)) = self.edit.dwell.clone()
            && since.is_finite()
            && now - since >= 250.0
        {
            self.edit.dwell = Some((bar.clone(), f64::INFINITY));
            if self.session.hover_bar(&bar) {
                let zones = match &kind {
                    DragKind::Move => self.session.move_zones(&self.ports.surfaces),
                    DragKind::External(type_id) => self.catalog_zones(type_id),
                    DragKind::Resize(_) => Vec::new(),
                };
                if !matches!(kind, DragKind::Resize(_)) {
                    self.edit.board.set_zones(zones);
                }
                self.edit_move(pointer, true, cx);
            }
        }
        let (_, scrolling) = self.with_board(cx, |board, scene, model| board.tick(scene, model));
        scrolling
    }

    /// Pointer release of an edit gesture at `pos` (window CSS px; the release point decides
    /// the drop, also outside the window).
    pub(crate) fn edit_up(&mut self, pos: (f32, f32), cx: &mut Context<Self>) -> bool {
        let Some(ended) = self.edit.board.drag.as_ref().map(|g| Ended {
            kind: g.kind.clone(),
            lifted: g.lifted,
            slot: g.target.is_some(),
        }) else {
            return false;
        };
        self.edit.dwell = None;
        let events = self.with_board(cx, |board, scene, model| board.release(pos, scene, model));
        self.released(&ended, &events, cx);
        cx.notify();
        true
    }

    /// The edit UI's part of a release: the grip's click, the transaction messages and the
    /// end of a slot choice.
    fn released(&mut self, ended: &Ended, events: &[BoardEvent<Region>], cx: &mut Context<Self>) {
        let now = geppui::now(cx);
        for e in events {
            match (e, &ended.kind) {
                // A short click on the grip opens the catalog's move mode (`select`).
                (BoardEvent::Clicked { id }, _) => self.select_for_move(id, cx),
                (BoardEvent::Dropped { .. }, _) => {
                    self.toasts.show(self.session.message(), now);
                    if self.edit.catalog.slot.is_some() {
                        self.choose_slot(None, cx);
                    }
                }
                (BoardEvent::Refused { .. }, kind) if ended.slot => {
                    self.toasts.show(self.session.message(), now);
                    if *kind == DragKind::Move {
                        let why = Text::new(Msg::EditDestinationIncompatible);
                        self.toasts.show_again(&why, now);
                    }
                }
                _ if ended.lifted => {
                    self.toasts.show_again(self.session.message(), now);
                }
                _ => {}
            }
        }
    }

    /// Ends a gesture without a drop (Escape, lost capture, window blur, a window, catalog
    /// or expansion change), a keyboard one included: the preview is restored and a lifted
    /// picture flies back.
    pub(crate) fn edit_cancel_gesture(&mut self, cx: &mut Context<Self>) -> bool {
        let drag = self.edit.board.drag.as_ref().map(|g| g.external());
        if drag.is_none() && self.edit.board.keys_on().is_none() {
            return false;
        }
        self.edit.dwell = None;
        let now = geppui::now(cx);
        let events = self.with_board(cx, |board, scene, model| board.cancel(scene, model));
        for e in &events {
            if let BoardEvent::Cancelled { .. } = e {
                if drag == Some(true) {
                    self.toasts.rearm(now);
                } else {
                    let canceled = Text::new(Msg::EditGestureCancelled);
                    self.toasts.show_again(&canceled, now);
                }
            }
        }
        cx.notify();
        true
    }

    /// A key of a frame's focused grip: keyboard move and resize. Returns whether the board
    /// took it; nothing is drawn when the key changed nothing and hid no message.
    pub(crate) fn board_key(
        &mut self,
        press: &Press,
        input: KeyInput,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(input, KeyInput::Step { .. }) && self.edit.board.keys_on().is_none() {
            self.settle_splitter_keyboard(cx);
        }
        let held = self.edit.board.keys_on().is_some();
        let taken = self.with_board(cx, |board, scene, model| {
            board.key(press, input, scene, model)
        });
        let Some(events) = taken else {
            return false;
        };
        let now = geppui::now(cx);
        self.keys_ended(&events, now);
        // A gesture that was given up or changed nothing ends without an event, and the message
        // that it hid shows again.
        let released = held && self.edit.board.keys_on().is_none();
        if !events.is_empty() || (released && self.toasts.lives(now)) {
            // A grip that loses the focus ends its gesture while the window is drawn, and what is
            // asked for then gives no frame: it is asked for after that.
            let this = cx.entity();
            cx.defer(move |cx| this.update(cx, |_, cx| cx.notify()));
        }
        true
    }

    /// The transaction message of a keyboard gesture that ended, as after a pointer
    /// release; a keyboard step the session refuses shows none (as a refused press).
    fn keys_ended(&mut self, events: &[BoardEvent<Region>], now: f64) {
        for e in events {
            match e {
                BoardEvent::Committed { .. } | BoardEvent::Transferred { .. } => {
                    self.toasts.show_again(self.session.message(), now);
                }
                BoardEvent::Cancelled { .. } => {
                    let canceled = Text::new(Msg::EditGestureCancelled);
                    self.toasts.show_again(&canceled, now);
                }
                _ => {}
            }
        }
    }

    /// The grip's accessible description: the sentence about this widget's last completed
    /// gesture, or the keys.
    pub(crate) fn grip_description(&self, id: &str, called: &TextArg, cx: &App) -> SharedString {
        use geppui_board_view::Announcement as A;
        let tr = crate::i18n::tr(cx);
        let whole = |v: f32| {
            let v = v.round();
            if v == 0.0 {
                "0".to_owned()
            } else {
                format!("{v}")
            }
        };
        let about = |msg: Msg| Text::new(msg).arg(called.clone());
        let done = match self.edit.board.announcement().filter(|a| a.widget() == id) {
            Some(A::Moved { rect, .. } | A::Transferred { rect, .. } | A::Added { rect, .. }) => {
                let moved = about(Msg::EditWidgetPosition);
                moved.arg(whole(rect.x)).arg(whole(rect.y))
            }
            Some(A::Resized { rect, .. }) => {
                let resized = about(Msg::EditWidgetSize);
                resized.arg(whole(rect.w)).arg(whole(rect.h))
            }
            Some(A::Cancelled { .. }) => about(Msg::EditWidgetChangeCancelled),
            Some(A::Refused { .. }) => about(Msg::EditWidgetStays),
            Some(A::Dropped { .. }) | None => return tr.t(Msg::EditMoveKeysHint),
        };
        tr.text(&done)
    }

    /// The edit chrome of the frame `id` of what is `called` so in `region`, offering `zones`: the
    /// heading, the resize zones and the grip, which is the widget's keyboard handle.
    pub(crate) fn board_chrome(
        &self,
        id: &str,
        called: &TextArg,
        region: Region,
        zones: Vec<Direction>,
        cx: &mut Context<Self>,
    ) -> Chrome {
        let (pressed, keys) = (cx.entity().downgrade(), cx.entity().downgrade());
        Chrome {
            id: id.to_owned(),
            heading: if region == Region::Bottom { 28.0 } else { 42.0 },
            zones,
            grip: Some(Grip {
                group: self.edit.board.group(id),
                icon: "move".into(),
            }),
            // `title`: "Redimensionar pela {0}".
            zone_title: Rc::new(|d: Direction| -> SharedString {
                crate::i18n::f(Msg::EditResizeBy, &[&crate::i18n::t(zone_label(d))])
            }),
            on_press: Rc::new(move |press, e: &MouseDownEvent, _, cx| {
                let _ = pressed.update(cx, |this, cx| {
                    let z = this.metrics.zoom;
                    let pos = (f32::from(e.position.x) / z, f32::from(e.position.y) / z);
                    this.frame_down(press, pos, cx);
                });
            }),
            keyboard: Some(KeyboardChrome {
                on_key: Rc::new(move |press, input, _, cx| {
                    keys.update(cx, |this, cx| this.board_key(press, input, cx))
                        .unwrap_or(false)
                }),
                grip_label: whose::about(Msg::EditMoveWidget, called),
                description: Some(self.grip_description(id, called, cx)),
            }),
        }
    }

    /// The board's overlays: the picture a drag holds and a flight show the widget's frame
    /// (compact for a single view brought from the Bottom tray, or landing there), and the
    /// picture's label names where the widget comes from.
    pub(crate) fn board_overlays(
        &mut self,
        s: &ShellLayout,
        m: Metrics,
        t: Theme,
        now: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Overlays {
        let areas = self.board_areas();
        let scene = Scene {
            areas: &areas,
            m,
            now,
            reduced: geppui::appearance(cx).reduced_motion,
        };
        let floating = self.edit.board.floating(&scene);
        let mut drawn = Vec::with_capacity(floating.len());
        if !floating.is_empty() {
            let (_, frames, _) = self.scene();
            for shown in &floating {
                let surface = if shown.external {
                    let surface = self.surfaces.of_type(&shown.id);
                    surface.map(|surface| surface.id.clone())
                } else {
                    let frame = frames.iter().find(|f| f.id == shown.id);
                    frame.map(|f| f.surface.clone())
                }
                .unwrap_or(NONE);
                let bottom = shown.area == Some(Region::Bottom);
                let (compact, key) = match shown.place {
                    Place::Picture => (shown.external && bottom, format!("picture-{}", shown.id)),
                    _ => (bottom, "flight".to_owned()),
                };
                let scroll = self.scroll_handle(&key);
                let at = Presentation::Picture { compact };
                let showing = widgets::showing(at, shown.rect.w, shown.rect.h, compact, m, t);
                let content = self.surface_content(&surface, showing, window, cx);
                let heading = self.heading(&surface, &key);
                let look = widgets::FrameLook {
                    compact,
                    ..Default::default()
                };
                let frame = widgets::frame(&surface, heading, m, t, content, &scroll, look);
                drawn.push(frame.into_any_element());
            }
        }
        let label = self
            .edit
            .board
            .drag
            .as_ref()
            .filter(|g| g.lifted && !g.resizing())
            .map(|g| crate::i18n::t(gesture_label(g)));
        let viewport = (s.viewport.w as f32, s.viewport.h as f32);
        let mut content = Drawn(drawn.into_iter());
        self.edit
            .board
            .overlays(&scene, viewport, label.as_deref(), &mut content, window, cx)
    }
}

/// The pictures drawn before the board asks for them, in its paint order.
struct Drawn(std::vec::IntoIter<AnyElement>);

impl WidgetContent<Region> for Drawn {
    fn content(&mut self, _: &Shown<Region>, _: &mut Window, _: &mut App) -> AnyElement {
        self.0.next().unwrap_or_else(|| div().into_any_element())
    }
}
