//! Edit history (`cases/history.json`): one long script of records, undos, redos and gestures
//! over the samples' start, and the signatures of recorded documents.

use crate::common::json::Json;
use geppio_core::workbench::{
    EditHistory, FormatSignature, SessionDraft, format_signature, parse_workbench, samples,
    snapshot_json,
};

use crate::common::model::{recorded_digest, registry};
use crate::common::{Cases, EXACT, flag, get, num, object, text, with_some};

/// A format signature as the recorded results write it: its JSON text.
fn signature_text(signature: &FormatSignature) -> String {
    serde_json::to_string(signature).expect("a signature serializes")
}

fn with_x(draft: &SessionDraft, id: &str, x: f64) -> SessionDraft {
    let mut next = draft.clone();
    next.snapshot
        .placements
        .iter_mut()
        .find(|p| p.id == id)
        .expect("placement")
        .x = x;
    next
}

#[test]
fn history_matches() {
    let cases = Cases::load("history");
    let mut golden = cases.golden("start", EXACT);
    for case in cases.section("start") {
        golden.record(&case, snapshot_json(&samples::start()).into());
    }
    golden.finish();

    let mut golden = cases.golden("history", EXACT);
    let mut steps = 0;
    for case in cases.section("history") {
        let mut history = EditHistory::new();
        let mut current = SessionDraft::new(samples::start());
        let mut observed = Vec::new();
        for step in get(&case, "steps").as_array().expect("steps") {
            let mut returned = Json::Null;
            match text(step, "op") {
                "record" => {
                    let after = with_x(&current, text(step, "id"), num(step, "x"));
                    history.record(&current, &after);
                    current = after;
                }
                "record-same" => history.record(&current, &current.clone()),
                "gesture-set" => current = with_x(&current, text(step, "id"), num(step, "x")),
                op @ ("undo" | "redo" | "abort") => {
                    let r = match op {
                        "undo" => history.undo(&current),
                        "redo" => history.redo(&current),
                        _ => history.abort(),
                    };
                    returned = r.is_some().into();
                    if let Some(r) = r {
                        current = r;
                    }
                }
                "begin" => history.begin(&current),
                "finish" => history.finish(&current),
                "clear" => history.clear(),
                other => panic!("unknown step {other}"),
            }
            let xs = current
                .snapshot
                .placements
                .iter()
                .map(|p| p.x.into())
                .collect();
            let signature = signature_text(&format_signature(&current.snapshot, &current.slots));
            let state = object([
                ("returned", returned),
                ("canUndo", history.can_undo().into()),
                ("canRedo", history.can_redo().into()),
                ("active", history.active().into()),
                ("xs", Json::Array(xs)),
                ("digest", recorded_digest(&signature).into()),
            ]);
            // A step marked `signature` records the full signature; every step its digest.
            let full = flag(step, "signature").then(|| Json::from(signature));
            observed.push(with_some(state, "signature", full));
            steps += 1;
        }
        assert_eq!(history.undo_len(), 0);
        golden.record(&case, Json::Array(observed));
    }
    golden.finish();
    assert!(steps >= 590);

    let mut golden = cases.golden("signatures", EXACT);
    for case in cases.section("signatures") {
        let snapshot = match case.get("document").and_then(Json::as_str) {
            Some(raw) => {
                parse_workbench(raw, &registry(text(&case, "registry"))).expect("document")
            }
            None => samples::start(),
        };
        golden.record(
            &case,
            signature_text(&format_signature(&snapshot, &[])).into(),
        );
    }
    golden.finish();
}
