//! Region policy: a constraint as a region and its surface see it.
use crate::layout::{Constraint, Constraints, Region, Surface, regions};

/// The constraint with the region's responsive minimum applied.
pub fn constraint_in_region(constraint: &Constraint, region: Region) -> Constraint {
    match constraint.region_min.get(region) {
        Some(min) => Constraint {
            min: *min,
            ..constraint.clone()
        },
        None => constraint.clone(),
    }
}

/// Constraints as a surface's solver sees them: the region's responsive minimum, then the
/// region's arrangement fits them, so Sidebar width and Bottom height follow the surface and
/// are not resizable ([`geppui_board::fit`]).
pub fn constraints_for(surface: &Surface, constraints: &Constraints) -> Constraints {
    let arrangement = regions::arrangement(surface.region);
    constraints.map(|declared| {
        let c = constraint_in_region(declared, surface.region);
        let (min, max, (resize_x, resize_y)) = geppui_board::fit(
            arrangement,
            surface.size(),
            (c.min, c.max, (c.resize_x, c.resize_y)),
        );
        Constraint {
            min,
            max,
            resize_x,
            resize_y,
            ..c
        }
    })
}
