//! Conversions between the region model and the region-free GeppUI Board. Every layout
//! operation solves one region as one area of GeppIO's board ([`regions`]): placements of
//! that region belong to the area, the area's acceptance rule decides which widgets are
//! allowed in it, and the area's arrangement and rules decide how it arranges them.
use geppui_board as board;

use super::reflow::ReflowResult;
use super::regions;
use super::types::{Constraint, Constraints, Placement, Region, Surface};

/// The board surface of a region surface: the region's area measured at its size.
pub(crate) fn surface(s: &Surface) -> board::Surface {
    regions::area(s.region).surface(s.width, s.height, s.expanded)
}

/// A board placement; `in_area` says whether it belongs to the region being solved.
pub(crate) fn placement(p: &Placement, in_area: bool) -> board::Placement {
    board::Placement {
        id: p.id.clone(),
        x: p.x,
        y: p.y,
        width: p.width,
        height: p.height,
        preferred: p.preferred,
        in_area,
    }
}

/// The board placements of a solve of `region`: only its own placements belong to the area.
pub(crate) fn placements(ps: &[Placement], region: Region) -> Vec<board::Placement> {
    ps.iter()
        .map(|p| placement(p, p.region == region))
        .collect()
}

/// Board placements for calculations that never read area membership (alignment
/// candidates, settlement and projection).
pub(crate) fn detached(ps: &[Placement]) -> Vec<board::Placement> {
    ps.iter().map(|p| placement(p, true)).collect()
}

/// A board constraint; `allowed` says whether the widget may live in the region being
/// solved.
pub(crate) fn constraint(c: &Constraint, allowed: bool) -> board::Constraint {
    board::Constraint {
        min: c.min,
        max: c.max,
        resize_x: c.resize_x,
        resize_y: c.resize_y,
        allowed,
    }
}

/// The board constraints of a solve of `region`: a widget is allowed when the region's
/// acceptance rule accepts it.
pub(crate) fn constraints(cs: &Constraints, region: Region) -> board::Constraints {
    let area = regions::area(region);
    cs.iter()
        .map(|(id, c)| {
            let allowed = area.accepts(&regions::widget(id, c)).is_ok();
            (id.to_owned(), constraint(c, allowed))
        })
        .collect()
}

/// Board constraints for calculations that never read eligibility (projection).
pub(crate) fn declared(cs: &Constraints) -> board::Constraints {
    cs.iter()
        .map(|(id, c)| (id.to_owned(), constraint(c, true)))
        .collect()
}

/// Board placements that all belong to `region` again.
pub(crate) fn in_region(solved: Vec<board::Placement>, region: Region) -> Vec<Placement> {
    solved
        .into_iter()
        .map(|p| Placement {
            id: p.id,
            region,
            x: p.x,
            y: p.y,
            width: p.width,
            height: p.height,
            preferred: p.preferred,
        })
        .collect()
}

/// Reattaches regions to solved placements. The board returns every placement in snapshot
/// order and never changes membership, so each solved placement takes the region of the
/// snapshot placement at the same index, or of the same identity if the order ever differs.
fn regional(
    source: &[Placement],
    solved: Vec<board::Placement>,
    fallback: Region,
) -> Vec<Placement> {
    solved
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            let region = source
                .get(i)
                .filter(|q| q.id == p.id)
                .or_else(|| source.iter().find(|q| q.id == p.id))
                .map_or(fallback, |q| q.region);
            Placement {
                id: p.id,
                region,
                x: p.x,
                y: p.y,
                width: p.width,
                height: p.height,
                preferred: p.preferred,
            }
        })
        .collect()
}

/// The region result of a board solve of `source`.
pub(crate) fn result(
    source: &[Placement],
    solved: board::ReflowResult,
    fallback: Region,
) -> ReflowResult {
    ReflowResult {
        status: solved.status,
        placements: regional(source, solved.placements, fallback),
        reason: solved.reason,
        states: solved.states,
        probes: solved.probes,
        candidates: solved.candidates,
    }
}
