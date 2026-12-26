//! The scene a session shows: its regions' measured sizes, the document projected into them, and
//! what of a document nobody can show again.
use super::model::{FormatSource, WorkbenchSnapshot, active_placements, snapshot_constraints};
use super::presentations::panel_ids;
use super::registry::Registry;
use crate::freeform::project_region;
use crate::layout::{PerRegion, Placement, Region, Size, Surface, settle_placements};

/// Measured inner sizes of the three regions plus Main's expansion option.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SessionSurfaces {
    /// Inner size per region.
    pub sizes: PerRegion<Size>,
    /// Whether Main is horizontally expanded.
    pub expanded: bool,
}

impl SessionSurfaces {
    /// The solver surface of a region.
    pub fn surface(&self, region: Region) -> Surface {
        Surface::of(
            region,
            *self.sizes.get(region),
            self.expanded && region == Region::Main,
        )
    }
}

/// The settled snapshot.
pub fn settle_snapshot(snapshot: &WorkbenchSnapshot) -> WorkbenchSnapshot {
    let mut next = snapshot.clone();
    settle_placements(&mut next.placements);
    next
}

/// The visible scene the host renders: the active Sidebar stack and every region projected
/// into its measured size; references follow feasible measurements.
pub fn project_view(
    snapshot: &WorkbenchSnapshot,
    registry: &Registry,
    surfaces: &SessionSurfaces,
) -> (WorkbenchSnapshot, PerRegion<bool>) {
    let constraints = snapshot_constraints(snapshot, registry);
    let panels = panel_ids(snapshot);
    let visible: Vec<Placement> = active_placements(snapshot, true)
        .into_iter()
        .filter(|p| constraints.get(&p.id).is_some() && !panels.contains(&p.id))
        .collect();
    let project = |region: Region| {
        project_region(
            &visible,
            &snapshot.reference,
            region,
            *surfaces.sizes.get(region),
            surfaces.expanded && region == Region::Main,
            &constraints,
        )
    };
    let projected = PerRegion {
        main: project(Region::Main),
        sidebar: project(Region::Sidebar),
        bottom: project(Region::Bottom),
    };
    let feasible = PerRegion {
        main: projected.main.feasible,
        sidebar: projected.sidebar.feasible,
        bottom: projected.bottom.feasible,
    };
    let mut view = snapshot.clone();
    for p in &mut view.placements {
        if let Some(q) = projected
            .get(p.region)
            .placements
            .iter()
            .find(|q| q.id == p.id)
        {
            *p = q.clone();
        }
    }
    for region in Region::ALL {
        let m = *surfaces.sizes.get(region);
        if *feasible.get(region) && m.width > 0.0 && m.height > 0.0 {
            *view.reference.get_mut(region) = Size::new(
                m.width,
                if region == Region::Sidebar {
                    m.height.max(projected.sidebar.world.height)
                } else {
                    m.height
                },
            );
        }
    }
    (view, feasible)
}

/// Takes out of `snapshot` what the person has no way to see or remove, which would use up the
/// widgets that a document can have:
/// - a widget of the Sidebar that no bar has, since a bar is the only way to it;
/// - a view that is neither in the scene nor held `aside` by an emptied format.
///
/// GeppIO's own types keep both, for when they are shown again. Whether the contributor of another
/// is here makes no difference, so nothing goes because a contributor left.
pub(super) fn drop_lost(
    snapshot: &mut WorkbenchSnapshot,
    registry: &Registry,
    aside: Option<&FormatSource>,
) {
    let bars = &snapshot.organization.bars;
    let in_a_bar = |t: &str| bars.iter().any(|b| b.members.iter().any(|m| m == t));
    let unseen = |id: &str| {
        let type_id = snapshot.type_of(id);
        type_id.is_some_and(|t| registry.own(t).is_none() && !in_a_bar(t))
    };
    let in_the_sidebar = snapshot.placements.iter();
    let in_the_sidebar = in_the_sidebar.filter(|p| p.region == Region::Sidebar);
    let gone: Vec<String> = in_the_sidebar
        .filter(|p| unseen(&p.id))
        .map(|p| p.id.clone())
        .collect();
    snapshot.placements.retain(|p| !gone.contains(&p.id));
    let placed = snapshot.placements.iter();
    let aside = aside.into_iter().flat_map(|source| &source.placements);
    let kept: Vec<&str> = placed.chain(aside).map(|p| p.id.as_str()).collect();
    let views = &mut snapshot.organization.views;
    views.retain(|v| registry.own(&v.type_id).is_some() || kept.contains(&v.id.as_str()));
}
