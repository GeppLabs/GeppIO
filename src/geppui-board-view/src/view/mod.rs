//! [`BoardView`]: the whole gesture lifecycle of a board over a [`BoardModel`]. It owns the
//! transient state (edit mode, the held widget, the keyboard gesture, the flight, FLIPs,
//! entering frames, drop-zone hover, a stack's insertion line, the selected and the refused
//! frame, the last announcement) and renders the frames and the overlays; the document
//! stays in the model.
//!
//! - `press`: a press on a frame's chrome or from outside the board, and the pointer's moves.
//! - `edges`: edge scroll while a widget is held.
//! - `release`: the release, a drop on a target, a cancel and the flights.
//! - `keys`: keyboard gestures.
//! - `paint`: the frames (through the consumer's [`crate::WidgetContent`]) and the overlays.
mod edges;
mod keys;
mod paint;
mod press;
mod release;

use geppui::{Metrics, Rect};
use geppui_board::{Area, Arrangement, Inset, ScrollAxis};
use gpui::{AnyElement, ScrollHandle, SharedString};

use crate::announce::Announcement;
use crate::chrome::KeyWatch;
use crate::drag::{BoardMotion, Drag, Entering, Flight, Flip, ZoneHover};
use crate::geometry::{self, to_window};
use crate::ids::BoardIds;
use crate::scroll::{EdgeScroll, EdgeTrigger, ScrollDirection, scroll_state};
use crate::{BoardEvent, BoardModel, WidgetFrame};

/// One area as laid out now: its port in window CSS px, its arrangement, its scroll handle
/// and the edge scroll it uses while a widget is held, and its keyboard step.
#[derive(Clone)]
pub struct AreaView<A> {
    /// The area.
    pub key: A,
    /// The window rectangle of its widget surface.
    pub port: Rect,
    /// The area's inset: its container is the port grown by it.
    pub inset: Inset,
    /// How the area arranges its widgets (a keyboard move in a stack goes place by place).
    pub arrangement: Arrangement,
    /// The scroll handle of a scrolling area.
    pub handle: Option<ScrollHandle>,
    /// Edge scroll along x.
    pub edge_x: Option<EdgeScroll>,
    /// Edge scroll along y.
    pub edge_y: Option<EdgeScroll>,
    /// The window rectangle whose edges start the edge scroll.
    pub edges: Rect,
    /// Which held widgets edge-scroll the area.
    pub trigger: EdgeTrigger,
    /// One keyboard step in CSS px.
    pub step: f64,
}

impl<A: Copy> AreaView<A> {
    /// The view of `area` whose container is `(x, y, w, h)`: the port is the container
    /// inset by the area's inset. A scrolling axis of the area edge-scrolls the way its
    /// arrangement does ([`EdgeScroll::STACK`] under what is held over a stack,
    /// [`EdgeScroll::FREE`] under what was picked up in a free area) at the container's
    /// edges, once a handle is attached. A keyboard step is the area's gap.
    pub fn of<T>(key: A, area: &Area<T>, container: (f64, f64, f64, f64)) -> Self {
        let (x, y, w, h) = container;
        let free = area.arrangement == Arrangement::Free;
        let edge = if free {
            EdgeScroll::FREE
        } else {
            EdgeScroll::STACK
        };
        let (sx, sy) = match area.scroll {
            ScrollAxis::None => (false, false),
            ScrollAxis::Horizontal => (true, false),
            ScrollAxis::Vertical => (false, true),
            ScrollAxis::Both => (true, true),
        };
        let mut view = Self {
            key,
            port: geometry::port(x, y, w, h, area.inset),
            inset: area.inset,
            arrangement: area.arrangement,
            handle: None,
            edge_x: sx.then_some(edge),
            edge_y: sy.then_some(edge),
            edges: Rect::default(),
            trigger: if free {
                EdgeTrigger::Origin
            } else {
                EdgeTrigger::Hovered
            },
            step: area.gap,
        };
        view.edges = view.container();
        view
    }
    /// This area scrolled by `handle`.
    pub fn scrolled_by(mut self, handle: &ScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }
    /// The scroll now (CSS px, positive when scrolled right or down).
    pub fn scroll(&self, m: Metrics) -> (f32, f32) {
        self.handle.as_ref().map_or((0.0, 0.0), |h| {
            (
                scroll_state(h, ScrollDirection::Horizontal, m).0,
                scroll_state(h, ScrollDirection::Vertical, m).0,
            )
        })
    }
    /// The window rectangle of the scrolling container (the port grown by the inset).
    pub fn container(&self) -> Rect {
        let (ix, iy) = (self.inset.x as f32, self.inset.y as f32);
        Rect::new(
            self.port.x - ix,
            self.port.y - iy,
            self.port.w + 2.0 * ix,
            self.port.h + 2.0 * iy,
        )
    }
}

