//! Compositions (`cases/compositions.json`): presets, applying, capturing, ordering and
//! filling compositions, portable recipes and their dependencies, and library scripts over
//! an edit draft. Snapshots and composition records are JSON texts compared as values.

use geppio_core::freeform::CodecError;
use geppio_core::json::{self, Json};
use geppio_core::layout::Region;
use geppio_core::workbench::chrome::ChromePatchEntry;
use geppio_core::workbench::compositions::{
    ApplyMode, SlotIntention, apply_composition, apply_to_draft, capture_composition,
    capture_current_composition, composition_order, composition_scene, composition_slots,
    favorite_composition, fill_reservation, reorder_composition, system_compositions,
};
use geppio_core::workbench::portable::{parse_portable_text, serialize_portable_layout};
use geppio_core::workbench::portable_compositions::{
    export_portable_composition, import_portable_composition, portable_dependencies,
    resolve_portable_widgets,
};
use geppio_core::workbench::session::project_view;
use geppio_core::workbench::{
    ChromePatch, Composition, CompositionMode, MemoryStore, Registry, SessionDraft, SessionSlot,
    WorkbenchSnapshot, initial_workbench, parse_workbench, samples, snapshot_json,
};
use geppio_i18n::Locale;

use crate::common::model::{
    placements_json, regions, registry, rejection_text, session_surfaces, size, size_json, surface,
};
use crate::common::{
    Case, Cases, EXACT, GEOMETRY, Golden, Rules, array, flag, get, nullable, num, object, optional,
    pt, pt_arg, pt_text, strings, text, with_some,
};

/// The result is a snapshot or a composition record, as JSON text.
const RECORD: Rules = EXACT.with_json_texts(&[""]);

/// The JSON text of one composition record, as the snapshot writer writes it.
fn composition_json(composition: Composition) -> String {
    let mut holder = initial_workbench();
    holder.organization.compositions = vec![composition];
    let parsed = json::parse(&snapshot_json(&holder)).expect("snapshot JSON");
    get(get(&parsed, "organization"), "compositions")
        .as_array()
        .and_then(|list| list.first())
        .expect("one composition")
        .stringify()
}

/// The JSON text of a list of compositions.
fn compositions_json(list: Vec<Composition>) -> String {
    let mut holder = initial_workbench();
    holder.organization.compositions = list;
    let parsed = json::parse(&snapshot_json(&holder)).expect("snapshot JSON");
    get(get(&parsed, "organization"), "compositions").stringify()
}

fn snapshot_or_null(next: Option<WorkbenchSnapshot>) -> Json {
    next.map_or(Json::Null, |next| snapshot_json(&next).into())
}

