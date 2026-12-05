//! Edit-mode UI state around `geppio_core::workbench::EditSession`. The GeppUI Board
//! component (`geppui_board_view`) owns the gesture state with its 5px lift threshold and
//! pickup lerp, drop flights and FLIP; this module adds GeppIO's data about a gesture (the
//! fixture, a catalog tile, a single-view move and the format slot under the pointer), the
//! catalog column and transaction toasts. The core owns geometry, transactions and history.
use std::collections::HashMap;

use geppio_core::layout::Region;
use geppui::{AnchorHandle, Rect, TextField, Transition, motion};
use geppui_board_view::{self as board_view, BoardMotion, Entering, ZoneHover};
use gpui::{Entity, ScrollHandle, SharedString};

use crate::catalog::{Area, CatalogState};
use crate::i18n::{Msg, Text};

pub fn area(region: Region) -> Area {
    match region {
        Region::Main => Area::Main,
        Region::Sidebar => Area::Sidebar,
        Region::Bottom => Area::Bottom,
    }
}

pub fn region(area: Area) -> Region {
    match area {
        Area::Main => Region::Main,
        Area::Sidebar => Region::Sidebar,
        Area::Bottom => Region::Bottom,
    }
}

/// The title of the catalog's button that places a widget in `area`: one message per region,
/// so that each language names it with its own article.
pub fn place_in(area: Area) -> Msg {
    match area {
        Area::Main => Msg::CatalogPlaceInMain,
        Area::Sidebar => Msg::CatalogPlaceInSidebar,
        Area::Bottom => Msg::CatalogPlaceInBottom,
    }
}

/// A gesture's kind: a move, a resize, or a catalog tile (`External` with the type id).
pub use geppui_board_view::DragKind as GestureKind;
pub use geppui_board_view::Flip;

/// GeppIO's data about a gesture, beside the component's.
#[derive(Clone, Debug, Default)]
pub struct Pick {
    /// Widget fixture rendered in the picture.
    pub fixture: String,
    /// A catalog drag: the tile's rectangle (a refusal shrinks back into it).
    pub tile: Option<Rect>,
    /// A catalog drag of a single-view widget that is already placed: that view moves
    /// (its frame is ghosted and the label names its region).
    pub moving: Option<String>,
    /// The format slot under the pointer and whether it accepts the drag.
    pub hover_slot: Option<(String, bool)>,
}

/// An edit gesture: the component's held widget, by region, with GeppIO's data.
pub type UiGesture = board_view::Drag<Region, Pick>;

/// What a flight shows: the widget fixture, compact in the Bottom tray.
#[derive(Clone, Debug)]
pub struct Shown {
    pub fixture: String,
    pub compact: bool,
}

/// The picture flying to its destination (accepted) or back (rejected).
pub type Flight = board_view::Flight<Shown>;

pub struct EditUi {
    pub catalog_open: bool,
    pub catalog_track: Transition,
    pub catalog: CatalogState,
    /// The catalog search (`input[type=search]`).
    pub search: Entity<TextField>,
    /// Whether the search field holds focus (read at render).
    pub search_focused: bool,
    pub gesture: Option<UiGesture>,
    pub flight: Option<Flight>,
    pub flips: Vec<Flip>,
    /// The last frame that received a pointer press while editing.
    pub selected: Option<String>,
    /// The frame whose last preview or drop was refused (`.widget-frame.invalid`).
    pub blocked: Option<String>,
    /// The transaction message and since when; `None` once it was cleared.
    pub toast: Option<(Option<Text>, f64)>,
    /// The drop zone under the pointer and each region's hover highlight.
    pub zones: ZoneHover<Region>,
    /// The motion of edit gestures (`geppui::motion`).
    pub motion: BoardMotion,
    /// Layout bounds of each catalog tile.
    pub tile_anchors: HashMap<SharedString, AnchorHandle>,
    pub grid_scroll: ScrollHandle,
    pub category_scroll: ScrollHandle,
    /// The filters the grid scroll was last reset for.
    pub filter_key: String,
    /// The tile shaking after a refused lift, and since when.
    pub shake: Option<(SharedString, f64)>,
    /// When the chosen slot's entry motion started.
    pub slot_motion: Option<f64>,
    /// The rail bar hovered during a drag, and since when (`dwell`, 250ms).
    pub dwell: Option<(String, f64)>,
    /// The Sidebar insertion line (content y) while a drag is over the Sidebar.
    pub insertion: Option<f32>,
    /// Undo/redo pressed during a drop flight run when it lands (`visual.after`).
    pub queued: Vec<&'static str>,
    /// Focus requests applied at the next render.
    pub focus: Option<FocusRequest>,
    /// A catalog press that moved 5px is a drag: its click must not open the destination.
    pub suppress_click: bool,
    /// New frames of an applied composition fading in.
    pub entering: Option<Entering>,
    /// The current click landed on a tile or the destination box (read by the
    /// outside-click handler, which runs after it).
    pub keep_destination: bool,
    /// Docked and Floating panels.
    pub panel: crate::presentations_view::PanelUi,
    /// Pair dividers and the swap selection.
    pub pairs: crate::pairs_view::PairUi,
}

