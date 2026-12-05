//! [`BoardView`]: the whole gesture lifecycle of a board over a [`BoardModel`]. It owns the
//! transient state (edit mode, the held widget, the flight, FLIPs, entering frames,
//! drop-zone hover, the selected and the refused frame, the last announcement) and renders
//! the frames and the overlays; the document stays in the model.
//!
//! - `gesture`: pointer gestures, drop targets and announcements.
//! - `step`: keyboard steps.
//! - `paint`: the frames (through the consumer's [`crate::WidgetContent`]) and the overlays.
mod gesture;
mod paint;
mod step;

use geppui::{Metrics, Rect};
use geppui_board::{Area, Arrangement, Inset, ScrollAxis};
use gpui::{ScrollHandle, SharedString};

use crate::announce::Announcement;
use crate::drag::{BoardMotion, Drag, Entering, Flight, Flip, ZoneHover};
use crate::geometry::{self, to_window};
use crate::ids::BoardIds;
use crate::scroll::{EdgeScroll, ScrollDirection, scroll_state};
use crate::{BoardEvent, BoardModel, WidgetFrame};

/// One area as laid out now: its port in window CSS px, its scroll handle and the edge
/// scroll it uses while a move holds a widget over it.
#[derive(Clone)]
pub struct AreaView<A> {
    /// The area.
    pub key: A,
    /// The window rectangle of its widget surface.
    pub port: Rect,
    /// The area's inset: the edge bands start at the container (the port grown by it).
    pub inset: Inset,
    /// The scroll handle of a scrolling area.
    pub handle: Option<ScrollHandle>,
    /// Edge scroll along x.
    pub edge_x: Option<EdgeScroll>,
    /// Edge scroll along y.
    pub edge_y: Option<EdgeScroll>,
}

impl<A: Copy> AreaView<A> {
    /// The view of `area` whose container is `(x, y, w, h)`: the port is the container
    /// inset by the area's inset. A scrolling axis of the area edge-scrolls the way its
    /// arrangement does ([`EdgeScroll::STACK`] for stacks, [`EdgeScroll::FREE`] for a free
    /// area) once a handle is attached.
    pub fn of<T>(key: A, area: &Area<T>, container: (f64, f64, f64, f64)) -> Self {
        let (x, y, w, h) = container;
        let edge = if area.arrangement == Arrangement::Free {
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
        Self {
            key,
            port: geometry::port(x, y, w, h, area.inset),
            inset: area.inset,
            handle: None,
            edge_x: sx.then_some(edge),
            edge_y: sy.then_some(edge),
        }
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

/// The transient state of a board's gestures.
pub struct BoardView<A> {
    /// The element ids of the board's frames, chrome and guides.
    ids: BoardIds,
    /// Edit mode: the chrome shows and presses start gestures.
    editing: bool,
    /// The held widget.
    pub drag: Option<Drag<A>>,
    /// A released picture flying to its landing, with the area it lands in.
    pub flight: Option<Flight<Option<A>>>,
    /// Frames moving after an intention.
    pub flips: Vec<Flip>,
    /// Frames fading in after a change the consumer made (it sets them).
    pub entering: Option<Entering>,
    /// Drop-zone highlights.
    pub zones: ZoneHover<A>,
    /// The frame pressed last.
    pub selected: Option<String>,
    /// The frame whose last preview or drop was refused.
    pub blocked: Option<String>,
    /// The motion of every gesture.
    pub motion: BoardMotion,
    /// What the last completed gesture did.
    announcement: Option<Announcement<A>>,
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
            selected: None,
            blocked: None,
            motion: BoardMotion::default(),
            announcement: None,
        }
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
    /// Whether the board is in edit mode: its frames show their chrome and presses and
    /// arrow steps start gestures. A new view is.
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
    /// Whether a gesture or a flight is running (new gestures, undo and redo wait).
    pub fn busy(&self) -> bool {
        self.drag.is_some() || self.flight.is_some()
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
}

#[cfg(test)]
mod tests;
