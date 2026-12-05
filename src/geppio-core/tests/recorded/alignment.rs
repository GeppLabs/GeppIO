//! Alignment (`cases/layout.json`, `scripts`): pointer frames of a gesture over a recorded
//! scene, each with its requested rectangle, its aligned solve, the locks it holds and the
//! guides it shows.

use crate::common::json::Json;
use geppio_core::layout::{AlignmentLocks, Budget, Status, aligned_gesture, candidate};

use crate::common::model::{bounds_json, gesture, guides_json, locks_json, result_json};
use crate::common::{Cases, GEOMETRY, array, get, num, object, text};
use crate::layout::scene;

#[test]
fn alignment_scripts_match() {
    let cases = Cases::load("layout");
    let scripts = cases.section("scripts");
    let mut golden = cases.golden("scripts", GEOMETRY);
    let mut frames = 0;
    for script in &scripts {
        let scene = scene(&cases, text(script, "scene"));
        let id = text(script, "id");
        let kind = gesture(get(script, "kind"));
        let original = scene
            .source
            .iter()
            .find(|p| p.id == id)
            .expect("gesture view");
        let mut held = AlignmentLocks::default();
        let mut results = Vec::new();
        for frame in array(script, "frames") {
            let requested = candidate(
                original,
                num(frame, "dx"),
                num(frame, "dy"),
                kind,
                &scene.surface,
                scene.constraints.get(id).expect("constraint"),
            )
            .expect("a candidate rectangle");
            let aligned = aligned_gesture(
                &scene.source,
                id,
                requested,
                &scene.surface,
                &scene.constraints,
                kind,
                &held,
                Budget::default(),
            );
            results.push(object([
                ("requested", bounds_json(requested)),
                ("result", result_json(&aligned.result)),
                ("locks", locks_json(&aligned.locks)),
                ("guides", guides_json(&aligned.guides)),
            ]));
            held = if aligned.result.status == Status::Valid {
                aligned.locks.clone()
            } else {
                AlignmentLocks::default()
            };
            frames += 1;
        }
        golden.record(script, Json::Array(results));
    }
    golden.finish();
    assert!(
        scripts.len() >= 40 && frames >= 150,
        "{} scripts, {frames} frames",
        scripts.len()
    );
}