/// A focus move the edit UI asks for at the next render.
#[derive(Clone, Debug, PartialEq)]
pub enum FocusRequest {
    /// The catalog search (a slot was chosen).
    Search,
    /// Back to the workbench (the search was left with Escape).
    Workbench,
    /// The first enabled destination button.
    Destination,
    /// A catalog control by element id (a tile after a removal, a slot after a cancel).
    Control(String),
}

impl EditUi {
    pub fn new(search: Entity<TextField>) -> Self {
        Self {
            catalog_open: false,
            catalog_track: Transition::new(0.0),
            catalog: CatalogState::default(),
            search,
            search_focused: false,
            gesture: None,
            flight: None,
            flips: Vec::new(),
            selected: None,
            blocked: None,
            toast: None,
            zones: ZoneHover::new(Region::ALL),
            motion: BoardMotion::default(),
            tile_anchors: HashMap::new(),
            grid_scroll: ScrollHandle::new(),
            category_scroll: ScrollHandle::new(),
            filter_key: String::new(),
            shake: None,
            slot_motion: None,
            dwell: None,
            insertion: None,
            queued: Vec::new(),
            focus: None,
            suppress_click: false,
            entering: None,
            keep_destination: false,
            panel: Default::default(),
            pairs: Default::default(),
        }
    }
}

impl EditUi {
    /// Toast lifetime (3.2s).
    pub const TOAST_MS: f64 = 3200.0;

    /// Shows a transaction message. The same message again does not restart it (the
    /// toast follows changes of the message).
    pub fn toast(&mut self, message: &Text, now: f64) {
        let shown = self.toast.as_ref().and_then(|(m, _)| m.as_ref());
        if shown != Some(message) {
            self.toast = Some((Some(message.clone()), now));
        }
    }
    /// Clears the transaction message (`tx.setMessage('')`): nothing shows, the session
    /// message no longer stands in for it, and the next message shows even if it repeats the
    /// last one.
    pub fn clear_toast(&mut self, now: f64) {
        self.toast = Some((None, now));
    }
    /// Shows `message` again from `now`: a gesture just ended (the toast stays hidden while
    /// one runs and the latest message appears when it ends).
    pub fn rearm(&mut self, message: &Text, now: f64) {
        self.toast = Some((Some(message.clone()), now));
    }
    /// Whether a pointer gesture or the rejection shake is running (`feedbackActive`).
    pub fn feedback_active(&self, now: f64) -> bool {
        self.gesture.is_some() || self.shake.as_ref().is_some_and(|(_, at)| now - at < 280.0)
    }
    pub fn toast_text(&self, now: f64) -> Option<&Text> {
        if self.feedback_active(now) {
            return None;
        }
        self.toast
            .as_ref()
            .filter(|(_, at)| now - at < Self::TOAST_MS)
            .and_then(|(m, _)| m.as_ref())
    }
    pub fn set_catalog(&mut self, open: bool, now: f64, reduced: bool) {
        self.catalog_open = open;
        // Reduced motion: `--catalog-track-motion: 0s`.
        let d = if reduced {
            0.0
        } else {
            motion::duration::REGION
        };
        self.catalog_track
            .set(now, if open { 480.0 } else { 0.0 }, d, motion::REGION);
    }
    /// Frame rectangle at `now`, following a running FLIP.
    pub fn flipped(&self, id: &str, rect: Rect, now: f64) -> Rect {
        board_view::flipped(&self.flips, id, rect, now)
    }
    pub fn settle(&mut self, now: f64) {
        self.flips.retain(|f| !f.tween.done(now));
        if self.shake.as_ref().is_some_and(|(_, at)| now - at >= 280.0) {
            self.shake = None;
        }
        if self.slot_motion.is_some_and(|at| now - at >= 520.0) {
            self.slot_motion = None;
        }
        if self.entering.as_ref().is_some_and(|e| e.done(now)) {
            self.entering = None;
        }
        if self.flight.as_ref().is_some_and(|f| f.done(now)) {
            self.flight = None;
        }
    }
    pub fn animating(&self, now: f64) -> bool {
        !self.flips.is_empty()
            || self.flight.is_some()
            || self.catalog_track.animating(now)
            || self.shake.is_some()
            || self.slot_motion.is_some()
            || self.entering.is_some()
            || self.dwell.as_ref().is_some_and(|(_, at)| at.is_finite())
            || self.zones.animating(now)
            || self.gesture.as_ref().is_some_and(|g| g.picking(now))
            || self
                .toast
                .as_ref()
                .is_some_and(|(m, at)| m.is_some() && now - at < Self::TOAST_MS)
    }
}

/// Flips for every frame whose rectangle changed between two renders of the scene, with
/// the board motion (`geppui_board_view::flips_between`).
pub fn flips_between(
    before: &[(String, Rect)],
    after: &[(String, Rect)],
    now: f64,
    reduced: bool,
    skip: Option<&str>,
) -> Vec<Flip> {
    board_view::flips_between(before, after, now, reduced, skip, &BoardMotion::default())
}
