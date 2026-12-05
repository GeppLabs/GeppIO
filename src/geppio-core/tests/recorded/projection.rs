//! Projection (`cases/projection.json`): a region's placements projected onto another size,
//! and, when a case asks for it, projected back.

use geppio_core::freeform::project_region;

use crate::common::model::{
    constraints, per_region, placements, placements_json, region, size, size_json,
};
use crate::common::{Cases, GEOMETRY, get, object, text, with_some};

#[test]
fn projections_match() {
    let cases = Cases::load("projection");
    let section = cases.section("cases");
    let mut golden = cases.golden("cases", GEOMETRY);
    for case in &section {
        let s = cases.named("sources", text(case, "source"));
        let reference = per_region(get(s, "reference"));
        let source = placements(get(s, "placements"));
        let cs = constraints(get(s, "constraints"));
        let region = region(get(case, "region"));
        let available = size(get(case, "available"));
        let expanded = get(case, "expanded").as_bool().expect("expanded");
        let projection = project_region(&source, &reference, region, available, expanded, &cs);
        let back = get(case, "back").as_bool().expect("back").then(|| {
            let mut moved = reference;
            *moved.get_mut(region) = available;
            // The projected placements are passed as the whole source.
            let returned = project_region(
                &projection.placements,
                &moved,
                region,
                *reference.get(region),
                expanded,
                &cs,
            );
            object([
                ("feasible", returned.feasible.into()),
                ("placements", placements_json(&returned.placements)),
                ("world", size_json(returned.world)),
            ])
        });
        let result = object([
            ("feasible", projection.feasible.into()),
            ("placements", placements_json(&projection.placements)),
            ("world", size_json(projection.world)),
        ]);
        golden.record(case, with_some(result, "back", back));
    }
    golden.finish();
    assert!(section.len() >= 20);
}
