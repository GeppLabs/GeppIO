//! Stable viewport projection of one region, computed by the
//! GeppUI Board ([`geppui_board::projection`]) with the region as its area. Stable source
//! separations become a DAG, never a packing order; binary fitting replaces integer
//! decrement loops. There is no viewport history, gravity, coordinate rounding or implicit
//! persistence.
use super::policy::constraint_in_region;
use crate::layout::{Constraints, Placement, References, Region, Size, Surface, area};

/// A region presentation derived from a stable source.
#[derive(Clone, Debug, PartialEq)]
pub struct Projection {
    /// The region's placements (source rectangles when infeasible).
    pub placements: Vec<Placement>,
    /// Whether relationships and minima fit the available size.
    pub feasible: bool,
    /// Scroll world size of the region.
    pub world: Size,
}

/// Projects one region of a stable source into `available`. Equal inputs
/// give equal results; A→B→A never accumulates drift.
pub fn project_region(
    placements: &[Placement],
    reference: &References,
    region: Region,
    available: Size,
    expanded: bool,
    constraints: &Constraints,
) -> Projection {
    let constraints = constraints.map(|c| constraint_in_region(c, region));
    let ps: Vec<Placement> = placements
        .iter()
        .filter(|p| p.region == region)
        .cloned()
        .collect();
    let projected = geppui_board::project(
        &area::detached(&ps),
        *reference.get(region),
        &area::surface(&Surface::new(
            region,
            available.width,
            available.height,
            expanded,
        )),
        &area::declared(&constraints),
    );
    Projection {
        placements: area::in_region(projected.placements, region),
        feasible: projected.feasible,
        world: projected.world,
    }
}
