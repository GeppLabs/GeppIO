//! Layout (`cases/layout.json`): bounded reflow.

use crate::common::json::Json;
use geppio_core::layout::{Budget, Constraints, Placement, Surface, reflow};

use crate::common::model::{bounds, constraints, gesture, placements, result_json, surface};
use crate::common::{Cases, GEOMETRY, get, num, text};

/// A recorded scene: its placements, surface and constraints.
pub struct Scene {
    pub source: Vec<Placement>,
    pub surface: Surface,
    pub constraints: Constraints,
}

/// The scene `name` of `cases/layout.json`.
pub fn scene(cases: &Cases, name: &str) -> Scene {
    let s = cases.named("scenes", name);
    Scene {
        source: placements(get(s, "source")),
        surface: surface(get(s, "surface")),
        constraints: constraints(get(s, "constraints")),
    }
}

#[test]
fn reflow_cases_match() {
    let cases = Cases::load("layout");
    let section = cases.section("reflow");
    let mut golden = cases.golden("reflow", GEOMETRY);
    for case in &section {
        let scene = scene(&cases, text(case, "scene"));
        let budget = case
            .get("budget")
            .filter(|b| **b != Json::Null)
            .map(|b| Budget {
                probes: num(b, "probes") as i64,
                states: num(b, "states") as i64,
            })
            .unwrap_or_default();
        let result = reflow(
            &placements(get(case, "source")),
            text(case, "id"),
            bounds(get(case, "rect")),
            &scene.surface,
            &scene.constraints,
            gesture(get(case, "gesture")),
            budget,
        );
        golden.record(case, result_json(&result));
    }
    golden.finish();
    assert!(section.len() >= 10);
}
