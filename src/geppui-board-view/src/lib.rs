//! GeppUI Board view: the component that draws the areas of a [`geppui_board::Board`] in
//! GPUI and runs their widget gestures. The calculation (clearance, reflow, alignment,
//! projection, transfers, transactions) stays in `geppui-board`, re-exported here as
//! [`board`]; this crate turns pointer and keyboard input into calls on the consumer's
//! [`BoardModel`] and the model's answers into motion and feedback. It knows nothing about
//! any consumer: widget content, every label and accessible name, the motion and the edited
//! document come from the consumer. Colours, fonts and metrics come from GeppUI's
//! appearance, keys from GeppUI's keymap (`geppui::keymap::controls::board`) and the
//! spacing guide's measure from `geppui::Labels`.
//!
//! - [`geometry`]: an area's port from its container and the area's inset, window and
//!   content coordinates, drop-zone and area hit-testing, and a frame's resize zones.
//! - [`drag`]: the held widget ([`Drag`]: the 5 px lift, the pickup picture, the solver
//!   frame of the pointer), drop-zone hover ([`ZoneHover`]), flights ([`Flight`]), FLIP
//!   ([`Flip`]) and entering frames ([`Entering`]), timed by a [`BoardMotion`].
//! - [`scroll`]: auto-scroll near an area's edges ([`EdgeScroll`], [`EdgeTrigger`]).
//! - [`keyboard`]: keyboard move and resize ([`KeyInput`]) and revealing a moved widget.
//! - [`render`]: the frame box, the drag picture and label, the origin placeholder, drop
//!   zones, guides, a stack's insertion line and the edit outline.
//! - [`chrome`](mod@chrome): a frame's edit chrome (move heading, resize zones, grip) and
//!   the grip as the widget's keyboard handle.
//! - [`ids`]: the element ids of one board ([`BoardIds`]).
//! - [`content`]: what the consumer draws for each widget ([`WidgetContent`]: its content,
//!   its frame and its edit chrome).
//! - [`targets`]: the consumer's drop targets inside the areas ([`DropTarget`]).
//! - [`announce`]: what a completed gesture did, for assistive technology
//!   ([`Announcement`]).
//! - [`BoardView`]: the whole gesture lifecycle over a [`BoardModel`]: edit mode, pointer
//!   gestures (move, resize, transfer, drags brought in from outside the board such as a
//!   catalog tile), keyboard gestures, drop targets, a stack's insertion line, edge scroll,
//!   announcements, the frames and the overlays under and over the areas ([`Overlays`]).
//!
//! **Model seam.** A consumer implements [`BoardModel`] over its own document: an edit
//! session whose committed state it stores, or simply a [`geppui_board::Transaction`]. A
//! gesture is one intention: [`BoardModel::pick_up`] opens it, [`BoardModel::preview`]
//! shows each frame solved from the starting scene, and [`BoardModel::commit`],
//! [`BoardModel::transfer`], [`BoardModel::drop_on`] or [`BoardModel::cancel`] close it. A
//! drag from outside the board opens with [`BoardModel::begin_external`] and closes with
//! [`BoardModel::insert`], [`BoardModel::drop_on`] or [`BoardModel::cancel`]. The view never
//! computes a layout: every rectangle it shows is one the model returned.
//!
//! **Events.** [`BoardView`] reports what happened as [`BoardEvent`]s: a gesture started, a
//! preview frame, a commit, a transfer, an insertion, a drop on a target, a cancel, a
//! refusal with its [`Refusal`] reason, and a click on a grip.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod announce;
pub mod chrome;
pub mod content;
pub mod drag;
pub mod geometry;
pub mod ids;
pub mod keyboard;
pub mod render;
pub mod scroll;
pub mod targets;
mod view;

pub use announce::Announcement;
pub use chrome::{
    Chrome, Grip, KeyboardChrome, OnKey, OnPress, Press, ZoneLabel, chrome, chrome_in, chrome_with,
};
pub use content::{FrameState, Place, Shown, WidgetContent};
pub use drag::{
    BoardMotion, Drag, DragKind, Entering, Flight, Flip, LIFT_DISTANCE, Landing, ZoneHover,
    flipped, flips_between,
};
pub use geometry::{area_under, content_point, port, to_content, to_window, zone_at};
pub use ids::BoardIds;
pub use keyboard::KeyInput;
pub use render::{
    Guide, drop_zone, edit_outline, frame_box, guide, guides_in, insertion_line, label, origin,
    picture,
};
pub use scroll::{EdgeScroll, EdgeTrigger, ScrollDirection};
pub use targets::{DropTarget, Held};
pub use view::{AreaView, BoardView, Flown, Overlays, Scene};

/// GeppUI Board: the pure layout calculation of widget boards (clearance, bounded reflow and
/// alignment for free and stacked areas) this component draws.
pub use geppui_board as board;

use geppui::Rect;
use geppui_board::{AlignmentGuide, Gesture, Pointer, Refusal};

/// A widget the model shows, in its area's content coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetFrame<A> {
    /// The widget.
    pub id: String,
    /// Its area.
    pub area: A,
    /// Its rectangle inside the area's port (before scrolling).
    pub rect: Rect,
}

/// The answer to one preview frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    /// The frame found no layout: the last valid preview stays and the frame shows as
    /// refused.
    pub blocked: bool,
    /// Guide lines of an accepted snap, in the area's content coordinates.
    pub guides: Vec<AlignmentGuide>,
}