/// The presets with the samples (`demo`) or the product's.
fn presets(demo: bool) -> Vec<Composition> {
    if demo {
        samples::presets()
    } else {
        system_compositions()
    }
}
fn lookup(source: &WorkbenchSnapshot, id: &str, demo: bool) -> Composition {
    presets(demo)
        .into_iter()
        .chain(source.organization.compositions.iter().cloned())
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("composition {id}"))
}
fn mode(v: &Json) -> ApplyMode {
    match v.as_str().expect("mode") {
        "format" => ApplyMode::Format,
        "widgets" => ApplyMode::Widgets,
        other => panic!("mode {other}"),
    }
}
fn session_slot(v: &Json) -> SessionSlot {
    SessionSlot {
        id: text(v, "id").to_owned(),
        region: crate::common::model::region(get(v, "region")),
        x: num(v, "x"),
        y: num(v, "y"),
        width: num(v, "width"),
        height: num(v, "height"),
        sidebar_bar: optional(v, "sidebarBar").map(str::to_owned),
        reference: size(get(v, "reference")),
    }
}
fn slots(v: &Json) -> Vec<SessionSlot> {
    v.as_array()
        .expect("slots")
        .iter()
        .map(session_slot)
        .collect()
}
fn slots_json(slots: &[SessionSlot]) -> Json {
    Json::Array(
        slots
            .iter()
            .map(|s| {
                object([
                    ("id", s.id.as_str().into()),
                    ("region", s.region.as_str().into()),
                    ("x", s.x.into()),
                    ("y", s.y.into()),
                    ("width", s.width.into()),
                    ("height", s.height.into()),
                    ("sidebarBar", nullable(s.sidebar_bar.as_deref())),
                    ("reference", size_json(s.reference)),
                ])
            })
            .collect(),
    )
}
fn entry(v: Option<&Json>) -> Option<ChromePatchEntry> {
    v.map(|e| ChromePatchEntry {
        size: e.get("size").and_then(Json::as_f64),
        visible: e.get("visible").and_then(Json::as_bool),
    })
}
fn chrome(v: &Json) -> Option<ChromePatch> {
    (*v != Json::Null).then(|| ChromePatch {
        sidebar: entry(v.get("sidebar")),
        bottom: entry(v.get("bottom")),
    })
}
/// `{ ok, value }` or `{ ok: false, error }` of a call that may refuse.
fn outcome(result: Result<String, CodecError>) -> Json {
    match result {
        Ok(value) => object([("ok", true.into()), ("value", value.into())]),
        Err(error) => object([
            ("ok", false.into()),
            ("error", rejection_text(&error).into()),
        ]),
    }
}
/// One state of a library script's draft.
fn draft_json(draft: &SessionDraft) -> Json {
    let source = draft.format_source.as_ref().map_or(Json::Null, |source| {
        let mut reference = geppio_core::json::JsonObject::new();
        for region in Region::ALL {
            reference.insert(region.as_str(), size_json(*source.reference.get(region)));
        }
        object([
            ("placements", placements_json(&source.placements)),
            ("reference", Json::Object(reference)),
        ])
        .stringify()
        .into()
    });
    object([
        ("snapshot", snapshot_json(&draft.snapshot).into()),
        ("slots", slots_json(&draft.slots)),
        ("formatId", nullable(draft.format_id.as_deref())),
        (
            "formatMode",
            nullable(draft.format_mode.map(|m| m.as_str())),
        ),
        ("formatSource", source),
    ])
}

struct Loaded {
    registry: Registry,
    source: WorkbenchSnapshot,
}

fn load(cases: &Cases, case: &Json) -> Loaded {
    let document = cases.named("documents", text(case, "document"));
    let registry = registry(text(document, "registry"));
    let source = parse_workbench(text(document, "raw"), &registry).expect("document");
    Loaded { registry, source }
}

fn dependencies_json(cases: &Cases, case: &Json) -> Json {
    let Loaded { registry, source } = load(cases, case);
    let recipe = parse_portable_text(text(case, "text")).expect("recipe");
    let record = import_portable_composition(&source, &recipe, "Importada", "composition:imported")
        .expect("imported record");
    let disabled = strings(get(case, "disabled"));
    let list = portable_dependencies(&source, &registry, &record, &disabled);
    Json::Array(
        list.iter()
            .map(|d| {
                let candidates = d
                    .candidates
                    .iter()
                    .map(|c| {
                        object([
                            ("id", c.id.as_str().into()),
                            ("label", pt_text(&c.label).into()),
                        ])
                    })
                    .collect();
                let value = object([
                    ("key", d.key.as_str().into()),
                    ("label", pt_arg(&d.label).into()),
                    ("candidates", Json::Array(candidates)),
                ]);
                with_some(value, "reason", d.reason.map(|r| pt(r).into()))
            })
            .collect(),
    )
}

fn resolve_json(cases: &Cases, case: &Json) -> Json {
    let Loaded { registry, source } = load(cases, case);
    let recipe = parse_portable_text(text(case, "text")).expect("recipe");
    let record = import_portable_composition(&source, &recipe, "Importada", "composition:imported")
        .expect("imported record");
    let choices: Vec<(String, String)> = get(case, "choices")
        .as_object()
        .expect("choices")
        .iter()
        .map(|(k, v)| (k.to_owned(), v.as_str().expect("choice").to_owned()))
        .collect();
    let mut counter = 0;
    let mut group_id = || {
        counter += 1;
        format!("group:00000000-0000-4000-8000-{counter:012}")
    };
    let disabled = strings(get(case, "disabled"));
    resolve_portable_widgets(
        &source,
        &registry,
        &record,
        &disabled,
        &choices,
        &mut group_id,
    )
    .map_or(Json::Null, |c| composition_json(c).into())
}

