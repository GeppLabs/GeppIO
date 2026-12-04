//! Bounded continuous reflow of one region, solved by the GeppUI Board with
//! the region as one board area. Phase order, budgets, ranking tuples and the
//! `states`/`probes`/`candidates` counters are fixed by the recorded expected results.
use super::area;
use super::types::{Bounds, Constraints, Gesture, Placement, Surface};

pub use geppui_board::reflow::{BlockReason, Budget, Status};

/// Result of [`reflow`].
#[derive(Clone, Debug, PartialEq)]
pub struct ReflowResult {
    /// Valid or blocked.
    pub status: Status,
    /// Every placement of the snapshot, in snapshot order.
    pub placements: Vec<Placement>,
    /// Why the solve was blocked.
    pub reason: Option<BlockReason>,
    /// Visited states.
    pub states: i64,
    /// Candidate probes, including rejected ones.
    pub probes: i64,
    /// Accepted candidates.
    pub candidates: i64,
}

/// Solves one intention: `id` requests `rect` under `gesture`; neighbours move or compress
/// within the bounded search. The snapshot is never mutated.
pub fn reflow(
    snapshot: &[Placement],
    id: &str,
    rect: Bounds,
    surface: &Surface,
    cs: &Constraints,
    gesture: Gesture,
    budget: Budget,
) -> ReflowResult {
    let solved = geppui_board::reflow(
        &area::placements(snapshot, surface.region),
        id,
        rect,
        &area::surface(surface),
        &area::constraints(cs, surface.region),
        gesture,
        budget,
    );
    area::result(snapshot, solved, surface.region)
}