/// The document a board edits, as its gestures see it. `A` identifies the consumer's areas.
///
/// One gesture is one intention: [`Self::pick_up`] opens it, [`Self::preview`] shows each
/// pointer frame solved from the scene at pickup (so a pointer back at its origin restores
/// that scene exactly), and exactly one of [`Self::commit`], [`Self::transfer`],
/// [`Self::drop_on`] or [`Self::cancel`] closes it. A refused operation leaves the document
/// as it was.
pub trait BoardModel<A> {
    /// The widgets shown now (FLIP, landing rectangles and keyboard steps read them).
    fn frames(&self) -> Vec<WidgetFrame<A>>;
    /// Picks up `id` in `area` for `gesture` (a move or a resize): the areas a move may be
    /// dropped into, or why the widget cannot be picked up.
    fn pick_up(&mut self, id: &str, area: A, gesture: Gesture) -> Result<Vec<A>, Refusal>;
    /// Shows one frame of the open gesture on `id`; `None` when this gesture shows no live
    /// preview (the scene stays as it is until the release).
    fn preview(&mut self, id: &str, area: A, gesture: Gesture, pointer: Pointer)
    -> Option<Preview>;
    /// Releases the gesture where it is: the shown preview becomes one intention.
    fn commit(&mut self) -> Result<(), Refusal>;
    /// Releases a move over another area: the widget transfers to `to` at content point
    /// `at`. The gesture ends either way; a refusal restores the scene at pickup.
    fn transfer(&mut self, to: A, at: (f64, f64)) -> Result<(), Refusal>;
    /// Ends the gesture, or a drag from outside the board, without a change: the scene at
    /// pickup returns.
    fn cancel(&mut self);

    /// The consumer's drop targets (an empty slot waiting for a widget): places a held
    /// widget can be dropped on besides the areas' own layout, each in its area's content
    /// coordinates; the first one under the pointer counts. None by default.
    fn targets(&self) -> Vec<DropTarget<A>> {
        Vec::new()
    }
    /// Whether `target` takes the held widget. Asked once each time the pointer enters a
    /// target; `false` by default.
    fn accepts(&mut self, target: &str, held: &Held<'_, A>) -> bool {
        let _ = (target, held);
        false
    }
    /// Drops the held widget on `target`. The view has already closed a move with
    /// [`Self::cancel`], so the scene is the one at pickup; a drag from outside the board
    /// ends here either way. A refusal leaves the scene as it is. Refused by default.
    fn drop_on(&mut self, target: &str, held: &Held<'_, A>) -> Result<(), Refusal> {
        let _ = (target, held);
        Err(Refusal::Invalid)
    }

    /// A drag from outside the board, `key`, went live (it travelled the lift distance and
    /// has areas to go to). Nothing by default.
    fn begin_external(&mut self, key: &str) {
        let _ = key;
    }
    /// A drag from outside the board, `key`, released over the drop zone of `to` at content
    /// point `at`: the widget it brings is placed there. The drag ends either way. Refused by
    /// default.
    fn insert(&mut self, key: &str, to: A, at: (f64, f64)) -> Result<(), Refusal> {
        let _ = (key, to, at);
        Err(Refusal::Invalid)
    }

    /// Where a held widget would go in the stack `area` at content point `at`: the content
    /// y of the insertion line drawn there; `None` (the default) draws none.
    fn insertion(&self, area: A, at: (f64, f64)) -> Option<f64> {
        let _ = (area, at);
        None
    }
    /// Whether a move released over its own `area` is placed again at the pointer (a
    /// [`Self::transfer`] into its own area) instead of committing its preview: for an area
    /// whose moves show no live preview. `false` by default.
    fn places_at_release(&self, area: A) -> bool {
        let _ = area;
        false
    }
}

/// What a [`BoardView`] gesture did.
#[derive(Clone, Debug, PartialEq)]
pub enum BoardEvent<A> {
    /// A gesture went live: a move past the lift distance, or a resize at its press.
    Started {
        /// The held widget.
        id: String,
        /// The gesture.
        gesture: Gesture,
    },
    /// One preview frame was shown (or refused, keeping the last valid one).
    Preview {
        /// The held widget.
        id: String,
        /// The frame found no layout.
        blocked: bool,
    },
    /// The gesture was released where it was, as one intention.
    Committed {
        /// The widget.
        id: String,
    },
    /// The widget moved into another area, or was placed again in its own one.
    Transferred {
        /// The widget.
        id: String,
        /// Its new area.
        to: A,
    },
    /// A drag from outside the board placed its widget ([`BoardModel::insert`]).
    Inserted {
        /// The drag's key.
        key: String,
        /// The area.
        to: A,
    },
    /// The widget was dropped on one of the consumer's targets ([`BoardModel::drop_on`]).
    Dropped {
        /// The widget.
        id: String,
        /// The target.
        target: String,
    },
    /// The gesture ended without a change (Escape, a lost button, a change of the areas,
    /// leaving edit mode).
    Cancelled {
        /// The widget.
        id: String,
    },
    /// The model refused (also a drag from outside the board with no area to go to, or
    /// released over none): the scene is as it was before the gesture.
    Refused {
        /// The widget (for a drag from outside the board, its key).
        id: String,
        /// Why.
        refusal: Refusal,
    },
    /// A short click on a frame's grip (no gesture).
    Clicked {
        /// The widget.
        id: String,
    },
}

#[cfg(test)]
mod tests;
