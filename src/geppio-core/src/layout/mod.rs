//! GeppIO's continuous CSS-pixel widget layout:
//! constraints, clearance, candidate rectangles, bounded reflow and alignment. The
//! calculation itself is the region-free GeppUI Board ([`geppui_board`]); this module adds
//! the three regions, configures each one as an area of a board ([`regions`]: Main free and
//! expandable, Sidebar a vertical stack, Bottom a horizontal stack) and solves each region
//! as that area. Every operation performs its f64 arithmetic in a fixed order.
#![warn(missing_docs)]
pub mod alignment;
pub(crate) mod area;
pub mod frame;
pub mod geometry;
pub mod reflow;
pub mod regions;
pub mod types;

pub use alignment::{
    ALIGNMENT_ENTER, ALIGNMENT_EXIT, AlignedGesture, AlignmentCandidate, AlignmentGuide,
    AlignmentKey, AlignmentLocks, Anchor, GuideKind, aligned_gesture, aligned_move,
    alignment_candidates, resolve_alignment,
};
pub use frame::{FrameSolution, Pointer, solve_frame};
pub use geometry::{
    EPSILON, allows_resize, candidate, clamp, collides, distance, same, settle_placements,
    too_close, valid_layout, valid_rect,
};
pub use reflow::{BlockReason, Budget, ReflowResult, Status, reflow};
pub use types::*;

/// Shared policy constants: the board's limits plus GeppIO's own values,
/// which [`regions`] passes to the areas.
pub mod policy {
    use super::area;
    use super::types::{Size, Surface};

    pub use geppui_board::policy::{MAX_COORDINATE, MAX_LOCAL_TRAVEL};

    /// Clearance between widgets on a separating axis, in every region.
    pub const GAP: f64 = 10.0;
    /// Widget cap per document and per region.
    pub const MAX_WIDGETS: usize = 16;
    /// Sidebar inner inset.
    pub const INSET: f64 = 15.0;
    /// Individual dimension cap.
    pub const MAX_SIZE: f64 = 4096.0;
    /// Input byte cap (64 KiB).
    pub const MAX_BYTES: usize = 64 * 1024;

    /// The usable limit of a surface: expanded Main is horizontally unbounded and the
    /// Sidebar is vertically unbounded.
    pub fn surface_limit(s: &Surface) -> Size {
        geppui_board::policy::surface_limit(&area::surface(s))
    }
}
