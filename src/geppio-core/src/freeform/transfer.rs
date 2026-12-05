//! Minimal region transfer route: the destination area's
//! acceptance rule, then the GeppUI Board's transfer (a vacant seed or a bounded insertion
//! through the same solver). A failed transfer is atomic.
use geppio_i18n::Msg;

use super::policy::{constraint_in_region, constraints_for};
use crate::layout::{Constraints, Placement, References, Region, Size, Surface, area, regions};

/// The display name of a region in GeppIO's messages and accessible names: the glossary's
/// Main area, Sidebar and Bottom panel.
pub fn region_label(region: Region) -> Msg {
    match region {
        Region::Main => Msg::CommonMainArea,
        Region::Sidebar => Msg::WorkbenchSidebar,
        Region::Bottom => Msg::CommonBottomPanel,
    }
}

/// A region as the destination of a transfer inside a sentence, named with its article
/// ("the Sidebar"), so that each language writes it in its own grammar.
pub fn region_target(region: Region) -> Msg {
    match region {
        Region::Main => Msg::EditTransferTargetMain,
        Region::Sidebar => Msg::EditTransferTargetSidebar,
        Region::Bottom => Msg::EditTransferTargetBottom,
    }
}

/// Moves `id` into `target` at `at` (default origin) with its preferred size, displacing
/// peers through the solver. Returns the new placements (snapshot order) and references.
pub fn transfer(
    placements: &[Placement],
    reference: &References,
    id: &str,
    target: &Surface,
    at: Option<(f64, f64)>,
    constraints: &Constraints,
) -> Option<(Vec<Placement>, References)> {
    let p = placements.iter().find(|p| p.id == id)?;
    let declaration = constraints.get(id)?;
    regions::area(target.region)
        .accepts(&regions::widget(id, declaration))
        .ok()?;
    let c = constraint_in_region(declaration, target.region);
    let cs = constraints_for(target, constraints);
    let peers: Vec<Placement> = placements
        .iter()
        .filter(|q| q.id != id && q.region == target.region)
        .cloned()
        .collect();
    let solved = geppui_board::transfer(
        &area::placements(&peers, target.region),
        &area::placement(p, true),
        &area::constraint(&c, true),
        &area::constraints(&cs, target.region),
        &area::surface(target),
        at,
    )
    .ok()?;
    let solved = area::in_region(solved, target.region);
    let mut next_reference = *reference;
    *next_reference.get_mut(target.region) = Size::new(
        target.width,
        if target.region == Region::Sidebar {
            solved
                .iter()
                .fold(target.height, |h, q| h.max(q.y + q.height))
        } else {
            target.height
        },
    );
    let next = placements
        .iter()
        .map(|q| solved.iter().find(|n| n.id == q.id).unwrap_or(q).clone())
        .collect();
    Some((next, next_reference))
}
