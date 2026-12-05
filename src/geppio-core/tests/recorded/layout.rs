//! Layout (`cases/layout.json`): the collation of ids and bounded reflow.

use geppio_core::json::Json;
use geppio_core::layout::{Budget, Constraints, Placement, Surface, reflow};

use crate::common::model::{bounds, constraints, gesture, placements, result_json, surface};
use crate::common::{Cases, EXACT, GEOMETRY, get, num, text};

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
fn collation_matches_locale_compare() {
    let cases = Cases::load("layout");
    let mut golden = cases.golden("collation", EXACT);
    for case in cases.section("collation") {
        let mut sorted: Vec<&str> = get(&case, "strings")
            .as_array()
            .expect("strings")
            .iter()
            .map(|v| v.as_str().expect("string"))
            .collect();
        sorted.sort_by(|a, b| geppio_core::js::locale_compare(a, b));
        golden.record(
            &case,
            Json::Array(sorted.into_iter().map(Json::from).collect()),
        );
    }
    golden.finish();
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