fn capture_json(cases: &Cases, case: &Json) -> Json {
    let Loaded { source, .. } = load(cases, case);
    let scopes = regions(get(case, "scopes"));
    let session = slots(get(case, "slots"));
    let made = match get(case, "current") {
        Json::Bool(sidebar) => capture_current_composition(
            &source,
            "composition:captured",
            "Capturada",
            &scopes,
            *sidebar,
            &session,
        ),
        _ => capture_composition(
            &source,
            "composition:captured",
            "Capturada",
            CompositionMode::parse(text(case, "mode")).expect("mode"),
            &scopes,
            chrome(get(case, "chrome")),
            &session,
        ),
    };
    composition_json(made).into()
}

fn fill_json(cases: &Cases, case: &Json) -> Json {
    let Loaded { registry, source } = load(cases, case);
    let intention = get(case, "intention");
    let intention = match text(intention, "kind") {
        "catalog" => SlotIntention::Catalog(text(intention, "typeId").to_owned()),
        _ => SlotIntention::Move {
            view_id: text(intention, "viewId").to_owned(),
            source_bar: text(intention, "sourceBar").to_owned(),
        },
    };
    fill_reservation(
        &source,
        &registry,
        &slots(get(case, "slots")),
        text(case, "id"),
        &surface(get(case, "surface")),
        &intention,
        &strings(get(case, "disabled")),
    )
    .map_or(Json::Null, |(next, remaining)| {
        let ids = remaining.iter().map(|s| s.id.as_str().into()).collect();
        object([
            ("snapshot", snapshot_json(&next).into()),
            ("slots", Json::Array(ids)),
        ])
    })
}

fn library_json(cases: &Cases, case: &Json) -> Json {
    let Loaded { registry, source } = load(cases, case);
    let surfaces = session_surfaces(get(case, "surfaces"));
    let demo = flag(case, "demo");
    let mut draft = SessionDraft::new(source);
    let mut observed = Vec::new();
    for step in array(case, "steps") {
        let (view, _) = project_view(&draft.snapshot, &registry, &surfaces);
        let result = if text(step, "op") == "apply" {
            let item = lookup(&draft.snapshot, text(step, "composition"), demo);
            apply_to_draft(&draft, &view, &registry, &item, mode(get(step, "mode"))).map_err(pt)
        } else {
            let index = num(step, "slot") as usize;
            draft
                .slots
                .get(index)
                .and_then(|slot| {
                    fill_reservation(
                        &view,
                        &registry,
                        &draft.slots,
                        &slot.id,
                        &surfaces.surface(slot.region),
                        &SlotIntention::Catalog(text(step, "typeId").to_owned()),
                        &[],
                    )
                })
                .map(|(snapshot, slots)| SessionDraft {
                    snapshot,
                    slots,
                    ..draft.clone()
                })
                .ok_or("Espaço indisponível.")
        };
        match result {
            Ok(next) => {
                observed.push(draft_json(&next));
                draft = next;
            }
            Err(error) => observed.push(object([("error", error.into())])),
        }
    }
    Json::Array(observed)
}

