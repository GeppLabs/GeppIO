//! Presentations (`cases/presentations.json`): presentation changes, the arrangement of
//! docked and overlay panels around the Normal area, and the return to Normal. Arrangement
//! rectangles compare within 1e-6.

use geppio_core::json::Json;
use geppio_core::layout::Size;
use geppio_core::workbench::presentations::{
    Edge, Presentation, PresentationPatch, arrange_presentations, change_presentation,
    return_to_normal,
};
use geppio_core::workbench::{
    MemoryStore, parse_workbench, samples, serialize_workbench, snapshot_constraints,
};

use crate::common::model::{bounds_json, test_surfaces};
use crate::common::{Cases, EXACT, Rules, get, num, object, pt_text, text};

/// Arrangement rectangles and edge reservations within 1e-6.
const ARRANGEMENT: Rules = Rules {
    approx: &[
        "x", "y", "width", "height", "top", "bottom", "left", "right",
    ],
    tolerance: 1e-6,
    ..EXACT
};

fn patch(v: &Json) -> PresentationPatch {
    let object = |key: &str| v.get(key).and_then(Json::as_object).cloned();
    PresentationPatch {
        presentation: v
            .get("presentation")
            .and_then(Json::as_str)
            .and_then(Presentation::parse),
        open: v.get("open").and_then(Json::as_bool),
        anchor: v.get("anchor").map(|a| a.as_str().and_then(Edge::parse)),
        preferred: object("preferred"),
        position: object("position"),
    }
}

#[test]
fn presentation_cases_match() {
    let registry = samples::registry(&[]);
    let cases = Cases::load("presentations");
    let mut golden = cases.golden("cases", EXACT);
    let mut counts = (0, 0, 0);
    for case in cases.section("cases") {
        let raw = text(cases.named("documents", text(&case, "document")), "raw");
        let source =
            parse_workbench(raw, &registry).unwrap_or_else(|e| panic!("{}: {e}", case.label()));
        let serialized = |next| serialize_workbench(&next, &registry).expect("serialized");
        match text(&case, "kind") {
            "change" => {
                counts.0 += 1;
                let result = change_presentation(
                    &source,
                    &patch(get(&case, "patch")),
                    &registry,
                    text(&case, "id"),
                );
                let (document, error) = match result {
                    Ok(next) => (serialized(next).into(), Json::Null),
                    Err(error) => (Json::Null, error.message().into()),
                };
                golden.record(&case, object([("document", document), ("error", error)]));
            }
            "arrange" => {
                counts.1 += 1;
                let size = get(&case, "size");
                let layout = arrange_presentations(
                    &source,
                    Size::new(num(size, "width"), num(size, "height")),
                    &snapshot_constraints(&source, &registry),
                    get(&case, "expanded").as_bool().expect("expanded"),
                    num(&case, "scrollbar"),
                    true,
                );
                let r = layout.reservations;
                let panels = layout
                    .panels
                    .iter()
                    .map(|(id, p)| {
                        object([
                            ("id", id.as_str().into()),
                            ("expanded", bounds_json(p.expanded)),
                            ("collapsed", bounds_json(p.collapsed)),
                            ("shown", p.shown.into()),
                            ("adapted", p.adapted.into()),
                        ])
                    })
                    .collect();
                let result = object([
                    ("normal", bounds_json(layout.normal)),
                    (
                        "reservations",
                        object([
                            ("top", r.top.into()),
                            ("bottom", r.bottom.into()),
                            ("left", r.left.into()),
                            ("right", r.right.into()),
                        ]),
                    ),
                    ("adapted", layout.adapted.into()),
                    ("feasible", layout.feasible.into()),
                    ("panels", Json::Array(panels)),
                ]);
                golden.record_with(&case, result, ARRANGEMENT);
            }
            "normal" => {
                counts.2 += 1;
                let size = get(&case, "size");
                let result = return_to_normal(
                    &source,
                    text(&case, "id"),
                    Size::new(num(size, "width"), num(size, "height")),
                    &registry,
                    false,
                    0.0,
                );
                let (document, error) = match result {
                    Ok(next) => (
                        next.map_or(Json::Null, |n| serialized(n).into()),
                        Json::Null,
                    ),
                    Err(error) => (Json::Null, error.message().into()),
                };
                golden.record(&case, object([("document", document), ("error", error)]));
            }
            other => panic!("{}: unknown kind {other}", case.label()),
        }
    }
    golden.finish();
    assert_eq!(counts, (12, 70, 5));
}

