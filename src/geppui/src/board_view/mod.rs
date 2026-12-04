//! The GeppUI Board component: it draws the areas of a [`geppui_board::Board`] in GPUI and
//! runs their widget gestures. The calculation (clearance, reflow, alignment, projection,
//! transfers, transactions) stays in `geppui-board`; this module turns pointer and keyboard
//! input into calls on the consumer's [`BoardModel`] and the model's answers into motion and
//! feedback. It knows nothing about any consumer: widget content, every label and accessible
//! name, the motion and the edited document come from the consumer.
//!
//! - [`geometry`]: an area's port from its container and the area's inset, window and
//!   content coordinates, drop-zone and area hit-testing, and a frame's resize zones.
//! - [`drag`]: the held widget ([`Drag`]: the 5 px lift, the pickup picture, the solver
//!   frame of the pointer), drop-zone hover ([`ZoneHover`]), flights ([`Flight`]), FLIP
//!   ([`Flip`]) and entering frames ([`Entering`]), timed by a [`BoardMotion`].
//! - [`scroll`]: auto-scroll near an area's edges ([`EdgeScroll`]).
//! - [`keyboard`]: arrow-key steps and revealing a moved widget.
//! - [`render`]: the frame box and its edit chrome (move heading, eight resize zones, grip),
//!   the drag picture and label, the origin placeholder, drop zones, guides, a stack's
//!   insertion line and the edit outline.
//! - [`BoardView`]: the whole gesture lifecycle over a [`BoardModel`] for consumers without
//!   gestures of their own; a consumer with its own (GeppIO adds catalog drags, format slots
//!   and bar switching) composes the parts above in the same order.
//!
//! **Model seam.** A consumer implements [`BoardModel`] over its own document: GeppIO over
//! its edit session (whose committed state is its persisted workbench), a simple consumer
//! over a [`geppui_board::Transaction`]. A gesture is one intention: [`BoardModel::pick_up`]
//! opens it, [`BoardModel::preview`] shows each frame solved from the starting scene, and
//! [`BoardModel::commit`], [`BoardModel::transfer`] or [`BoardModel::cancel`] close it.
//!
//! **Events.** [`BoardView`] reports what happened as [`BoardEvent`]s: a gesture started, a
//! preview frame, a commit, a transfer, a cancel, a refusal with its
//! [`Refusal`] reason, and a click on a grip.
pub mod drag;
pub mod geometry;
pub mod keyboard;
pub mod render;
pub mod scroll;
mod view;

pub use drag::{
    BoardMotion, Drag, DragKind, Entering, Flight, Flip, LIFT_DISTANCE, Landing, ZoneHover,
    flipped, flips_between,
};
pub use geometry::{area_under, content_point, port, to_content, to_window, zone_at};
pub use render::{
    Chrome, Grip, Guide, KeyboardChrome, OnKey, OnPress, Press, ZoneLabel, chrome, drop_zone,
    edit_outline, frame_box, guide, guides_in, insertion_line, label, origin, picture,
};
pub use scroll::{EdgeScroll, ScrollDirection};
pub use view::{AreaView, BoardView, Scene};

use geppui_board::{AlignmentGuide, Gesture, Pointer, Refusal};

use crate::metrics::Rect;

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
/// that scene exactly), and exactly one of [`Self::commit`], [`Self::transfer`] or
/// [`Self::cancel`] closes it. A refused operation leaves the document as it was.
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
    /// Ends the gesture without a change: the scene at pickup returns.
    fn cancel(&mut self);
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
    /// The widget moved into another area.
    Transferred {
        /// The widget.
        id: String,
        /// Its new area.
        to: A,
    },
    /// The gesture ended without a change (Escape, a lost button, a refused lift).
    Cancelled {
        /// The widget.
        id: String,
    },
    /// The model refused: the scene is as it was before the gesture.
    Refused {
        /// The widget.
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