/// The result of one case and the rules it is compared with.
fn run(cases: &Cases, case: &Case) -> (Json, Rules) {
    match text(case, "kind") {
        "system" => {
            // The presets' names are message ids named at display time; the recorded
            // results hold their pt-BR names.
            let presets = presets(flag(case, "demo"))
                .into_iter()
                .map(|mut preset| {
                    preset.name = geppio_core::workbench::names::composition_name(&preset)
                        .render(Locale::PtBr);
                    preset
                })
                .collect();
            (compositions_json(presets).into(), RECORD)
        }
        "apply" => {
            let Loaded { registry, source } = load(cases, case);
            let item = lookup(&source, text(case, "composition"), flag(case, "demo"));
            let before = snapshot_json(&source);
            let next = apply_composition(&source, &registry, &item, mode(get(case, "mode")));
            assert_eq!(
                snapshot_json(&source),
                before,
                "{}: source mutated",
                case.label()
            );
            (snapshot_or_null(next), RECORD)
        }
        "scene" => {
            let Loaded { registry, source } = load(cases, case);
            let item = lookup(&source, text(case, "composition"), true);
            let displayed = apply_composition(&source, &registry, &item, mode(get(case, "mode")))
                .expect("the composition applies");
            let next = composition_scene(&source, &displayed, &regions(get(case, "scopes")));
            (snapshot_json(&next).into(), RECORD)
        }
        "favorite" => {
            let Loaded { source, .. } = load(cases, case);
            let next = favorite_composition(
                &source,
                text(case, "id"),
                flag(case, "favorite"),
                flag(case, "makeDefault"),
                optional(case, "replace"),
            );
            (snapshot_or_null(next), RECORD)
        }
        "order" => {
            let Loaded { source, .. } = load(cases, case);
            let order = composition_order(&source, flag(case, "favorites"));
            (
                Json::Array(order.into_iter().map(Json::from).collect()),
                EXACT,
            )
        }
        "reorder" => {
            let Loaded { source, .. } = load(cases, case);
            let next = reorder_composition(
                &source,
                text(case, "id"),
                optional(case, "before"),
                flag(case, "favorites"),
            );
            (snapshot_or_null(next), RECORD)
        }
        "slots" => {
            let Loaded { source, .. } = load(cases, case);
            let item = lookup(&source, text(case, "composition"), true);
            (slots_json(&composition_slots(&item, &source)), GEOMETRY)
        }
        "capture" => (capture_json(cases, case), RECORD),
        "fill" => (fill_json(cases, case), EXACT.with_json_texts(&["snapshot"])),
        "text" => {
            let actual =
                parse_portable_text(text(case, "text")).map(|r| serialize_portable_layout(&r));
            (outcome(actual), EXACT)
        }
        "export" => {
            let Loaded { registry, source } = load(cases, case);
            let saved = lookup(&source, text(case, "composition"), true);
            let actual = export_portable_composition(&saved, &registry)
                .map(|r| serialize_portable_layout(&r));
            (outcome(actual), EXACT)
        }
        "import" => {
            let Loaded { source, .. } = load(cases, case);
            let recipe = parse_portable_text(text(case, "text")).expect("recipe");
            let actual = import_portable_composition(
                &source,
                &recipe,
                text(case, "requested"),
                "composition:imported",
            )
            .map(composition_json);
            (outcome(actual), EXACT.with_json_texts(&["value"]))
        }
        "dependencies" => (dependencies_json(cases, case), EXACT),
        "resolve" => (resolve_json(cases, case), RECORD),
        "library" => (
            library_json(cases, case),
            GEOMETRY
                .with_json_texts(&["snapshot"])
                .with_approx_texts(&["formatSource"]),
        ),
        other => panic!("unknown case kind {other}"),
    }
}

#[test]
fn compositions_match() {
    let cases = Cases::load("compositions");
    let section = cases.section("cases");
    let mut golden: Golden = cases.golden("cases", EXACT);
    let mut results = 0;
    for case in &section {
        let (result, rules) = run(&cases, case);
        results += match &result {
            Json::Null => 0,
            Json::Array(steps) if text(case, "kind") == "library" => {
                steps.iter().filter(|s| s.get("error").is_none()).count()
            }
            Json::Object(o) if o.get("ok") == Some(&Json::Bool(false)) => 0,
            _ => 1,
        };
        golden.record_with(case, result, rules);
    }
    golden.finish();
    assert!(
        section.len() >= 110 && results >= 100,
        "{} cases, {results} results",
        section.len()
    );
}