#[test]
fn presentations_pairs_and_swaps_follow_the_transaction() {
    use geppio_core::layout::{Axis, Region, Size};
    use geppio_core::workbench::commands::{ResizePair, resize_pair};
    use geppio_core::workbench::presentations::{PresentationPatch, presentation_for};
    use geppio_core::workbench::{
        Edge, EditSession, Presentation, SessionError, model::active_placements, samples,
    };
    let surfaces = test_surfaces();
    let main = Some((Size::new(927.0, 494.0), false, 0.0));
    let docked = PresentationPatch {
        presentation: Some(Presentation::Docked),
        anchor: Some(Some(Edge::Bottom)),
        ..Default::default()
    };
    // A mode change needs Edit; inside it, it is one undoable intention.
    let mut store = MemoryStore::default();
    let mut session = EditSession::open(samples::widgets(&[]), None);
    assert!(matches!(
        session.present("properties", &docked, main, &mut store),
        Err(SessionError::NotEditing)
    ));
    session.begin(&surfaces).unwrap();
    session
        .present("properties", &docked, main, &mut store)
        .unwrap();
    let state = presentation_for(session.draft(), "properties", session.registry()).unwrap();
    assert_eq!(
        (state.presentation, state.anchor),
        (Presentation::Docked, Some(Edge::Bottom))
    );
    assert!(session.can_undo());
    assert!(session.undo());
    let state = presentation_for(session.draft(), "properties", session.registry()).unwrap();
    assert_eq!(state.presentation, Presentation::Normal);
    // An occupied edge is refused with the recorded message.
    session
        .present("properties", &docked, main, &mut store)
        .unwrap();
    assert!(
        session
            .present("summary", &docked, main, &mut store)
            .is_err()
    );
    assert_eq!(
        pt_text(session.message()),
        "Apresentação incompatível ou borda ocupada. Dados anteriores preservados."
    );
    session.conclude(&surfaces, &mut store).unwrap();
    assert!(!session.editing());
    // Outside Edit the edge and the free position belong to Edit.
    let saved = store.raw.clone();
    let move_edge = PresentationPatch {
        anchor: Some(Some(Edge::Top)),
        ..Default::default()
    };
    assert!(matches!(
        session.present("properties", &move_edge, main, &mut store),
        Err(SessionError::NotEditing)
    ));
    assert_eq!(store.raw, saved);
    // Outside Edit the open state is saved at once.
    let close = PresentationPatch {
        open: Some(false),
        ..Default::default()
    };
    session
        .present("properties", &close, main, &mut store)
        .unwrap();
    assert_eq!(pt_text(session.message()), "Apresentação salva.");
    assert_ne!(store.raw, saved);
    assert!(
        !presentation_for(session.draft(), "properties", session.registry())
            .unwrap()
            .open
    );

    // Pairs: two frames of one region 10px apart.
    let mut store = MemoryStore::default();
    let mut session = EditSession::open(samples::widgets(&[]), None);
    let view = session.view(&surfaces).0;
    let visible = active_placements(&view, true);
    let (first, second) = visible
        .iter()
        .flat_map(|a| visible.iter().map(move |b| (a, b)))
        .find(|(a, b)| {
            a.id != b.id
                && a.region == b.region
                && a.region != Region::Sidebar
                && (b.x - a.x - a.width - 10.0).abs() < 0.1
                && a.y < b.y + b.height
                && b.y < a.y + a.height
        })
        .map(|(a, b)| (a.id.clone(), b.id.clone()))
        .expect("the initial workbench has a side-by-side pair");
    let intent = |delta: f64| ResizePair {
        first: first.clone(),
        second: second.clone(),
        axis: Axis::X,
        delta,
    };
    // Outside Edit a drag previews and a cancelled drag writes nothing.
    assert!(session.begin_pair());
    assert!(!session.begin_pair());
    let preview = resize_pair(session.draft(), session.registry(), &intent(-20.0)).unwrap();
    session.pair_preview(preview);
    assert_ne!(session.shown(), session.draft());
    session.end_pair(true, &intent(-20.0), &mut store).unwrap();
    assert_eq!(session.shown(), session.draft());
    assert!(store.raw.is_none());
    // A zero travel saves nothing; an accepted travel is saved.
    assert!(session.commit_pair(&intent(0.0), &mut store).is_err());
    assert!(session.begin_pair());
    session.end_pair(false, &intent(-20.0), &mut store).unwrap();
    assert_eq!(pt_text(session.message()), "Redimensionamento salvo.");
    assert!(store.raw.is_some());
    // A drag that outlives a mode change neither leaks its preview nor saves.
    assert!(session.begin_pair());
    let preview = resize_pair(session.draft(), session.registry(), &intent(-30.0)).unwrap();
    session.pair_preview(preview);
    session.begin(&surfaces).unwrap();
    assert_eq!(session.shown(), session.draft());
    let saved = store.raw.clone();
    session.pair_preview(resize_pair(session.draft(), session.registry(), &intent(-30.0)).unwrap());
    session.end_pair(false, &intent(-30.0), &mut store).unwrap();
    assert_eq!(store.raw, saved);
    assert!(!session.can_undo());
    // Inside Edit a drag is one undoable intention and a key step is another.
    let before = session.draft().clone();
    assert!(session.begin_pair());
    let view = session.view(&surfaces).0;
    session.pair_preview(resize_pair(&view, session.registry(), &intent(-20.0)).unwrap());
    session.end_pair(false, &intent(-20.0), &mut store).unwrap();
    assert!(session.can_undo());
    session
        .step_pair(&surfaces, &intent(15.0), &mut store)
        .unwrap();
    assert!(session.undo());
    assert!(session.undo());
    assert_eq!(session.draft().placements, before.placements);
    // A cancelled drag in Edit leaves no step; keys and swaps wait for the drag.
    assert!(session.begin_pair());
    assert!(matches!(
        session.step_pair(&surfaces, &intent(15.0), &mut store),
        Err(SessionError::GestureActive)
    ));
    let view = session.view(&surfaces).0;
    session.pair_preview(resize_pair(&view, session.registry(), &intent(-20.0)).unwrap());
    session.end_pair(true, &intent(-20.0), &mut store).unwrap();
    assert_eq!(session.draft().placements, before.placements);
    assert!(!session.can_undo());

    // Swap: one intention in Edit; an impossible swap keeps the draft.
    let view = session.view(&surfaces).0;
    session.swap(&surfaces, &first, &second).unwrap();
    let a = |s: &EditSession, id: &str| {
        s.draft()
            .placements
            .iter()
            .find(|p| p.id == id)
            .map(|p| (p.x, p.y))
    };
    assert_eq!(
        a(&session, &first).map(|p| p.0),
        view.placements.iter().find(|p| p.id == second).map(|p| p.x)
    );
    assert!(session.undo());
    assert!(session.swap(&surfaces, &first, "missing").is_err());
    assert_eq!(
        pt_text(session.message()),
        "Troca incompatível ou sem espaço."
    );
    session.cancel();
    assert!(matches!(
        session.swap(&surfaces, &first, &second),
        Err(SessionError::NotEditing)
    ));
}
