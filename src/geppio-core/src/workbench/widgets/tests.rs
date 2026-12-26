use super::*;
use crate::freeform::constraint_in_region;
use crate::layout::Bounds;
use crate::workbench::model::{FormatSource, initial_workbench};

const LATER: &str = "host:later";

/// The least size of the type `id` in `region`, and nothing where it cannot be.
fn least(registry: &Registry, id: &str, region: Region) -> Option<Size> {
    let c = &registry.get(id).expect("held").constraint;
    c.allows(region)
        .then(|| constraint_in_region(c, region).min)
}

#[test]
fn the_size_that_a_widget_goes_back_to_counts_too() {
    let mut document = initial_workbench();
    document
        .organization
        .views
        .push(View::new("host:later:view:1", LATER));
    let bounds = Bounds::new(0.0, 0.0, 500.0, 400.0);
    let mut placement = Placement::new("host:later:view:1", Region::Main, bounds);
    placement.preferred = Size::new(300.0, 500.0);
    document.placements.push(placement);
    let mut held = Held::default();
    held.snapshot(&document);
    let registry = derive(&Registry::default(), &held);
    let size = Size::new(300.0, 400.0);
    assert_eq!(least(&registry, LATER, Region::Main), Some(size));
}

#[test]
fn what_a_format_holds_aside_counts_where_it_was() {
    let (view, bounds) = ("host:later:view:1", Bounds::new(0.0, 0.0, 200.0, 150.0));
    let mut draft = SessionDraft::new(initial_workbench());
    let views = &mut draft.snapshot.organization.views;
    views.push(View::new(view, LATER));
    draft.format_source = Some(FormatSource {
        placements: vec![Placement::new(view, Region::Main, bounds)],
        reference: draft.snapshot.reference,
    });
    let mut held = Held::default();
    held.draft(&draft);
    let registry = derive(&Registry::default(), &held);
    let size = Size::new(200.0, 150.0);
    assert_eq!(least(&registry, LATER, Region::Main), Some(size));
    assert_eq!(least(&registry, LATER, Region::Bottom), None);
}

#[test]
fn a_view_counts_by_the_type_that_its_document_gives_it() {
    // One view id in two scenes, each with a type of its own.
    let mut document = initial_workbench();
    let view = "shared";
    let bounds = |width, height| Bounds::new(0.0, 0.0, width, height);
    document
        .organization
        .views
        .push(View::new(view, "host:one"));
    document
        .placements
        .push(Placement::new(view, Region::Main, bounds(300.0, 300.0)));
    let mut other = document.clone();
    other.organization.views = vec![View::new(view, "host:two")];
    other.placements = vec![Placement::new(view, Region::Bottom, bounds(200.0, 120.0))];
    let mut held = Held::default();
    held.snapshot(&document);
    held.snapshot(&other);
    let registry = derive(&Registry::default(), &held);
    let regions = |id: &str| registry.get(id).map(|t| t.constraint.regions.clone());
    assert_eq!(regions("host:one"), Some(vec![Region::Main]));
    assert_eq!(regions("host:two"), Some(vec![Region::Bottom]));
}