#[test]
fn composition_library_runs_inside_the_edit_session() {
    use geppio_core::layout::{PerRegion, Region, Size};
    use geppio_core::workbench::compositions::{SlotIntention, capture_current_composition};
    use geppio_core::workbench::portable::parse_portable_text;
    use geppio_core::workbench::portable_compositions::import_portable_composition;
    use geppio_core::workbench::{ApplyMode, EditSession, SessionSurfaces, samples};
    let surfaces = SessionSurfaces {
        sizes: PerRegion {
            main: Size::new(1567.0, 774.0),
            sidebar: Size::new(253.0, 950.0),
            bottom: Size::new(1543.0, 147.0),
        },
        expanded: false,
    };
    let mut store = MemoryStore::default();
    let mut session = EditSession::open(samples::widgets(&[]), None);
    let focus = session.composition("system:focus").unwrap();
    assert!(
        session
            .apply_composition(&focus, ApplyMode::Format, &surfaces)
            .is_err(),
        "the library acts only inside Edit"
    );
    session.begin(&surfaces).unwrap();
    session
        .apply_composition(&focus, ApplyMode::Format, &surfaces)
        .unwrap();
    assert_eq!(session.format_id(), Some("system:focus"));
    assert_eq!(session.format_mode(), Some(ApplyMode::Format));
    assert!(session.has_pending() && session.can_undo());
    // The same format again empties Main into two reserved slots and holds its widgets.
    session
        .apply_composition(&focus, ApplyMode::Format, &surfaces)
        .unwrap();
    assert_eq!(session.slots().len(), 2);
    assert!(session.format_source().is_some());
    assert!(
        !session
            .draft()
            .placements
            .iter()
            .any(|p| p.region == Region::Main)
    );
    let slot = session.slots()[0].id.clone();
    let editor = SlotIntention::Catalog("host:file-editor".into());
    assert!(session.slot_accepts(&slot, &editor, &surfaces, &[]));
    session
        .fill_slot(&slot, &editor, None, &surfaces, &[])
        .unwrap();
    assert_eq!(
        pt_text(session.message()),
        "Espaço preenchido. Salve ou cancele."
    );
    assert_eq!(session.slots().len(), 1);
    assert!(session.undo());
    assert_eq!(session.slots().len(), 2);
    assert!(session.redo());
    assert_eq!(session.slots().len(), 1);
    // Save keeps the slots and the applied format; nothing is pending afterwards.
    session.save(&surfaces, &mut store).unwrap();
    assert_eq!(session.slots().len(), 1);
    assert_eq!(session.format_id(), Some("system:focus"));
    assert!(!session.has_pending() && !session.pending_import_checkpoint());
    // "Salvar atual" saves at once and is one undoable intention.
    let (view, _) = session.view(&surfaces);
    let record = capture_current_composition(
        &view,
        "composition:mine",
        "Minha",
        &[Region::Main, Region::Bottom],
        true,
        session.slots(),
    );
    session.save_composition(record, &mut store).unwrap();
    assert_eq!(pt_text(session.message()), "Composição salva.");
    assert!(
        session
            .stored()
            .is_some_and(|raw| raw.contains("composition:mine"))
    );
    assert!(session.saved_composition("composition:mine").is_some());
    assert!(session.can_undo());
    // A clean checkpoint can import; the record reaches the store, checkpoint and draft.
    let recipe = parse_portable_text(
        r#"{"kind":"geppio-layout","version":1,"name":"Receita","mode":"format","scopes":["main"],"reference":{"main":{"width":1200,"height":700}},"chrome":{},"format":[{"key":"s1","region":"main","x":0,"y":0,"width":590,"height":700}],"views":[],"placements":[],"groups":[]}"#,
    )
    .unwrap();
    assert!(session.can_import_composition());
    let imported =
        import_portable_composition(session.draft(), &recipe, "Minha", "composition:imported")
            .unwrap();
    assert_eq!(imported.name, "Minha (2)");
    let mut favored = session.draft().clone();
    favored
        .organization
        .favorites
        .push("composition:mine".into());
    session.edit_action(favored).unwrap();
    assert!(
        session.pending_import_checkpoint(),
        "library changes need a save first"
    );
    assert!(
        session
            .save_imported_composition(imported.clone(), &mut store)
            .is_err()
    );
    assert!(session.undo());
    assert!(!session.pending_import_checkpoint());
    session
        .save_imported_composition(imported, &mut store)
        .unwrap();
    assert_eq!(pt_text(session.message()), "Composição importada.");
    assert!(
        session
            .stored()
            .is_some_and(|raw| raw.contains("Minha (2)"))
    );
    assert!(
        session
            .checkpoint()
            .organization
            .compositions
            .iter()
            .any(|c| c.id == "composition:imported")
    );
    // A portable record applies its format; its widgets need the resolved candidate.
    let portable = session.composition("composition:imported").unwrap();
    assert!(
        session
            .apply_composition(&portable, ApplyMode::Widgets, &surfaces)
            .is_err()
    );
    // Conclude clears the slots and the applied format.
    session.conclude(&surfaces, &mut store).unwrap();
    assert!(session.slots().is_empty() && session.format_id().is_none());
    assert!(session.format_mode().is_none() && session.format_source().is_none());
    // Cancel restores the checkpoint without the format.
    session.begin(&surfaces).unwrap();
    session
        .apply_composition(&focus, ApplyMode::Format, &surfaces)
        .unwrap();
    session.cancel();
    assert!(session.format_id().is_none() && session.slots().is_empty());
}
