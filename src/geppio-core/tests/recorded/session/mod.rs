//! Edit session (`cases/session.json`): scripts of edit operations over a stored document,
//! with the session's state, messages, drafts and stored bytes after every step; and the
//! session rules that need no recorded result ([`edit`]).

mod edit;

use geppio_core::json::Json;
use geppio_core::layout::PerRegion;
use geppio_core::workbench::{
    EditSession, MemoryStore, PointerFrame, Preview, SessionSurfaces, snapshot_json,
};

use crate::common::model::{
    gesture, guides_json, locks_json, placements_json, recorded_digest, region, session_surfaces,
    size, widgets,
};
use crate::common::{Cases, GEOMETRY, count, get, num, object, pt_text, text, with_some};

fn preview_json(preview: &Preview) -> Json {
    object([
        ("status", preview.status.as_str().into()),
        (
            "reason",
            preview.reason.map_or(Json::Null, |r| r.as_str().into()),
        ),
        ("placements", placements_json(&preview.placements)),
        ("guides", guides_json(&preview.guides)),
        ("locks", locks_json(&preview.locks)),
        (
            "zones",
            Json::Array(
                preview
                    .drop_zones
                    .iter()
                    .map(|r| r.as_str().into())
                    .collect(),
            ),
        ),
        ("states", count(preview.states)),
        ("probes", count(preview.probes)),
    ])
}

/// Runs one step; its result is a success flag, the drop zones of a pickup or the preview of
/// a frame (`null` when refused), or `null` for steps that answer nothing.
fn step(
    session: &mut EditSession,
    store: &mut MemoryStore,
    surfaces: &mut SessionSurfaces,
    step: &Json,
) -> Json {
    match text(step, "op") {
        "begin" => session.begin(surfaces).is_ok().into(),
        "pickup" => session
            .pickup(text(step, "id"), gesture(get(step, "kind")), surfaces)
            .map_or(Json::Null, |zones| {
                Json::Array(zones.iter().map(|r| r.as_str().into()).collect())
            }),
        "frame" => {
            let frame = PointerFrame {
                dx: num(step, "dx"),
                dy: num(step, "dy"),
                over_origin: get(step, "over").as_bool().expect("over"),
            };
            session
                .preview(frame, surfaces)
                .map_or(Json::Null, |preview| preview_json(&preview))
        }
        "commit" => session.commit_gesture().is_ok().into(),
        "cancelGesture" => session.cancel_gesture().is_ok().into(),
        "drop" => {
            let at = (num(step, "x"), num(step, "y"));
            let region = region(get(step, "region"));
            session.drop_into(region, at, surfaces).is_ok().into()
        }
        "undo" => session.undo().into(),
        "redo" => session.redo().into(),
        "add" => {
            let at = step.get("x").map(|_| (num(step, "x"), num(step, "y")));
            let region = region(get(step, "region"));
            session
                .add_widget(text(step, "typeId"), region, at, surfaces, &[])
                .is_ok()
                .into()
        }
        "save" => session.save(surfaces, store).is_ok().into(),
        "conclude" => session.conclude(surfaces, store).is_ok().into(),
        "cancel" => {
            session.cancel();
            Json::Null
        }
        "external" => {
            let raw = store.raw.take().unwrap_or_default();
            store.raw = Some(raw + " ");
            Json::Null
        }
        "surfaces" => {
            *surfaces = SessionSurfaces {
                sizes: PerRegion {
                    main: size(get(step, "main")),
                    sidebar: size(get(step, "sidebar")),
                    bottom: size(get(step, "bottom")),
                },
                expanded: get(step, "expanded").as_bool().expect("expanded"),
            };
            Json::Null
        }
        other => panic!("unknown op {other}"),
    }
}

/// The steps after which the full draft is recorded: those that end an intention.
const DRAFT_AFTER: [&str; 5] = ["commit", "drop", "save", "conclude", "cancel"];
/// The steps after which the stored bytes are recorded.
const STORED_AFTER: [&str; 2] = ["save", "conclude"];

/// The session after a step: flags, message, the digests of the drafts and the stored bytes,
/// and the full draft and bytes after the steps that change them for good.
fn state_json(op: &str, result: Json, session: &EditSession, store: &MemoryStore) -> Json {
    let draft = snapshot_json(session.draft());
    let raw = store.raw.clone();
    let value = object([
        ("result", result),
        ("editing", session.editing().into()),
        ("recovery", session.recovery().into()),
        ("canUndo", session.can_undo().into()),
        ("canRedo", session.can_redo().into()),
        ("gesture", session.gesture_active().into()),
        ("pending", session.has_pending().into()),
        ("message", pt_text(session.message()).into()),
        ("draftDigest", recorded_digest(&draft).into()),
        (
            "storedDigest",
            recorded_digest(raw.as_deref().unwrap_or_default()).into(),
        ),
        (
            "committed",
            recorded_digest(&snapshot_json(session.committed())).into(),
        ),
        (
            "checkpoint",
            recorded_digest(&snapshot_json(session.checkpoint())).into(),
        ),
    ]);
    let draft = DRAFT_AFTER.contains(&op).then(|| draft.into());
    let stored = STORED_AFTER
        .contains(&op)
        .then(|| raw.map_or(Json::Null, Json::from));
    with_some(with_some(value, "draft", draft), "stored", stored)
}

#[test]
fn session_scripts_match() {
    let cases = Cases::load("session");
    let scripts = cases.section("scripts");
    let mut golden = cases.golden("scripts", GEOMETRY);
    let mut steps = 0;
    for script in &scripts {
        let stored = script.get("stored").and_then(Json::as_str);
        let mut store = MemoryStore {
            raw: stored.map(str::to_owned),
        };
        let demo = get(script, "demo").as_bool().expect("demo");
        let mut session = EditSession::open(widgets(text(script, "registry"), demo), stored);
        let start = object([
            ("message", pt_text(session.message()).into()),
            ("draft", snapshot_json(session.draft()).into()),
            ("recovery", session.recovery().into()),
        ]);
        let mut surfaces = session_surfaces(get(script, "surfaces"));
        let mut observed = Vec::new();
        for s in get(script, "steps").as_array().expect("steps") {
            let result = step(&mut session, &mut store, &mut surfaces, s);
            observed.push(state_json(text(s, "op"), result, &session, &store));
            steps += 1;
        }
        golden.record(
            script,
            object([("start", start), ("steps", Json::Array(observed))]),
        );
    }
    golden.finish();
    assert!(scripts.len() >= 4 && steps >= 80, "{steps} steps");
}
