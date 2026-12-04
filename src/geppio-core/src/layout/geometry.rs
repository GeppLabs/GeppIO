//! Clearance, validity and candidate rectangles of region layouts, computed by the GeppUI Board with each region solved as
//! one board area.
use super::area;
use super::policy::GAP;
use super::types::{Bounds, Constraint, Constraints, Direction, Gesture, Placement, Size, Surface};

pub use geppui_board::geometry::{EPSILON, clamp, distance, same, too_close};

/// Whether two rectangles violate GeppIO's widget clearance ([`GAP`] on a separating axis).
pub fn collides(a: &Bounds, b: &Bounds) -> bool {
    too_close(a, b, Size::new(GAP, GAP))
}

/// Whether a handle may resize under a constraint.
pub fn allows_resize(d: Direction, c: &Constraint) -> bool {
    // Region eligibility never affects resize handles.
    geppui_board::allows_resize(d, &area::constraint(c, true))
}

/// Finite, non-negative, within min/max and inside the surface limit.
pub fn valid_rect(p: &Bounds, s: &Surface, c: &Constraint) -> bool {
    geppui_board::valid_rect(
        p,
        &area::surface(s),
        &area::constraint(c, c.allows(s.region)),
    )
}

/// A complete valid region layout: bounded count, unique identities, eligible constraints,
/// placements of the surface's region only, valid rectangles and pairwise clearance.
pub fn valid_layout(ps: &[Placement], s: &Surface, cs: &Constraints) -> bool {
    geppui_board::valid_layout(
        &area::placements(ps, s.region),
        &area::surface(s),
        &area::constraints(cs, s.region),
    )
}

/// The requested rectangle of a pointer delta. Opposite edges remain anchored and deltas
/// stay unrounded. Returns `None` for a non-finite delta.
pub fn candidate(
    p: &Placement,
    dx: f64,
    dy: f64,
    kind: Gesture,
    s: &Surface,
    c: &Constraint,
) -> Option<Bounds> {
    geppui_board::candidate(
        &area::placement(p, p.region == s.region),
        dx,
        dy,
        kind,
        &area::surface(s),
        &area::constraint(c, c.allows(s.region)),
    )
}

/// Accepts actual geometry as the next automatic size baseline.
/// Returns whether any placement changed.
pub fn settle_placements(placements: &mut [Placement]) -> bool {
    let mut settled = area::detached(placements);
    let changed = geppui_board::settle_placements(&mut settled);
    for (p, s) in placements.iter_mut().zip(settled) {
        p.preferred = s.preferred;
    }
    changed
}