/// The frame a gesture method runs in: the areas as laid out, the metrics and the time.
#[derive(Clone, Copy)]
pub struct Scene<'a, A> {
    /// Every area of the board.
    pub areas: &'a [AreaView<A>],
    /// The window metrics.
    pub m: Metrics,
    /// Frame time (ms).
    pub now: f64,
    /// Reduced motion.
    pub reduced: bool,
}

impl<A: Copy + PartialEq> Scene<'_, A> {
    fn area(&self, key: A) -> Option<&AreaView<A>> {
        self.areas.iter().find(|a| a.key == key)
    }
    fn port(&self, key: A) -> Rect {
        self.area(key).map_or(Rect::default(), |a| a.port)
    }
    fn scroll(&self, key: A) -> (f32, f32) {
        self.area(key).map_or((0.0, 0.0), |a| a.scroll(self.m))
    }
    /// The window rectangle of a model frame.
    pub fn window_rect(&self, f: &WidgetFrame<A>) -> Rect {
        to_window(self.port(f.area), self.scroll(f.area), f.rect)
    }
}

/// What a flight shows and where it lands.
#[derive(Clone, Debug, PartialEq)]
pub struct Flown<A> {
    /// The widget the picture shows (for a drag from outside the board, the drag's key).
    pub shows: String,
    /// Whether `shows` is the key of a drag from outside the board.
    pub external: bool,
    /// The area it lands in (none for a picture shrinking into its source).
    pub area: Option<A>,
}

/// The overlays of a board, in paint order.
#[derive(Default)]
pub struct Overlays {
    /// Under the consumer's own layers above the areas: the origin placeholder, drop zones,
    /// guides and a stack's insertion line.
    pub under: Vec<AnyElement>,
    /// Over everything: the picture with its label, and the flight.
    pub over: Vec<AnyElement>,
}

/// The transient state of a board's gestures.
pub struct BoardView<A> {
    /// The element ids of the board's frames, chrome and guides.
    ids: BoardIds,
    /// Edit mode: the chrome shows and presses start gestures.
    editing: bool,
    /// The held widget.
    pub drag: Option<Drag<A>>,
    /// A released picture flying to its landing or back.
    pub flight: Option<Flight<Flown<A>>>,
    /// Frames moving after an intention.
    pub flips: Vec<Flip>,
    /// Frames fading in after a change the consumer made (it sets them).
    pub entering: Option<Entering>,
    /// Drop-zone highlights.
    pub zones: ZoneHover<A>,
    /// A stack's insertion line while a widget is held over it: the area and the line's
    /// content y.
    pub insertion: Option<(A, f32)>,
    /// The frame pressed last.
    pub selected: Option<String>,
    /// The frame whose last preview or drop was refused.
    pub blocked: Option<String>,
    /// The motion of every gesture.
    pub motion: BoardMotion,
    /// What the last completed gesture did.
    announcement: Option<Announcement<A>>,
    /// The gesture the keys are making.
    keys: Option<keys::Hold<A>>,
    /// The focus-out watch of the grip whose keys make a gesture.
    watch: KeyWatch,
}

