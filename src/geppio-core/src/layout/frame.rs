//! One preview frame of a region gesture, solved by the GeppUI Board from the gesture's
//! starting scene with the region's area features (see [`geppui_board::pickup`]).
use super::alignment::{AlignmentGuide, AlignmentLocks};
use super::reflow::ReflowResult;
use super::types::{Bounds, Constraints, Gesture, Placement, Surface};
use super::{area, regions};

pub use geppui_board::pickup::Pointer;

/// The solution of one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameSolution {
    /// The rectangle the pointer requests.
    pub requested: Bounds,
    /// The accepted solve (counters include every attempted solve).
    pub result: ReflowResult,
    /// Guide lines of an accepted snap over the gesture's own region.
    pub guides: Vec<AlignmentGuide>,
    /// The locks of this solve.
    pub locks: AlignmentLocks,
    /// The locks to carry into the next frame (a valid frame over the origin only).
    pub held: Option<AlignmentLocks>,
}

/// Solves one frame of a gesture on `original` from the starting `scene` of the surface's
/// region. Returns `None` when `original` has no constraint or the delta is not finite.
pub fn solve_frame(
    scene: &[Placement],
    original: &Placement,
    kind: Gesture,
    pointer: Pointer,
    held: Option<&AlignmentLocks>,
    surface: &Surface,
    cs: &Constraints,
) -> Option<FrameSolution> {
    let region = surface.region;
    let solved = geppui_board::solve_frame(
        &area::placements(scene, region),
        &area::placement(original, original.region == region),
        kind,
        pointer,
        held,
        &area::surface(surface),
        &area::constraints(cs, region),
        regions::area(region).features,
    )?;
    Some(FrameSolution {
        requested: solved.requested,
        result: area::result(scene, solved.result, region),
        guides: solved.guides,
        locks: solved.locks,
        held: solved.held,
    })
}
