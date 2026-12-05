//! Edge, center and spacing alignment with hysteresis of one region,
//! computed by the GeppUI Board. Geometry only: group membership, presentation and pointer
//! state stay outside.
use super::area;
use super::policy::GAP;
use super::reflow::{Budget, ReflowResult};
use super::types::{Axis, Bounds, Constraints, Gesture, Placement, Surface};

pub use geppui_board::alignment::{
    ALIGNMENT_ENTER, ALIGNMENT_EXIT, AlignmentCandidate, AlignmentGuide, AlignmentKey,
    AlignmentLocks, Anchor, GuideKind,
};

/// Result of [`aligned_gesture`].
#[derive(Clone, Debug, PartialEq)]
pub struct AlignedGesture {
    /// The accepted solve (counters include every attempted solve).
    pub result: ReflowResult,
    /// Locks to carry into the next frame of the same gesture.
    pub locks: AlignmentLocks,
    /// Guides of the accepted alignment.
    pub guides: Vec<AlignmentGuide>,
}

/// Every alignment candidate of `rect` against `peers` on `axes` (spacing at [`GAP`]).
pub fn alignment_candidates(
    rect: &Bounds,
    peers: &[Placement],
    kind: Gesture,
    axes: &[Axis],
) -> Vec<AlignmentCandidate> {
    geppui_board::alignment_candidates_with_gap(rect, &area::detached(peers), kind, axes, GAP)
}

/// Chooses at most one candidate per axis: a held lock within [`ALIGNMENT_EXIT`], else the
/// nearest entering candidate within [`ALIGNMENT_ENTER`]. Returns the snapped rectangle,
/// the new locks and the chosen candidates.
pub fn resolve_alignment(
    rect: &Bounds,
    peers: &[Placement],
    previous: &AlignmentLocks,
    kind: Gesture,
    axes: &[Axis],
) -> (Bounds, AlignmentLocks, Vec<AlignmentCandidate>) {
    geppui_board::resolve_alignment_with_gap(
        rect,
        &area::detached(peers),
        previous,
        kind,
        axes,
        GAP,
    )
}

/// [`aligned_gesture`] for a move.
pub fn aligned_move(
    source: &[Placement],
    id: &str,
    requested: Bounds,
    surface: &Surface,
    cs: &Constraints,
    previous: &AlignmentLocks,
    budget: Budget,
) -> AlignedGesture {
    aligned_gesture(
        source,
        id,
        requested,
        surface,
        cs,
        Gesture::Move,
        previous,
        budget,
    )
}

/// Solves the ordinary request first, then spends only the remaining budget on a snapped
/// variant. A rejected or invalid snap cannot consume the ordinary solution.
#[allow(clippy::too_many_arguments)]
pub fn aligned_gesture(
    source: &[Placement],
    id: &str,
    requested: Bounds,
    surface: &Surface,
    cs: &Constraints,
    kind: Gesture,
    previous: &AlignmentLocks,
    budget: Budget,
) -> AlignedGesture {
    let solved = geppui_board::aligned_gesture(
        &area::placements(source, surface.region),
        id,
        requested,
        &area::surface(surface),
        &area::constraints(cs, surface.region),
        kind,
        previous,
        budget,
    );
    AlignedGesture {
        result: area::result(source, solved.result, surface.region),
        locks: solved.locks,
        guides: solved.guides,
    }
}