impl<A: Copy + PartialEq> BoardView<A> {
    /// The gestures of the board with `ids` and `areas`, at rest, in edit mode, with the
    /// default motion. A string is the board's id ([`BoardIds::new`]).
    pub fn new(ids: impl Into<BoardIds>, areas: impl IntoIterator<Item = A>) -> Self {
        Self {
            ids: ids.into(),
            editing: true,
            drag: None,
            flight: None,
            flips: Vec::new(),
            entering: None,
            zones: ZoneHover::new(areas),
            insertion: None,
            selected: None,
            blocked: None,
            motion: BoardMotion::default(),
            announcement: None,
            keys: None,
            watch: KeyWatch::default(),
        }
    }
    /// This view starting in edit mode, or not.
    pub fn with_editing(mut self, editing: bool) -> Self {
        self.editing = editing;
        self
    }
    /// This view with other motion.
    pub fn with_motion(mut self, motion: BoardMotion) -> Self {
        self.motion = motion;
        self
    }
    /// The board's element ids.
    pub fn ids(&self) -> &BoardIds {
        &self.ids
    }
    /// The hover group of the frame of `widget` (a [`crate::Grip`] shows while it is
    /// hovered).
    pub fn group(&self, widget: &str) -> SharedString {
        self.ids.group(widget)
    }
    /// Whether the board is in edit mode: its frames show their chrome and presses and keys
    /// start gestures. A new view is.
    pub fn editing(&self) -> bool {
        self.editing
    }
    /// Enters or leaves edit mode. Leaving cancels a running gesture through the model
    /// (call it before the document leaves its own edit) and forgets the selected and the
    /// refused frame and the last announcement. Returns what the cancel did.
    pub fn set_editing(
        &mut self,
        editing: bool,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        if editing == self.editing {
            return Vec::new();
        }
        self.editing = editing;
        if editing {
            return Vec::new();
        }
        let events = self.cancel(scene, model);
        self.selected = None;
        self.blocked = None;
        self.announcement = None;
        events
    }
    /// Whether a pointer gesture, a keyboard gesture or a flight is running (new gestures,
    /// undo and redo wait).
    pub fn busy(&self) -> bool {
        self.drag.is_some() || self.flight.is_some() || self.keys.is_some()
    }
    /// What the last completed gesture did, until the next one starts or edit mode ends.
    pub fn announcement(&self) -> Option<&Announcement<A>> {
        self.announcement.as_ref()
    }
    /// The consumer's drop target under the held widget and whether it takes it
    /// ([`crate::targets`]).
    pub fn target(&self) -> Option<(&str, bool)> {
        self.drag
            .as_ref()
            .filter(|g| g.lifted)
            .and_then(|g| g.target.as_ref())
            .map(|(id, takes)| (id.as_str(), *takes))
    }
    /// Replaces the drop zones of the running drag (the areas the consumer offers changed
    /// while it runs); the next pointer move hovers among them.
    pub fn set_zones(&mut self, zones: Vec<A>) {
        if let Some(g) = &mut self.drag {
            g.zones = zones;
        }
    }

    /// Drops finished motion at frame time `now`.
    pub fn settle(&mut self, now: f64) {
        self.flips.retain(|f| !f.tween.done(now));
        if self.flight.as_ref().is_some_and(|f| f.done(now)) {
            self.flight = None;
        }
        if self.entering.as_ref().is_some_and(|e| e.done(now)) {
            self.entering = None;
        }
    }

    /// Whether anything is still moving at `now` (keep requesting frames).
    pub fn animating(&self, now: f64) -> bool {
        !self.flips.is_empty()
            || self.flight.is_some()
            || self.entering.is_some()
            || self.zones.animating(now)
            || self.drag.as_ref().is_some_and(|g| g.picking(now))
    }

    /// The model's frames as window rectangles.
    fn window_frames(scene: &Scene<A>, frames: &[WidgetFrame<A>]) -> Vec<(String, Rect)> {
        frames
            .iter()
            .map(|f| (f.id.clone(), scene.window_rect(f)))
            .collect()
    }

    /// Runs `action` (an intention outside a gesture, such as undo) and plays the FLIP of
    /// every frame it moved. Returns what `action` returned.
    pub fn flip<M: BoardModel<A>, R>(
        &mut self,
        scene: &Scene<A>,
        model: &mut M,
        action: impl FnOnce(&mut M) -> R,
    ) -> R {
        let before = Self::window_frames(scene, &model.frames());
        let result = action(model);
        let after = Self::window_frames(scene, &model.frames());
        self.flips = crate::flips_between(
            &before,
            &after,
            scene.now,
            scene.reduced,
            None,
            &self.motion,
        );
        result
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_keys;
