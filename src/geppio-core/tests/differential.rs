//! Differential tests: the fixtures under `tests/fixtures/` are the recorded expected results
//! that the model must reproduce: rectangles within 1e-9, identical statuses, reasons,
//! counters, locks, guides and serialized bytes.
// The whole file is test code; this lets its helpers unwrap and panic like the tests do.
#![cfg(test)]
use geppio_core::json::{self, Json};
use geppio_core::layout::{
    AlignedGesture, AlignmentLocks, Axis, Bounds, Budget, Constraint, Constraints, Gesture,
    PerRegion, Placement, ReflowResult, Region, Size, Surface, aligned_gesture, candidate, reflow,
};
use geppio_i18n::{Locale, Msg, Text, TextArg};

const TOLERANCE: f64 = 1e-9;

fn fixture(name: &str) -> Json {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    json::parse(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn get<'a>(v: &'a Json, key: &str) -> &'a Json {
    v.get(key)
        .unwrap_or_else(|| panic!("missing {key} in {}", short(v)))
}
fn num(v: &Json, key: &str) -> f64 {
    get(v, key)
        .as_f64()
        .unwrap_or_else(|| panic!("{key} is not a number"))
}
fn text<'a>(v: &'a Json, key: &str) -> &'a str {
    get(v, key)
        .as_str()
        .unwrap_or_else(|| panic!("{key} is not a string"))
}
/// A message's pt-BR text: the fixtures record what the pt-BR interface shows.
fn pt(msg: Msg) -> &'static str {
    geppio_i18n::text(Locale::PtBr, msg)
}
/// A text of the model as the pt-BR interface shows it.
fn pt_text(text: &Text) -> String {
    text.render(Locale::PtBr)
}
/// A message or plain value as the pt-BR interface shows it.
fn pt_arg(arg: &TextArg) -> String {
    arg.render(Locale::PtBr)
}
fn array<'a>(v: &'a Json, key: &str) -> &'a [Json] {
    get(v, key)
        .as_array()
        .unwrap_or_else(|| panic!("{key} is not an array"))
}
fn short(v: &Json) -> String {
    let s = v.stringify();
    s.chars().take(200).collect()
}

pub fn size(v: &Json) -> Size {
    Size::new(num(v, "width"), num(v, "height"))
}
pub fn bounds(v: &Json) -> Bounds {
    Bounds::new(num(v, "x"), num(v, "y"), num(v, "width"), num(v, "height"))
}
pub fn region(v: &Json) -> Region {
    Region::parse(v.as_str().expect("region string")).expect("known region")
}
pub fn placement(v: &Json) -> Placement {
    Placement {
        id: text(v, "id").to_owned(),
        region: region(get(v, "region")),
        x: num(v, "x"),
        y: num(v, "y"),
        width: num(v, "width"),
        height: num(v, "height"),
        preferred: size(get(v, "preferred")),
    }
}
pub fn placements(v: &Json) -> Vec<Placement> {
    v.as_array()
        .expect("placements array")
        .iter()
        .map(placement)
        .collect()
}
pub fn surface(v: &Json) -> Surface {
    Surface::new(
        region(get(v, "region")),
        num(v, "width"),
        num(v, "height"),
        get(v, "expanded").as_bool().expect("expanded"),
    )
}
pub fn constraint(v: &Json) -> Constraint {
    let mut region_min = PerRegion::<Option<Size>>::default();
    if let Some(min) = v.get("regionMin").and_then(Json::as_object) {
        for (key, value) in min.iter() {
            *region_min.get_mut(Region::parse(key).expect("region")) = Some(size(value));
        }
    }
    Constraint {
        min: size(get(v, "min")),
        default: size(get(v, "default")),
        max: size(get(v, "max")),
        resize_x: get(v, "resizeX").as_bool().unwrap(),
        resize_y: get(v, "resizeY").as_bool().unwrap(),
        region_min,
        regions: array(v, "regions").iter().map(region).collect(),
    }
}
pub fn constraints(v: &Json) -> Constraints {
    v.as_object()
        .expect("constraints object")
        .iter()
        .map(|(id, c)| (id.to_owned(), constraint(c)))
        .collect()
}
fn gesture(v: &Json) -> Gesture {
    Gesture::parse(v.as_str().unwrap()).expect("known gesture")
}

fn close(context: &str, field: &str, a: f64, b: f64) {
    assert!(
        (a - b).abs() <= TOLERANCE || (a.is_infinite() && a == b),
        "{context}: {field} {a} != expected {b}"
    );
}
pub fn same_bounds(context: &str, actual: Bounds, expected: &Json) {
    let e = bounds(expected);
    close(context, "x", actual.x, e.x);
    close(context, "y", actual.y, e.y);
    close(context, "width", actual.width, e.width);
    close(context, "height", actual.height, e.height);
}
pub fn same_placements(context: &str, actual: &[Placement], expected: &Json) {
    let expected = expected.as_array().expect("placements");
    assert_eq!(actual.len(), expected.len(), "{context}: placement count");
    for (a, e) in actual.iter().zip(expected) {
        let context = format!("{context}/{}", a.id);
        assert_eq!(a.id, text(e, "id"), "{context}: identity order");
        assert_eq!(a.region.as_str(), text(e, "region"), "{context}: region");
        same_bounds(&context, a.bounds(), e);
        close(
            &context,
            "preferred.width",
            a.preferred.width,
            num(get(e, "preferred"), "width"),
        );
        close(
            &context,
            "preferred.height",
            a.preferred.height,
            num(get(e, "preferred"), "height"),
        );
    }
}
fn same_result(context: &str, actual: &ReflowResult, expected: &Json) {
    assert_eq!(
        actual.status.as_str(),
        text(expected, "status"),
        "{context}: status"
    );
    assert_eq!(
        actual.reason.map(|r| r.as_str()),
        expected.get("reason").and_then(Json::as_str),
        "{context}: reason"
    );
    assert_eq!(
        actual.states as f64,
        num(expected, "states"),
        "{context}: states"
    );
    assert_eq!(
        actual.probes as f64,
        num(expected, "probes"),
        "{context}: probes"
    );
    assert_eq!(
        actual.candidates as f64,
        num(expected, "candidates"),
        "{context}: candidates"
    );
    same_placements(context, &actual.placements, get(expected, "placements"));
}
fn locks(v: Option<&Json>) -> AlignmentLocks {
    AlignmentLocks {
        x: v.and_then(|l| l.get("x"))
            .and_then(Json::as_str)
            .map(str::to_owned),
        y: v.and_then(|l| l.get("y"))
            .and_then(Json::as_str)
            .map(str::to_owned),
    }
}
fn same_aligned(context: &str, actual: &AlignedGesture, frame: &Json) {
    same_result(context, &actual.result, get(frame, "result"));
    assert_eq!(actual.locks, locks(frame.get("locks")), "{context}: locks");
    let guides = array(frame, "guides");
    assert_eq!(actual.guides.len(), guides.len(), "{context}: guide count");
    for (g, e) in actual.guides.iter().zip(guides) {
        assert_eq!(
            g.axis,
            Axis::parse(text(e, "axis")).unwrap(),
            "{context}: guide axis"
        );
        assert_eq!(g.peer, text(e, "peer"), "{context}: guide peer");
        assert_eq!(g.kind.as_str(), text(e, "kind"), "{context}: guide kind");
        close(context, "guide.line", g.line, num(e, "line"));
        close(context, "guide.from", g.from, num(e, "from"));
        close(context, "guide.to", g.to, num(e, "to"));
        close(context, "guide.peerLine", g.peer_line, num(e, "peerLine"));
        close(context, "guide.gap", g.gap, num(e, "gap"));
    }
}

struct Scene {
    source: Vec<Placement>,
    surface: Surface,
    constraints: Constraints,
}
fn scenes(data: &Json) -> Vec<(String, Scene)> {
    array(data, "scenes")
        .iter()
        .map(|s| {
            (
                text(s, "name").to_owned(),
                Scene {
                    source: placements(get(s, "source")),
                    surface: surface(get(s, "surface")),
                    constraints: constraints(get(s, "constraints")),
                },
            )
        })
        .collect()
}

#[test]
fn collation_matches_locale_compare() {
    let data = fixture("layout.json");
    let expected: Vec<&str> = array(&data, "collation")
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let mut sorted = expected.clone();
    sorted.reverse();
    sorted.sort_by(|a, b| geppio_core::js::locale_compare(a, b));
    assert_eq!(sorted, expected);
}

#[test]
fn reflow_cases_match() {
    let data = fixture("layout.json");
    let scenes = scenes(&data);
    let cases = array(&data, "reflow");
    for case in cases {
        let name = text(case, "name");
        let scene = &scenes
            .iter()
            .find(|(n, _)| n == text(case, "scene"))
            .unwrap()
            .1;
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
        same_result(name, &result, get(case, "expected"));
    }
    assert!(cases.len() >= 10);
}

#[test]
fn alignment_scripts_match() {
    let data = fixture("layout.json");
    let scenes = scenes(&data);
    let scripts = array(&data, "scripts");
    let mut frames = 0;
    for script in scripts {
        let scene_name = text(script, "scene");
        let scene = &scenes.iter().find(|(n, _)| n == scene_name).unwrap().1;
        let id = text(script, "id");
        let kind = gesture(get(script, "kind"));
        let original = scene.source.iter().find(|p| p.id == id).unwrap();
        let mut held = AlignmentLocks::default();
        for (i, frame) in array(script, "frames").iter().enumerate() {
            let context = format!("{scene_name}/{id}/{}/frame {i}", kind.name());
            let requested = candidate(
                original,
                num(frame, "dx"),
                num(frame, "dy"),
                kind,
                &scene.surface,
                scene.constraints.get(id).unwrap(),
            )
            .unwrap();
            same_bounds(&context, requested, get(frame, "requested"));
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
            same_aligned(&context, &aligned, frame);
            held = if aligned.result.status == geppio_core::layout::Status::Valid {
                aligned.locks.clone()
            } else {
                AlignmentLocks::default()
            };
            frames += 1;
        }
    }
    assert!(
        scripts.len() >= 40 && frames >= 150,
        "{} scripts, {frames} frames",
        scripts.len()
    );
}

#[test]
fn projections_match() {
    use geppio_core::freeform::project_region;
    let data = fixture("projection.json");
    let sources: Vec<(String, PerRegion<Size>, Vec<Placement>, Constraints)> =
        array(&data, "sources")
            .iter()
            .map(|s| {
                let r = get(s, "reference");
                (
                    text(s, "name").to_owned(),
                    PerRegion {
                        main: size(get(r, "main")),
                        sidebar: size(get(r, "sidebar")),
                        bottom: size(get(r, "bottom")),
                    },
                    placements(get(s, "placements")),
                    constraints(get(s, "constraints")),
                )
            })
            .collect();
    let cases = array(&data, "cases");
    for case in cases {
        let name = text(case, "name");
        let (_, reference, source, cs) = sources
            .iter()
            .find(|s| s.0 == text(case, "source"))
            .unwrap();
        let region = region(get(case, "region"));
        let available = size(get(case, "available"));
        let expanded = get(case, "expanded").as_bool().unwrap();
        let projection = project_region(source, reference, region, available, expanded, cs);
        let expected = get(case, "expected");
        assert_eq!(
            projection.feasible,
            get(expected, "feasible").as_bool().unwrap(),
            "{name}: feasible"
        );
        same_placements(name, &projection.placements, get(expected, "placements"));
        close(
            name,
            "world.width",
            projection.world.width,
            num(get(expected, "world"), "width"),
        );
        close(
            name,
            "world.height",
            projection.world.height,
            num(get(expected, "world"), "height"),
        );
        if let Some(back) = case.get("back").filter(|b| **b != Json::Null) {
            let mut moved = *reference;
            *moved.get_mut(region) = available;
            // The projected placements are passed as the whole source.
            let returned = project_region(
                &projection.placements,
                &moved,
                region,
                *reference.get(region),
                expanded,
                cs,
            );
            let context = format!("{name}/back");
            assert_eq!(
                returned.feasible,
                get(back, "feasible").as_bool().unwrap(),
                "{context}: feasible"
            );
            same_placements(&context, &returned.placements, get(back, "placements"));
        }
    }
    assert!(cases.len() >= 20);
}

// ---------------------------------------------------------------- workbench

use geppio_core::freeform::CodecError;
use geppio_core::workbench::{
    EditHistory, InstalledPlugin, PluginWidget, Positions, Registry, ResizePair, SessionDraft,
    UserBar, WorkbenchSnapshot, add_widget, configure_bar, delete_bar, fit_targets,
    format_signature, initial_workbench, move_view, parse_workbench, remove_presence, reorder_bar,
    resize_pair, serialize_workbench, snapshot_json, swap_views, update_bar, widget_registry,
};

fn plugins() -> Vec<InstalledPlugin> {
    let data = fixture("registry.json");
    array(&data, "plugins")
        .iter()
        .map(|p| {
            let widgets = |key: &str| {
                array(p, key)
                    .iter()
                    .map(|w| PluginWidget {
                        id: text(w, "id").to_owned(),
                        title: text(w, "title").to_owned(),
                    })
                    .collect()
            };
            InstalledPlugin {
                id: text(p, "id").to_owned(),
                name: text(p, "name").to_owned(),
                api_version: num(p, "apiVersion") as u32,
                widgets: widgets("widgets"),
                recovery_widgets: widgets("recoveryWidgets"),
            }
        })
        .collect()
}

fn registry(name: &str) -> Registry {
    let all = plugins();
    match name {
        "demo" => widget_registry(&[], true),
        "production" => widget_registry(&[], false),
        "plugins" => widget_registry(&all, true),
        "plugins-production" => widget_registry(&all, false),
        other => panic!("unknown registry {other}"),
    }
}

fn flag(v: &Json, key: &str) -> bool {
    v.get(key).and_then(Json::as_bool).unwrap_or(false)
}
fn optional<'a>(v: &'a Json, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Json::as_str)
}

#[test]
fn registries_match() {
    let data = fixture("registry.json");
    for entry in array(&data, "registries") {
        let name = text(entry, "name");
        let rust = registry(name);
        let types = array(entry, "types");
        assert_eq!(rust.types().len(), types.len(), "{name}: type count");
        for (t, e) in rust.types().iter().zip(types) {
            let context = format!("{name}/{}", t.id);
            assert_eq!(t.id, text(e, "id"), "{context}: order");
            assert_eq!(t.owner, text(e, "owner"), "{context}: owner");
            assert_eq!(pt_arg(&t.title), text(e, "title"), "{context}: title");
            assert_eq!(pt(t.category), text(e, "category"), "{context}: category");
            assert_eq!(
                pt_arg(&t.description),
                text(e, "description"),
                "{context}: description"
            );
            assert_eq!(text(e, "appearance"), "card", "{context}: appearance");
            assert_eq!(
                text(e, "presence"),
                match t.presence {
                    geppio_core::workbench::Presence::SingleView => "single-view",
                    geppio_core::workbench::Presence::MultipleAreas => "multiple-areas",
                },
                "{context}: presence"
            );
            assert_eq!(
                t.constraint,
                constraint(get(e, "constraint")),
                "{context}: constraint"
            );
            assert_eq!(
                t.fixture.as_deref(),
                optional(e, "fixture"),
                "{context}: fixture"
            );
            assert_eq!(
                t.widget_id.as_deref(),
                optional(e, "widgetId"),
                "{context}: widgetId"
            );
            assert_eq!(
                t.plugin_id.as_deref(),
                optional(e, "pluginId"),
                "{context}: pluginId"
            );
            assert_eq!(t.retired, flag(e, "retired"), "{context}: retired");
            assert_eq!(t.missing, flag(e, "missing"), "{context}: missing");
            assert_eq!(
                t.preserve_normal_geometry,
                flag(e, "preserveNormalGeometry"),
                "{context}"
            );
            assert_eq!(t.maximize, flag(e, "maximize"), "{context}: maximize");
            assert_eq!(t.tab_host, flag(e, "tabHost"), "{context}: tabHost");
            assert_eq!(t.tab_member, flag(e, "tabMember"), "{context}: tabMember");
            let presentations: Option<Vec<&str>> = e.get("presentations").map(|p| {
                array(p, "main")
                    .iter()
                    .map(|v| v.as_str().unwrap())
                    .collect()
            });
            assert_eq!(
                t.presentations
                    .as_ref()
                    .map(|p| p.iter().map(|p| p.as_str()).collect::<Vec<_>>()),
                presentations,
                "{context}: presentations"
            );
        }
    }
    for item in array(&data, "initial") {
        let name = text(item, "name");
        let rust = match name {
            "demo" => initial_workbench(true),
            "production" => initial_workbench(false),
            "adopted-default" => {
                geppio_core::workbench::adopt_layout(&geppio_core::freeform::default_freeform())
            }
            other => panic!("unknown initial {other}"),
        };
        if name == "adopted-default" {
            // Known representational difference: the recorded default freeform literal
            // writes placement keys as {id,x,y,width,height,region,preferred}; the model always
            // writes the canonical {id,region,x,y,width,height,preferred}. Values are identical.
            assert_eq!(
                canonical(&json::parse(&snapshot_json(&rust)).unwrap()),
                canonical(&json::parse(text(item, "snapshot")).unwrap()),
                "initial {name}"
            );
            assert_ne!(
                snapshot_json(&rust),
                text(item, "snapshot"),
                "divergence still documented"
            );
        } else {
            assert_eq!(
                snapshot_json(&rust),
                text(item, "snapshot"),
                "initial {name}"
            );
        }
    }
}

/// The value with every object's keys sorted (order-insensitive comparison).
fn canonical(v: &Json) -> String {
    match v {
        Json::Object(o) => {
            let mut keys: Vec<&str> = o.keys().collect();
            keys.sort_unstable();
            let parts: Vec<String> = keys
                .iter()
                .map(|k| format!("{}:{}", json::quote(k), canonical(o.get(k).unwrap())))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Json::Array(items) => {
            format!(
                "[{}]",
                items.iter().map(canonical).collect::<Vec<_>>().join(",")
            )
        }
        other => other.stringify(),
    }
}

fn check_rejection(context: &str, actual: &CodecError, expected: &Json) {
    match text(expected, "errorName") {
        "SyntaxError" => assert!(
            matches!(actual, CodecError::Syntax(_)),
            "{context}: expected a syntax error, got {actual}"
        ),
        "Error" => assert_eq!(
            rejection_text(actual),
            text(expected, "error"),
            "{context}: rejection message"
        ),
        // The recorded call failed: only the outcome is contractual.
        _ => {}
    }
}

#[test]
fn codec_cases_match() {
    let data = fixture("codec.json");
    let cases = array(&data, "cases");
    let (mut accepted, mut rejected) = (0, 0);
    for case in cases {
        let name = text(case, "name");
        let registry = registry(text(case, "registry"));
        let expected = get(case, "expected");
        let parsed = parse_workbench(text(case, "raw"), &registry);
        if !get(expected, "ok").as_bool().unwrap() {
            let error = parsed.expect_err(name);
            check_rejection(name, &error, expected);
            rejected += 1;
            continue;
        }
        let parsed = parsed.unwrap_or_else(|e| panic!("{name}: rejected with {e}"));
        assert_eq!(
            snapshot_json(&parsed),
            text(expected, "snapshot"),
            "{name}: parsed snapshot"
        );
        match (
            serialize_workbench(&parsed, &registry),
            get(expected, "serialized"),
        ) {
            (Ok(raw), Json::String(expected_raw)) => {
                assert_eq!(&raw, expected_raw, "{name}: serialized bytes");
                let reparsed = parse_workbench(&raw, &registry).unwrap();
                assert_eq!(
                    snapshot_json(&reparsed),
                    text(expected, "reparsed"),
                    "{name}: round trip"
                );
            }
            (Err(e), Json::Null) => {
                assert_eq!(e.message(), text(expected, "serializeError"), "{name}")
            }
            (actual, _) => panic!("{name}: serialize outcome {actual:?}"),
        }
        accepted += 1;
    }
    assert!(
        accepted >= 20 && rejected >= 60,
        "{accepted} accepted, {rejected} rejected"
    );
}

fn at(v: &Json, key: &str) -> Option<(f64, f64)> {
    v.get(key)
        .filter(|a| **a != Json::Null)
        .map(|a| (num(a, "x"), num(a, "y")))
}
fn slot(v: &Json) -> Option<Size> {
    v.get("slot").filter(|a| **a != Json::Null).map(size)
}

fn run_command(
    command: &Json,
    source: &WorkbenchSnapshot,
    registry: &Registry,
) -> Option<WorkbenchSnapshot> {
    match text(command, "kind") {
        "add" => {
            let disabled: Vec<String> = array(command, "disabled")
                .iter()
                .map(|v| v.as_str().unwrap().to_owned())
                .collect();
            add_widget(
                source,
                registry,
                text(command, "typeId"),
                &surface(get(command, "surface")),
                at(command, "at"),
                &disabled,
                slot(command),
            )
        }
        "move" => move_view(
            source,
            registry,
            text(command, "id"),
            &surface(get(command, "surface")),
            at(command, "at"),
            command.get("sourceBar").and_then(Json::as_str),
            slot(command),
            &[],
        ),
        "swap" => swap_views(source, registry, text(command, "a"), text(command, "b")),
        "remove" => Some(remove_presence(source, text(command, "id"), Some(registry))),
        "resizePair" => resize_pair(
            source,
            registry,
            &ResizePair {
                first: text(command, "first").to_owned(),
                second: text(command, "second").to_owned(),
                axis: Axis::parse(text(command, "axis")).unwrap(),
                delta: num(command, "delta"),
            },
        ),
        "fit" => {
            let r = get(command, "reference");
            let reference = PerRegion {
                main: size(get(r, "main")),
                sidebar: size(get(r, "sidebar")),
                bottom: size(get(r, "bottom")),
            };
            let scopes: Vec<Region> = array(command, "scopes").iter().map(region).collect();
            fit_targets(
                source,
                registry,
                &placements(get(command, "targets")),
                &reference,
                &scopes,
            )
        }
        "updateBar" => update_bar(source, &user_bar(get(command, "bar"))),
        "configureBar" => {
            let disabled: Vec<String> = array(command, "disabled")
                .iter()
                .map(|v| v.as_str().unwrap().to_owned())
                .collect();
            configure_bar(
                source,
                registry,
                &user_bar(get(command, "bar")),
                &surface(get(command, "surface")),
                &disabled,
            )
        }
        "deleteBar" => delete_bar(source, text(command, "id")),
        "reorderBar" => reorder_bar(source, text(command, "id"), num(command, "offset") as i64),
        other => panic!("unknown command {other}"),
    }
}

fn user_bar(v: &Json) -> UserBar {
    let mut positions = Positions::new();
    for (k, y) in get(v, "positions").as_object().unwrap().iter() {
        positions.set(k, y.as_f64().unwrap());
    }
    UserBar {
        id: text(v, "id").to_owned(),
        name: text(v, "name").to_owned(),
        user_named: flag(v, "userNamed"),
        icon: text(v, "icon").to_owned(),
        archived: flag(v, "archived"),
        members: array(v, "members")
            .iter()
            .map(|m| m.as_str().unwrap().to_owned())
            .collect(),
        positions,
    }
}

#[test]
fn commands_match() {
    let data = fixture("commands.json");
    let documents = array(&data, "documents");
    let cases = array(&data, "cases");
    let mut results = 0;
    for case in cases {
        let name = text(case, "name");
        let document = documents
            .iter()
            .find(|d| text(d, "name") == text(case, "document"))
            .unwrap();
        let registry = registry(text(document, "registry"));
        let source = parse_workbench(text(document, "raw"), &registry).unwrap();
        let before = snapshot_json(&source);
        let result = run_command(get(case, "command"), &source, &registry);
        assert_eq!(snapshot_json(&source), before, "{name}: source mutated");
        match (result, get(case, "expected")) {
            (Some(next), Json::String(expected)) => {
                assert_eq!(&snapshot_json(&next), expected, "{name}: result snapshot");
                results += 1;
            }
            (None, Json::Null) => {}
            (actual, _) => panic!(
                "{name}: outcome differs (rust {})",
                actual.map_or("null".into(), |s| snapshot_json(&s))
            ),
        }
    }
    assert!(
        cases.len() >= 40 && results >= 30,
        "{} cases, {results} results",
        cases.len()
    );
}

/// The digest of a workbench serialization as the fixtures recorded it: before the default
/// bar stored the id of its name (`bars.default_tools`), it stored the pt-BR name.
fn recorded_digest(serialized: &str) -> String {
    fnv1a(&serialized.replace("bars.default_tools", "Ferramentas"))
}

/// The diagnostic of a rejection, or the pt-BR text of a refusal the user reads.
fn rejection_text(error: &CodecError) -> String {
    error
        .notice()
        .map_or_else(|| error.message().to_owned(), |msg| pt(msg).to_owned())
}

fn fnv1a(text: &str) -> String {
    let mut hash: u32 = 0x811c9dc5;
    for unit in text.encode_utf16() {
        hash ^= u32::from(unit);
        hash = hash.wrapping_mul(0x01000193);
    }
    format!("{hash:08x}")
}

#[test]
fn history_matches() {
    let data = fixture("history.json");
    let start = initial_workbench(true);
    assert_eq!(snapshot_json(&start), text(&data, "start"));
    let mut history = EditHistory::new();
    let mut current = SessionDraft::new(start);
    let set = |draft: &SessionDraft, id: &str, x: f64| {
        let mut next = draft.clone();
        next.snapshot
            .placements
            .iter_mut()
            .find(|p| p.id == id)
            .unwrap()
            .x = x;
        next
    };
    let observations = array(&data, "observations");
    for (index, o) in observations.iter().enumerate() {
        let step = get(o, "step");
        let mut returned = None;
        match text(step, "op") {
            "record" => {
                let after = set(&current, text(step, "id"), num(step, "x"));
                history.record(&current, &after);
                current = after;
            }
            "record-same" => history.record(&current, &current.clone()),
            "gesture-set" => current = set(&current, text(step, "id"), num(step, "x")),
            "undo" | "redo" | "abort" => {
                let r = match text(step, "op") {
                    "undo" => history.undo(&current),
                    "redo" => history.redo(&current),
                    _ => history.abort(),
                };
                returned = Some(r.is_some());
                if let Some(r) = r {
                    current = r;
                }
            }
            "begin" => history.begin(&current),
            "finish" => history.finish(&current),
            "clear" => history.clear(),
            other => panic!("unknown step {other}"),
        }
        let context = format!("step {index} ({})", text(step, "op"));
        assert_eq!(
            returned,
            get(o, "returned").as_bool(),
            "{context}: returned"
        );
        assert_eq!(history.can_undo(), flag(o, "canUndo"), "{context}: canUndo");
        assert_eq!(history.can_redo(), flag(o, "canRedo"), "{context}: canRedo");
        assert_eq!(history.active(), flag(o, "active"), "{context}: active");
        let xs: Vec<f64> = array(o, "xs").iter().map(|v| v.as_f64().unwrap()).collect();
        let actual: Vec<f64> = current.snapshot.placements.iter().map(|p| p.x).collect();
        assert_eq!(actual, xs, "{context}: xs");
        let signature = format_signature(&current.snapshot, &current.slots);
        assert_eq!(
            recorded_digest(&signature),
            text(o, "digest"),
            "{context}: digest"
        );
        if let Some(expected) = o.get("signature").and_then(Json::as_str) {
            assert_eq!(signature, expected, "{context}: signature");
        }
    }
    assert!(observations.len() >= 590);
    assert_eq!(history.undo_len(), 0);
    for item in array(&data, "signatures") {
        let snapshot = match item.get("document").and_then(Json::as_str) {
            Some(raw) => parse_workbench(raw, &registry(text(item, "registry"))).unwrap(),
            None => initial_workbench(true),
        };
        assert_eq!(
            format_signature(&snapshot, &[]),
            text(item, "signature"),
            "{}",
            text(item, "name")
        );
    }
}

// ---------------------------------------------------------------- edit session

use geppio_core::workbench::{EditSession, MemoryStore, PointerFrame, Preview, SessionSurfaces};

fn session_surfaces(v: &Json) -> SessionSurfaces {
    let sizes = get(v, "sizes");
    SessionSurfaces {
        sizes: PerRegion {
            main: size(get(sizes, "main")),
            sidebar: size(get(sizes, "sidebar")),
            bottom: size(get(sizes, "bottom")),
        },
        expanded: get(v, "expanded").as_bool().unwrap(),
    }
}

fn same_preview(context: &str, preview: &Preview, expected: &Json) {
    assert_eq!(
        preview.status.as_str(),
        text(expected, "status"),
        "{context}: status"
    );
    assert_eq!(
        preview.reason.map(|r| r.as_str()),
        expected.get("reason").and_then(Json::as_str),
        "{context}: reason"
    );
    assert_eq!(
        preview.states as f64,
        num(expected, "states"),
        "{context}: states"
    );
    assert_eq!(
        preview.probes as f64,
        num(expected, "probes"),
        "{context}: probes"
    );
    same_placements(context, &preview.placements, get(expected, "placements"));
    assert_eq!(
        preview.locks,
        locks(expected.get("locks")),
        "{context}: locks"
    );
    let zones: Vec<&str> = array(expected, "zones")
        .iter()
        .map(|z| z.as_str().unwrap())
        .collect();
    assert_eq!(
        preview
            .drop_zones
            .iter()
            .map(|r| r.as_str())
            .collect::<Vec<_>>(),
        zones,
        "{context}: drop zones"
    );
    let guides = array(expected, "guides");
    assert_eq!(preview.guides.len(), guides.len(), "{context}: guide count");
    for (g, e) in preview.guides.iter().zip(guides) {
        assert_eq!(g.peer, text(e, "peer"), "{context}: guide peer");
        close(context, "guide.line", g.line, num(e, "line"));
        close(context, "guide.from", g.from, num(e, "from"));
        close(context, "guide.to", g.to, num(e, "to"));
    }
}

#[test]
fn session_scripts_match() {
    let data = fixture("session.json");
    let scripts = array(&data, "scripts");
    let mut steps = 0;
    for script in scripts {
        let name = text(script, "name");
        let registry = registry(text(script, "registry"));
        let stored = script.get("stored").and_then(Json::as_str);
        let mut store = MemoryStore {
            raw: stored.map(str::to_owned),
        };
        let mut session =
            EditSession::open(registry, stored, get(script, "demo").as_bool().unwrap());
        let start = get(script, "start");
        assert_eq!(
            crate::pt_text(session.message()),
            text(start, "message"),
            "{name}: open message"
        );
        assert_eq!(
            snapshot_json(session.draft()),
            text(start, "draft"),
            "{name}: open draft"
        );
        assert_eq!(
            session.recovery(),
            flag(start, "recovery"),
            "{name}: recovery"
        );
        let mut surfaces = session_surfaces(get(script, "surfaces"));
        for o in array(script, "observations") {
            let step = get(o, "step");
            let op = text(step, "op");
            let context = format!("{name}/{} {op}", num(o, "index"));
            let expected = get(o, "result");
            match op {
                "begin" => assert_eq!(
                    Json::Bool(session.begin(&surfaces).is_ok()),
                    *expected,
                    "{context}"
                ),
                "pickup" => {
                    let kind = gesture(get(step, "kind"));
                    match (session.pickup(text(step, "id"), kind, &surfaces), expected) {
                        (Ok(zones), Json::Array(e)) => assert_eq!(
                            zones.iter().map(|r| r.as_str()).collect::<Vec<_>>(),
                            e.iter().map(|z| z.as_str().unwrap()).collect::<Vec<_>>(),
                            "{context}: zones"
                        ),
                        (Err(_), Json::Null) => {}
                        (actual, _) => panic!("{context}: pickup outcome {actual:?}"),
                    }
                }
                "frame" => {
                    let frame = PointerFrame {
                        dx: num(step, "dx"),
                        dy: num(step, "dy"),
                        over_origin: get(step, "over").as_bool().unwrap(),
                    };
                    match (session.preview(frame, &surfaces), expected) {
                        (Ok(preview), Json::Object(_)) => {
                            same_preview(&context, &preview, expected)
                        }
                        (Err(_), Json::Null) => {}
                        (actual, _) => panic!("{context}: frame outcome {actual:?}"),
                    }
                }
                "commit" => assert_eq!(
                    Json::Bool(session.commit_gesture().is_ok()),
                    *expected,
                    "{context}"
                ),
                "cancelGesture" => {
                    assert_eq!(
                        Json::Bool(session.cancel_gesture().is_ok()),
                        *expected,
                        "{context}"
                    )
                }
                "drop" => {
                    let region = region(get(step, "region"));
                    let at = (num(step, "x"), num(step, "y"));
                    assert_eq!(
                        Json::Bool(session.drop_into(region, at, &surfaces).is_ok()),
                        *expected,
                        "{context}"
                    );
                }
                "undo" => assert_eq!(Json::Bool(session.undo()), *expected, "{context}"),
                "redo" => assert_eq!(Json::Bool(session.redo()), *expected, "{context}"),
                "add" => {
                    let at = step.get("x").map(|_| (num(step, "x"), num(step, "y")));
                    let added = session.add_widget(
                        text(step, "typeId"),
                        region(get(step, "region")),
                        at,
                        &surfaces,
                        &[],
                    );
                    assert_eq!(Json::Bool(added.is_ok()), *expected, "{context}");
                }
                "save" => assert_eq!(
                    Json::Bool(session.save(&surfaces, &mut store).is_ok()),
                    *expected,
                    "{context}"
                ),
                "conclude" => {
                    assert_eq!(
                        Json::Bool(session.conclude(&surfaces, &mut store).is_ok()),
                        *expected,
                        "{context}"
                    )
                }
                "cancel" => session.cancel(),
                "external" => {
                    let raw = store.raw.take().unwrap_or_default();
                    store.raw = Some(raw + " ");
                }
                "surfaces" => {
                    surfaces = SessionSurfaces {
                        sizes: PerRegion {
                            main: size(get(step, "main")),
                            sidebar: size(get(step, "sidebar")),
                            bottom: size(get(step, "bottom")),
                        },
                        expanded: get(step, "expanded").as_bool().unwrap(),
                    }
                }
                other => panic!("unknown op {other}"),
            }
            assert_eq!(session.editing(), flag(o, "editing"), "{context}: editing");
            assert_eq!(
                session.recovery(),
                flag(o, "recovery"),
                "{context}: recovery"
            );
            assert_eq!(session.can_undo(), flag(o, "canUndo"), "{context}: canUndo");
            assert_eq!(session.can_redo(), flag(o, "canRedo"), "{context}: canRedo");
            assert_eq!(
                session.gesture_active(),
                flag(o, "gesture"),
                "{context}: gesture"
            );
            assert_eq!(
                session.has_pending(),
                flag(o, "pending"),
                "{context}: pending"
            );
            assert_eq!(
                crate::pt_text(session.message()),
                text(o, "message"),
                "{context}: message"
            );
            let draft = snapshot_json(session.draft());
            if let Some(expected) = o.get("draft").and_then(Json::as_str) {
                assert_eq!(draft, expected, "{context}: draft");
            }
            assert_eq!(
                recorded_digest(&draft),
                text(o, "draftDigest"),
                "{context}: draft digest"
            );
            assert_eq!(
                recorded_digest(&snapshot_json(session.committed())),
                text(o, "committed"),
                "{context}: committed"
            );
            assert_eq!(
                recorded_digest(&snapshot_json(session.checkpoint())),
                text(o, "checkpoint"),
                "{context}: checkpoint"
            );
            let raw = store.raw.clone().unwrap_or_default();
            if let Some(expected) = o.get("stored").and_then(Json::as_str) {
                assert_eq!(raw, expected, "{context}: stored bytes");
            }
            assert_eq!(
                recorded_digest(&raw),
                text(o, "storedDigest"),
                "{context}: stored digest"
            );
            steps += 1;
        }
    }
    assert!(scripts.len() >= 4 && steps >= 80, "{steps} steps");
}

#[test]
fn remove_view_is_one_undoable_intention() {
    use geppio_core::layout::{PerRegion, Size};
    use geppio_core::workbench::{EditSession, SessionSurfaces, widget_registry};
    let mut session = EditSession::open(widget_registry(&[], true), None, true);
    let surfaces = SessionSurfaces {
        sizes: PerRegion {
            main: Size::new(927.0, 494.0),
            sidebar: Size::new(253.0, 661.0),
            bottom: Size::new(903.0, 147.0),
        },
        expanded: false,
    };
    assert!(
        session.remove_view("summary").is_err(),
        "needs an edit session"
    );
    session.begin(&surfaces).unwrap();
    let id = session.draft().placements[0].id.clone();
    let count = session.draft().placements.len();
    session.remove_view(&id).unwrap();
    assert_eq!(session.draft().placements.len(), count - 1);
    assert!(session.can_undo());
    assert!(session.undo());
    assert_eq!(session.draft().placements.len(), count);
    assert!(session.remove_view("missing").is_err());
}

#[test]
fn catalog_moves_and_drags_are_whole_intentions() {
    use geppio_core::layout::Region;
    use geppio_core::workbench::{EditSession, widget_registry};
    let surfaces = test_surfaces();
    let mut session = EditSession::open(widget_registry(&[], true), None, true);
    // The move mode needs Edit.
    let first = session.draft().placements[0].id.clone();
    assert!(
        session
            .transfer_view(&first, Region::Main, None, &surfaces)
            .is_err()
    );
    assert_eq!(
        crate::pt_text(session.message()),
        "Região sem espaço disponível. Reabra ou amplie a região antes de transferir."
    );
    session.begin(&surfaces).unwrap();
    // Every refusal names the region; an accepted move is one undoable intention.
    let mut accepted = 0;
    for p in session.draft().placements.clone() {
        for region in Region::ALL.into_iter().filter(|r| *r != p.region) {
            let mut trial = session.clone();
            let label = geppio_core::freeform::region_label(region);
            match trial.transfer_view(&p.id, region, None, &surfaces) {
                Ok(()) => {
                    accepted += 1;
                    assert_eq!(
                        crate::pt_text(trial.message()),
                        format!(
                            "Widget transferido para {} na prévia. Salve ou cancele.",
                            pt(label)
                        )
                    );
                    assert_eq!(trial.draft().placement(&p.id).unwrap().region, region);
                    assert!(trial.undo());
                    assert_eq!(trial.draft().placement(&p.id).unwrap().region, p.region);
                }
                Err(_) => assert!(
                    crate::pt_text(trial.message())
                        .starts_with(&format!("Transferência para {}", pt(label)))
                        || crate::pt_text(trial.message()).starts_with("Região sem espaço"),
                    "{}",
                    crate::pt_text(trial.message())
                ),
            }
        }
    }
    assert!(accepted > 0, "some demo widget can move to another region");
    // A catalog drag opens one history gesture: an accepted drop is one intention, a
    // refused one restores the draft.
    let registry = session.registry().clone();
    let (type_id, region) = registry
        .types()
        .iter()
        .flat_map(|t| Region::ALL.map(|r| (t.id.clone(), r)))
        .find(|(t, r)| {
            session
                .clone()
                .add_widget(t, *r, None, &surfaces, &[])
                .is_ok()
        })
        .expect("a widget that fits");
    let before = session.draft().clone();
    let undo_before = session.can_undo();
    session.begin_catalog_drag();
    session
        .add_widget(&type_id, region, None, &surfaces, &[])
        .unwrap();
    session.finish_catalog_drag(false);
    assert_eq!(session.draft(), &before);
    assert_eq!(session.can_undo(), undo_before);
    session.begin_catalog_drag();
    session
        .add_widget(&type_id, region, None, &surfaces, &[])
        .unwrap();
    session.finish_catalog_drag(true);
    assert_ne!(session.draft(), &before);
    assert!(session.undo());
    assert_eq!(session.draft(), &before);
    // Hovering a bar switches only during a drag, and only to another active bar.
    let active = session.draft().organization.active_bar.clone();
    assert!(!session.hover_bar("bar:missing"));
    session.begin_catalog_drag();
    assert!(!session.hover_bar(&active));
    assert!(!session.hover_bar("bar:missing"));
    session.finish_catalog_drag(false);
}

#[test]
fn unreadable_store_opens_in_recovery_and_never_edits() {
    use geppio_core::layout::{PerRegion, Size};
    use geppio_core::workbench::{EditSession, SessionError, SessionSurfaces, widget_registry};
    let surfaces = SessionSurfaces {
        sizes: PerRegion {
            main: Size::new(927.0, 494.0),
            sidebar: Size::new(253.0, 661.0),
            bottom: Size::new(903.0, 147.0),
        },
        expanded: false,
    };
    let mut session = EditSession::open_unreadable(widget_registry(&[], true), true);
    assert!(session.recovery());
    assert_eq!(session.stored(), None);
    assert!(matches!(
        session.begin(&surfaces),
        Err(SessionError::Recovery)
    ));
    session.cancel();
    assert!(session.recovery(), "cancel keeps recovery");
    assert!(matches!(
        session.begin(&surfaces),
        Err(SessionError::Recovery)
    ));
}

#[test]
fn more_placements_than_widgets_are_rejected_before_seed_parsing() {
    use geppio_core::workbench::{
        initial_workbench, parse_workbench, serialize_workbench, widget_registry,
    };
    let registry = widget_registry(&[], true);
    let raw = serialize_workbench(&initial_workbench(true), &registry).unwrap();
    assert!(parse_workbench(&raw, &registry).is_ok());
    let root = json::parse(&raw).unwrap();
    let root = root.as_object().unwrap();
    let layout = root.get("layout").and_then(Json::as_object).unwrap();
    let first = layout.get("placements").and_then(Json::as_array).unwrap()[0].clone();
    let layout = layout
        .clone()
        .with("placements", Json::Array(vec![first; 17]));
    let hostile = Json::Object(root.clone().with("layout", Json::Object(layout))).stringify();
    assert!(parse_workbench(&hostile, &registry).is_err());
}

fn test_surfaces() -> geppio_core::workbench::SessionSurfaces {
    use geppio_core::layout::{PerRegion, Size};
    geppio_core::workbench::SessionSurfaces {
        sizes: PerRegion {
            main: Size::new(927.0, 494.0),
            sidebar: Size::new(253.0, 661.0),
            bottom: Size::new(903.0, 147.0),
        },
        expanded: false,
    }
}

#[test]
fn bars_commit_outside_edit_and_record_inside_it() {
    use geppio_core::workbench::{EditSession, HOME, UserBar, update_bar, widget_registry};
    let mut store = MemoryStore::default();
    let mut session = EditSession::open(widget_registry(&[], true), None, true);
    let surfaces = test_surfaces();
    // Create a bar from the form: saved at once, active, persisted.
    let bar = UserBar {
        id: "bar:test".into(),
        name: "Foco".into(),
        user_named: true,
        icon: "widgets".into(),
        archived: false,
        members: Vec::new(),
        positions: Default::default(),
    };
    session.save_bar(&bar, &surfaces, &[], &mut store).unwrap();
    assert_eq!(crate::pt_text(session.message()), "Barra salva.");
    assert!(session.stored().is_some_and(|raw| raw.contains("bar:test")));
    // Activate Home again outside Edit: a committed organization change.
    let mut next = session.draft().clone();
    next.organization.active_bar = HOME.into();
    session.commit_organization(next, &mut store).unwrap();
    assert_eq!(crate::pt_text(session.message()), "Preferência salva.");
    assert_eq!(session.committed().organization.active_bar, HOME);
    // Inside Edit the form applies to the draft as one undoable intention (`App.saveBar`):
    // nothing is stored until Save, undo removes it and redo brings it back.
    session.begin(&surfaces).unwrap();
    let stored = session.stored().map(str::to_owned);
    let fresh = UserBar {
        id: "bar:edit".into(),
        name: "Em edição".into(),
        ..bar.clone()
    };
    session
        .save_bar(&fresh, &surfaces, &[], &mut store)
        .unwrap();
    let has = |s: &EditSession| {
        s.draft()
            .organization
            .bars
            .iter()
            .any(|b| b.id == "bar:edit")
    };
    assert!(has(&session));
    assert_eq!(session.draft().organization.active_bar, "bar:edit");
    assert_eq!(session.stored().map(str::to_owned), stored);
    assert!(session.undo());
    assert!(!has(&session));
    assert!(session.redo());
    assert!(has(&session));
    session.save(&surfaces, &mut store).unwrap();
    assert!(session.stored().is_some_and(|raw| raw.contains("bar:edit")));
    let archived = update_bar(
        session.draft(),
        &UserBar {
            archived: true,
            ..bar.clone()
        },
    )
    .unwrap();
    session.commit_organization(archived, &mut store).unwrap();
    assert!(session.can_undo());
    assert!(session.undo());
    assert!(
        !session
            .draft()
            .organization
            .bars
            .iter()
            .any(|b| b.id == "bar:test" && b.archived)
    );
}

#[test]
fn recovery_blocks_bars_until_a_settings_preview_is_saved() {
    use geppio_core::workbench::{EditSession, SessionError, WorkbenchStore, widget_registry};
    let mut store = MemoryStore::default();
    let mut session = EditSession::open(widget_registry(&[], true), Some("{not json"), true);
    assert!(session.recovery());
    let mut next = session.draft().clone();
    next.organization.active_bar = "missing".into();
    assert!(matches!(
        session.commit_organization(next, &mut store),
        Err(SessionError::Recovery)
    ));
    // "Prévia da composição inicial" opens Edit without touching the stored bytes…
    session.reset_preview(true);
    assert!(session.editing() && session.recovery());
    assert_eq!(session.stored(), Some("{not json"));
    // …Cancel keeps recovery, and Save adopts the preview and leaves it.
    session.cancel();
    assert!(session.recovery());
    session.reset_preview(true);
    let surfaces = test_surfaces();
    // The stored bytes are the corrupt ones the session observed, so the save goes through.
    store.set("{not json").unwrap();
    session.conclude(&surfaces, &mut store).unwrap();
    assert!(!session.recovery() && !session.editing());
}

#[test]
fn layout_import_previews_envelopes_and_refuses_other_files() {
    use geppio_core::workbench::{
        EditSession, initial_workbench, serialize_workbench, widget_registry,
    };
    let registry = widget_registry(&[], true);
    let raw = serialize_workbench(&initial_workbench(true), &registry).unwrap();
    let mut session = EditSession::open(registry, None, true);
    assert!(!session.import_preview("plain text"));
    assert_eq!(
        crate::pt_text(session.message()),
        "Arquivo incompatível. Dados anteriores preservados."
    );
    assert!(!session.import_preview(&" ".repeat(64 * 1024 + 1)));
    assert_eq!(
        crate::pt_text(session.message()),
        "A composição deve ter até 64 KiB."
    );
    assert!(session.import_preview(&raw));
    assert!(session.editing());
    assert_eq!(
        crate::pt_text(session.message()),
        "Composição importada na prévia. Salvar adota sem alterar originais."
    );
    // A second import is refused while the preview is open.
    assert!(!session.import_preview(&raw));
}

#[test]
fn bar_and_organization_guards_hold() {
    use geppio_core::workbench::{EditSession, SessionError, UserBar, widget_registry};
    let surfaces = test_surfaces();
    let bar = UserBar {
        id: "bar:guard".into(),
        name: "Guarda".into(),
        user_named: true,
        icon: "widgets".into(),
        archived: false,
        members: Vec::new(),
        positions: Default::default(),
    };
    // In recovery the form is refused and nothing is written.
    let mut store = MemoryStore {
        raw: Some("{broken".into()),
    };
    let mut recovering = EditSession::open(widget_registry(&[], true), Some("{broken"), true);
    assert!(
        recovering
            .save_bar(&bar, &surfaces, &[], &mut store)
            .is_err()
    );
    assert_eq!(store.raw.as_deref(), Some("{broken"));
    // An import preview in recovery is cancelled without touching the stored bytes.
    let raw = geppio_core::workbench::serialize_workbench(
        &geppio_core::workbench::initial_workbench(true),
        recovering.registry(),
    )
    .unwrap();
    assert!(recovering.import_preview(&raw));
    recovering.cancel();
    assert!(recovering.recovery());
    assert_eq!(store.raw.as_deref(), Some("{broken"));
    // Outside Edit an organization change that moves placements is refused.
    let mut store = MemoryStore::default();
    let mut session = EditSession::open(widget_registry(&[], true), None, true);
    let mut moved = session.draft().clone();
    moved.placements[0].x += 10.0;
    assert!(matches!(
        session.commit_organization(moved, &mut store),
        Err(SessionError::Rejected)
    ));
    assert!(store.raw.is_none());
}

#[test]
fn region_chrome_follows_the_document() {
    use geppio_core::workbench::chrome::default_chrome;
    use geppio_core::workbench::{EditSession, SessionError, widget_registry};
    let surfaces = test_surfaces();
    // Outside Edit a chrome change is committed to the stored document.
    let mut store = MemoryStore::default();
    let mut session = EditSession::open(widget_registry(&[], true), None, true);
    let mut next = session.draft().clone();
    next.organization.chrome.sidebar.size = 238.0;
    next.organization.chrome.bottom.visible = false;
    session.commit_organization(next, &mut store).unwrap();
    assert_eq!(crate::pt_text(session.message()), "Preferência salva.");
    assert_eq!(session.committed().organization.chrome.sidebar.size, 238.0);
    let stored = store.raw.clone().expect("written");
    assert!(stored.contains("238"), "{stored}");
    // Reopening the stored bytes keeps the regions.
    let reopened = EditSession::open(widget_registry(&[], true), Some(&stored), true);
    assert_eq!(reopened.committed().organization.chrome.sidebar.size, 238.0);
    assert!(!reopened.committed().organization.chrome.bottom.visible);
    // Inside Edit it is one more undoable intention and Cancel restores the checkpoint.
    session.begin(&surfaces).unwrap();
    let mut wider = session.draft().clone();
    wider.organization.chrome.sidebar.size = 300.0;
    session.commit_organization(wider, &mut store).unwrap();
    assert_eq!(session.draft().organization.chrome.sidebar.size, 300.0);
    assert_eq!(
        store.raw.as_deref(),
        Some(stored.as_str()),
        "not written in Edit"
    );
    assert!(session.undo());
    assert_eq!(session.draft().organization.chrome.sidebar.size, 238.0);
    assert!(session.redo());
    session.cancel();
    assert_eq!(session.draft().organization.chrome.sidebar.size, 238.0);
    // In recovery the change is refused and the stored bytes stay.
    let mut broken = MemoryStore {
        raw: Some("{broken".into()),
    };
    let mut recovering = EditSession::open(widget_registry(&[], true), Some("{broken"), true);
    let mut next = recovering.draft().clone();
    next.organization.chrome.sidebar.size = 238.0;
    assert!(matches!(
        recovering.commit_organization(next, &mut broken),
        Err(SessionError::Recovery)
    ));
    assert_eq!(broken.raw.as_deref(), Some("{broken"));
    assert_eq!(recovering.draft().organization.chrome, default_chrome());
}

#[test]
fn legacy_region_preferences_are_adopted_once() {
    use geppio_core::workbench::chrome::default_chrome;
    use geppio_core::workbench::{
        ChromeAdoption, EditSession, initial_workbench, serialize_workbench, widget_registry,
    };
    let mut legacy = default_chrome();
    legacy.sidebar.size = 250.0;
    legacy.sidebar.visible = false;
    let shows_legacy = |s: &EditSession| {
        [s.committed(), s.draft(), s.checkpoint()].iter().all(|d| {
            let c = d.organization.chrome;
            !c.sidebar.visible && c.sidebar.size == 250.0 && c.bottom.size == 167.0
        })
    };
    // No document yet: the old values are adopted and written at once, quietly.
    let mut store = MemoryStore::default();
    let mut fresh = EditSession::open(widget_registry(&[], true), None, true);
    let message = crate::pt_text(fresh.message()).to_owned();
    assert_eq!(
        fresh.adopt_initial_chrome(legacy, &mut store),
        ChromeAdoption::Adopted
    );
    assert!(shows_legacy(&fresh));
    assert_eq!(crate::pt_text(fresh.message()), message);
    let written = store.raw.clone().expect("written");
    let reopened = EditSession::open(widget_registry(&[], true), Some(&written), true);
    assert!(shows_legacy(&reopened));
    // A stored document that still shows the default regions adopts them too (its chrome
    // differs from `default_chrome` only in key order).
    let registry = widget_registry(&[], true);
    let stored = serialize_workbench(&initial_workbench(true), &registry).unwrap();
    let mut store = MemoryStore {
        raw: Some(stored.clone()),
    };
    let mut older = EditSession::open(registry, Some(&stored), true);
    assert_eq!(
        older.adopt_initial_chrome(legacy, &mut store),
        ChromeAdoption::Adopted
    );
    assert!(shows_legacy(&older));
    assert_ne!(store.raw.as_deref(), Some(stored.as_str()));
    // A document with its own regions keeps them; nothing is written.
    let mut store = MemoryStore::default();
    let mut owned = EditSession::open(widget_registry(&[], true), None, true);
    let mut next = owned.draft().clone();
    next.organization.chrome.bottom.size = 200.0;
    owned.commit_organization(next, &mut store).unwrap();
    let raw = store.raw.clone().unwrap();
    let mut reopened = EditSession::open(widget_registry(&[], true), Some(&raw), true);
    assert_eq!(
        reopened.adopt_initial_chrome(legacy, &mut store),
        ChromeAdoption::Kept
    );
    assert_eq!(reopened.committed().organization.chrome.bottom.size, 200.0);
    assert_eq!(store.raw.as_deref(), Some(raw.as_str()));
    // Default values have nothing to adopt.
    let mut plain = EditSession::open(widget_registry(&[], true), None, true);
    let mut empty = MemoryStore::default();
    assert_eq!(
        plain.adopt_initial_chrome(default_chrome(), &mut empty),
        ChromeAdoption::Kept
    );
    assert!(empty.raw.is_none());
    // Recovery defers and keeps the stored bytes.
    let mut broken = MemoryStore {
        raw: Some("{broken".into()),
    };
    let mut recovering = EditSession::open(widget_registry(&[], true), Some("{broken"), true);
    assert_eq!(
        recovering.adopt_initial_chrome(legacy, &mut broken),
        ChromeAdoption::Deferred
    );
    assert_eq!(broken.raw.as_deref(), Some("{broken"));
}

#[test]
fn local_state_is_part_of_the_edit_draft() {
    use geppio_core::workbench::{EditSession, widget_registry};
    let surfaces = test_surfaces();
    let mut session = EditSession::open(widget_registry(&[], true), None, true);
    assert_eq!(session.local(), None);
    // Outside Edit it is applied as is, with no history.
    session.change_local("{\"theme\":\"dark\"}".into());
    assert_eq!(session.local(), Some("{\"theme\":\"dark\"}"));
    assert!(!session.can_undo());
    // Inside Edit each change is an intention; undo, redo and Cancel restore it.
    session.begin(&surfaces).unwrap();
    session.change_local("{\"theme\":\"light\"}".into());
    assert!(session.can_undo());
    assert!(session.undo());
    assert_eq!(session.local(), Some("{\"theme\":\"dark\"}"));
    assert!(session.redo());
    assert_eq!(session.local(), Some("{\"theme\":\"light\"}"));
    session.cancel();
    assert_eq!(session.local(), Some("{\"theme\":\"dark\"}"));
    // A saved checkpoint keeps the local state it confirmed.
    let mut store = MemoryStore::default();
    session.begin(&surfaces).unwrap();
    session.change_local("{\"theme\":\"light\"}".into());
    session.save(&surfaces, &mut store).unwrap();
    session.cancel();
    assert_eq!(session.local(), Some("{\"theme\":\"light\"}"));
}

mod compositions {
    use super::*;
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
        ChromePatch, Composition, CompositionMode, SessionDraft, SessionSlot,
    };

    /// One local-apply or reserve observation of a library script.
    fn same_draft(context: &str, actual: &SessionDraft, expected: &Json) {
        same_json(
            context,
            &snapshot_json(&actual.snapshot),
            text(expected, "snapshot"),
        );
        same_slots(context, &actual.slots, get(expected, "slots"));
        assert_eq!(
            actual.format_id.as_deref(),
            optional(expected, "formatId"),
            "{context}: formatId"
        );
        assert_eq!(
            actual.format_mode.map(|m| m.as_str()),
            optional(expected, "formatMode"),
            "{context}: formatMode"
        );
        match (&actual.format_source, get(expected, "formatSource")) {
            (None, Json::Null) => {}
            (Some(source), Json::String(raw)) => {
                let e = json::parse(raw).unwrap();
                same_placements(context, &source.placements, get(&e, "placements"));
                let r = get(&e, "reference");
                for region in Region::ALL {
                    let want = size(get(r, region.as_str()));
                    let have = source.reference.get(region);
                    close(context, "formatSource.width", have.width, want.width);
                    close(context, "formatSource.height", have.height, want.height);
                }
            }
            (actual, _) => panic!("{context}: formatSource differs (rust {actual:?})"),
        }
    }

    /// `{ ok, value }` / `{ ok: false, error }` outcomes of a call that may throw.
    fn same_outcome(
        context: &str,
        actual: Result<String, CodecError>,
        expected: &Json,
        value: impl Fn(&str, &str),
    ) -> bool {
        match (actual, flag(expected, "ok")) {
            (Ok(actual), true) => {
                value(&actual, text(expected, "value"));
                true
            }
            (Err(error), false) => {
                assert_eq!(
                    crate::rejection_text(&error),
                    text(expected, "error"),
                    "{context}: error"
                );
                false
            }
            (actual, _) => panic!("{context}: outcome differs (rust {actual:?})"),
        }
    }
    fn strings_of(v: &Json) -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().to_owned())
            .collect()
    }

    /// The JSON serialization of compositions, read back through the snapshot writer.
    fn compositions_json(list: Vec<Composition>) -> String {
        let mut holder = initial_workbench(false);
        holder.organization.compositions = list;
        let parsed = json::parse(&snapshot_json(&holder)).unwrap();
        canonical(get(get(&parsed, "organization"), "compositions"))
    }
    fn same_json(context: &str, actual: &str, expected: &str) {
        let actual = canonical(&json::parse(actual).unwrap());
        let expected = canonical(&json::parse(expected).unwrap());
        assert_eq!(actual, expected, "{context}");
    }
    fn lookup(source: &WorkbenchSnapshot, id: &str, demo: bool) -> Composition {
        system_compositions(demo)
            .into_iter()
            .chain(source.organization.compositions.iter().cloned())
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("composition {id}"))
    }
    fn mode(v: &Json) -> ApplyMode {
        match v.as_str().unwrap() {
            "format" => ApplyMode::Format,
            "widgets" => ApplyMode::Widgets,
            other => panic!("mode {other}"),
        }
    }
    fn scopes(v: &Json) -> Vec<Region> {
        v.as_array().unwrap().iter().map(region).collect()
    }
    fn session_slot(v: &Json) -> SessionSlot {
        SessionSlot {
            id: text(v, "id").to_owned(),
            region: region(get(v, "region")),
            x: num(v, "x"),
            y: num(v, "y"),
            width: num(v, "width"),
            height: num(v, "height"),
            sidebar_bar: optional(v, "sidebarBar").map(str::to_owned),
            reference: size(get(v, "reference")),
        }
    }
    fn slots(v: &Json) -> Vec<SessionSlot> {
        v.as_array().unwrap().iter().map(session_slot).collect()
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
    fn same_slots(context: &str, actual: &[SessionSlot], expected: &Json) {
        let expected = expected.as_array().unwrap();
        assert_eq!(actual.len(), expected.len(), "{context}: slot count");
        for (a, e) in actual.iter().zip(expected) {
            assert_eq!(a.id, text(e, "id"), "{context}");
            assert_eq!(a.region, region(get(e, "region")), "{context}: {}", a.id);
            assert_eq!(
                a.sidebar_bar.as_deref(),
                optional(e, "sidebarBar"),
                "{context}: {}",
                a.id
            );
            same_bounds(
                &format!("{context}: {}", a.id),
                Bounds::new(a.x, a.y, a.width, a.height),
                e,
            );
            let r = get(e, "reference");
            close(
                context,
                "reference.width",
                a.reference.width,
                num(r, "width"),
            );
            close(
                context,
                "reference.height",
                a.reference.height,
                num(r, "height"),
            );
        }
    }
    fn outcome(context: &str, actual: Option<WorkbenchSnapshot>, expected: &Json) -> bool {
        match (actual, expected) {
            (Some(next), Json::String(expected)) => {
                same_json(context, &snapshot_json(&next), expected);
                true
            }
            (None, Json::Null) => false,
            (actual, _) => panic!(
                "{context}: outcome differs (rust {})",
                actual.map_or("null".into(), |s| snapshot_json(&s))
            ),
        }
    }

    #[test]
    fn compositions_match() {
        let data = fixture("compositions.json");
        let documents = array(&data, "documents");
        let load = |name: &str| {
            let document = documents
                .iter()
                .find(|d| text(d, "name") == name)
                .unwrap_or_else(|| panic!("document {name}"));
            let registry = registry(text(document, "registry"));
            let source = parse_workbench(text(document, "raw"), &registry).unwrap();
            (registry, source)
        };
        let cases = array(&data, "cases");
        let mut results = 0;
        for case in cases {
            let name = text(case, "name");
            let expected = case.get("expected").unwrap_or(&Json::Null);
            match text(case, "kind") {
                "system" => {
                    // The presets' names are message ids named at display time; the
                    // fixtures recorded their pt-BR names.
                    let presets = system_compositions(flag(case, "demo"))
                        .into_iter()
                        .map(|mut preset| {
                            preset.name = geppio_core::workbench::names::composition_name(&preset)
                                .render(Locale::PtBr);
                            preset
                        })
                        .collect();
                    let actual = compositions_json(presets);
                    let expected = canonical(&json::parse(expected.as_str().unwrap()).unwrap());
                    assert_eq!(actual, expected, "{name}");
                    results += 1;
                }
                "apply" => {
                    let (registry, source) = load(text(case, "document"));
                    let item = lookup(&source, text(case, "composition"), flag(case, "demo"));
                    let before = snapshot_json(&source);
                    let next =
                        apply_composition(&source, &registry, &item, mode(get(case, "mode")));
                    assert_eq!(snapshot_json(&source), before, "{name}: source mutated");
                    results += usize::from(outcome(name, next, expected));
                }
                "scene" => {
                    let (registry, source) = load(text(case, "document"));
                    let item = lookup(&source, text(case, "composition"), true);
                    let displayed =
                        apply_composition(&source, &registry, &item, mode(get(case, "mode")))
                            .unwrap();
                    let next = composition_scene(&source, &displayed, &scopes(get(case, "scopes")));
                    results += usize::from(outcome(name, Some(next), expected));
                }
                "favorite" => {
                    let (_, source) = load(text(case, "document"));
                    let next = favorite_composition(
                        &source,
                        text(case, "id"),
                        flag(case, "favorite"),
                        flag(case, "makeDefault"),
                        optional(case, "replace"),
                    );
                    results += usize::from(outcome(name, next, expected));
                }
                "order" => {
                    let (_, source) = load(text(case, "document"));
                    let actual = composition_order(&source, flag(case, "favorites"));
                    let expected: Vec<&str> = expected
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_str().unwrap())
                        .collect();
                    assert_eq!(actual, expected, "{name}");
                    results += 1;
                }
                "reorder" => {
                    let (_, source) = load(text(case, "document"));
                    let next = reorder_composition(
                        &source,
                        text(case, "id"),
                        optional(case, "before"),
                        flag(case, "favorites"),
                    );
                    results += usize::from(outcome(name, next, expected));
                }
                "slots" => {
                    let (_, source) = load(text(case, "document"));
                    let item = lookup(&source, text(case, "composition"), true);
                    same_slots(name, &composition_slots(&item, &source), expected);
                    results += 1;
                }
                "capture" => {
                    let (_, source) = load(text(case, "document"));
                    let regions = scopes(get(case, "scopes"));
                    let session = slots(get(case, "slots"));
                    let made = match get(case, "current") {
                        Json::Bool(sidebar) => capture_current_composition(
                            &source,
                            "composition:captured",
                            "Capturada",
                            &regions,
                            *sidebar,
                            &session,
                        ),
                        _ => capture_composition(
                            &source,
                            "composition:captured",
                            "Capturada",
                            CompositionMode::parse(text(case, "mode")).unwrap(),
                            &regions,
                            chrome(get(case, "chrome")),
                            &session,
                        ),
                    };
                    let expected = format!("[{}]", expected.as_str().unwrap());
                    assert_eq!(
                        compositions_json(vec![made]),
                        canonical(&json::parse(&expected).unwrap()),
                        "{name}"
                    );
                    results += 1;
                }
                "fill" => {
                    let (registry, source) = load(text(case, "document"));
                    let intention = get(case, "intention");
                    let intention = match text(intention, "kind") {
                        "catalog" => SlotIntention::Catalog(text(intention, "typeId").to_owned()),
                        _ => SlotIntention::Move {
                            view_id: text(intention, "viewId").to_owned(),
                            source_bar: text(intention, "sourceBar").to_owned(),
                        },
                    };
                    let disabled: Vec<String> = array(case, "disabled")
                        .iter()
                        .map(|v| v.as_str().unwrap().to_owned())
                        .collect();
                    let result = fill_reservation(
                        &source,
                        &registry,
                        &slots(get(case, "slots")),
                        text(case, "id"),
                        &surface(get(case, "surface")),
                        &intention,
                        &disabled,
                    );
                    match (result, expected) {
                        (Some((next, remaining)), Json::Object(_)) => {
                            same_json(name, &snapshot_json(&next), text(expected, "snapshot"));
                            let ids: Vec<&str> = remaining.iter().map(|s| s.id.as_str()).collect();
                            let want: Vec<&str> = array(expected, "slots")
                                .iter()
                                .map(|v| v.as_str().unwrap())
                                .collect();
                            assert_eq!(ids, want, "{name}: remaining slots");
                            results += 1;
                        }
                        (None, Json::Null) => {}
                        (actual, _) => panic!(
                            "{name}: outcome differs (rust {})",
                            actual.map_or("null".into(), |(s, _)| snapshot_json(&s))
                        ),
                    }
                }
                "text" => {
                    let actual = parse_portable_text(text(case, "text"))
                        .map(|r| serialize_portable_layout(&r));
                    results += usize::from(same_outcome(name, actual, expected, |a, e| {
                        assert_eq!(a, e, "{name}: serialized recipe");
                    }));
                }
                "export" => {
                    let (registry, source) = load(text(case, "document"));
                    let saved = lookup(&source, text(case, "composition"), true);
                    let actual = export_portable_composition(&saved, &registry)
                        .map(|r| serialize_portable_layout(&r));
                    results += usize::from(same_outcome(name, actual, expected, |a, e| {
                        assert_eq!(a, e, "{name}: exported recipe");
                    }));
                }
                "import" => {
                    let (_, source) = load(text(case, "document"));
                    let recipe = parse_portable_text(text(case, "text")).unwrap();
                    let actual = import_portable_composition(
                        &source,
                        &recipe,
                        text(case, "requested"),
                        "composition:imported",
                    )
                    .map(|c| compositions_json(vec![c]));
                    results += usize::from(same_outcome(name, actual, expected, |a, e| {
                        let e = canonical(&json::parse(&format!("[{e}]")).unwrap());
                        assert_eq!(a, e, "{name}: imported record");
                    }));
                }
                "dependencies" | "resolve" => {
                    let (registry, source) = load(text(case, "document"));
                    let recipe = parse_portable_text(text(case, "text")).unwrap();
                    let record = import_portable_composition(
                        &source,
                        &recipe,
                        "Importada",
                        "composition:imported",
                    )
                    .unwrap();
                    let disabled = strings_of(get(case, "disabled"));
                    if text(case, "kind") == "dependencies" {
                        let actual = portable_dependencies(&source, &registry, &record, &disabled);
                        let expected = expected.as_array().unwrap();
                        assert_eq!(actual.len(), expected.len(), "{name}: dependency count");
                        for (a, e) in actual.iter().zip(expected) {
                            assert_eq!(a.key, text(e, "key"), "{name}");
                            assert_eq!(pt_arg(&a.label), text(e, "label"), "{name}: {}", a.key);
                            assert_eq!(
                                a.reason.map(pt),
                                optional(e, "reason"),
                                "{name}: {}",
                                a.key
                            );
                            let candidates: Vec<(&str, &str)> = array(e, "candidates")
                                .iter()
                                .map(|c| (text(c, "id"), text(c, "label")))
                                .collect();
                            let labels: Vec<String> =
                                a.candidates.iter().map(|c| pt_text(&c.label)).collect();
                            let actual: Vec<(&str, &str)> = a
                                .candidates
                                .iter()
                                .zip(&labels)
                                .map(|(c, label)| (c.id.as_str(), label.as_str()))
                                .collect();
                            assert_eq!(actual, candidates, "{name}: {} candidates", a.key);
                        }
                        results += 1;
                        continue;
                    }
                    let choices: Vec<(String, String)> = get(case, "choices")
                        .as_object()
                        .unwrap()
                        .iter()
                        .map(|(k, v)| (k.to_owned(), v.as_str().unwrap().to_owned()))
                        .collect();
                    let mut counter = 0;
                    let mut group_id = || {
                        counter += 1;
                        format!("group:00000000-0000-4000-8000-{counter:012}")
                    };
                    let resolved = resolve_portable_widgets(
                        &source,
                        &registry,
                        &record,
                        &disabled,
                        &choices,
                        &mut group_id,
                    );
                    match (resolved, expected) {
                        (Some(c), Json::String(e)) => {
                            let e = canonical(&json::parse(&format!("[{e}]")).unwrap());
                            assert_eq!(compositions_json(vec![c]), e, "{name}: resolved");
                            results += 1;
                        }
                        (None, Json::Null) => {}
                        (actual, _) => panic!("{name}: outcome differs (rust {actual:?})"),
                    }
                }
                "library" => {
                    let (registry, source) = load(text(case, "document"));
                    let surfaces = session_surfaces(get(case, "surfaces"));
                    let demo = flag(case, "demo");
                    let mut draft = SessionDraft::new(source);
                    for (i, observation) in array(case, "observations").iter().enumerate() {
                        let context = format!("{name}#{i}");
                        let step = get(observation, "step");
                        let expected = get(observation, "expected");
                        let (view, _) = project_view(&draft.snapshot, &registry, &surfaces);
                        let result = if text(step, "op") == "apply" {
                            let item = lookup(&draft.snapshot, text(step, "composition"), demo);
                            apply_to_draft(&draft, &view, &registry, &item, mode(get(step, "mode")))
                                .map_err(pt)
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
                        match (result, optional(expected, "error")) {
                            (Ok(next), None) => {
                                same_draft(&context, &next, expected);
                                draft = next;
                                results += 1;
                            }
                            (Err(error), Some(want)) => assert_eq!(error, want, "{context}"),
                            (actual, _) => panic!("{context}: outcome differs (rust {actual:?})"),
                        }
                    }
                }
                other => panic!("unknown case kind {other}"),
            }
        }
        assert!(
            cases.len() >= 110 && results >= 100,
            "{} cases, {results} results",
            cases.len()
        );
    }
}

#[test]
fn composition_library_runs_inside_the_edit_session() {
    use geppio_core::layout::{PerRegion, Region, Size};
    use geppio_core::workbench::compositions::{SlotIntention, capture_current_composition};
    use geppio_core::workbench::portable::parse_portable_text;
    use geppio_core::workbench::portable_compositions::import_portable_composition;
    use geppio_core::workbench::{ApplyMode, EditSession, SessionSurfaces, widget_registry};
    let surfaces = SessionSurfaces {
        sizes: PerRegion {
            main: Size::new(1567.0, 774.0),
            sidebar: Size::new(253.0, 950.0),
            bottom: Size::new(1543.0, 147.0),
        },
        expanded: false,
    };
    let mut store = MemoryStore::default();
    let mut session = EditSession::open(widget_registry(&[], true), None, true);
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
        crate::pt_text(session.message()),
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
    assert_eq!(crate::pt_text(session.message()), "Composição salva.");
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
    assert_eq!(crate::pt_text(session.message()), "Composição importada.");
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

mod presentations {
    use super::*;
    use geppio_core::workbench::presentations::{
        Edge, Presentation, PresentationPatch, arrange_presentations, change_presentation,
        return_to_normal,
    };
    use geppio_core::workbench::{
        parse_workbench, serialize_workbench, snapshot_constraints, widget_registry,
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

    fn same_rect(context: &str, actual: &Bounds, expected: &Json) {
        for (field, value) in [
            ("x", actual.x),
            ("y", actual.y),
            ("width", actual.width),
            ("height", actual.height),
        ] {
            let e = num(expected, field);
            assert!(
                (value - e).abs() <= 1e-6,
                "{context}: {field} {value} != {e}"
            );
        }
    }

    #[test]
    fn presentation_cases_match() {
        let registry = widget_registry(&[], true);
        let data = fixture("presentations.json");
        let mut counts = (0, 0, 0);
        for case in array(&data, "cases") {
            let name = text(case, "name");
            let source = parse_workbench(text(case, "document"), &registry)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let expected = get(case, "expected");
            match text(case, "kind") {
                "change" => {
                    counts.0 += 1;
                    let result = change_presentation(
                        &source,
                        &patch(get(case, "patch")),
                        &registry,
                        text(case, "id"),
                    );
                    match (result, expected) {
                        (Err(_), Json::Null) => {}
                        (Ok(next), Json::String(raw)) => assert_eq!(
                            &serialize_workbench(&next, &registry).unwrap(),
                            raw,
                            "{name}"
                        ),
                        (result, _) => panic!("{name}: unexpected {:?}", result.map(|_| ())),
                    }
                }
                "arrange" => {
                    counts.1 += 1;
                    let size = get(case, "size");
                    let layout = arrange_presentations(
                        &source,
                        Size::new(num(size, "width"), num(size, "height")),
                        &snapshot_constraints(&source, &registry),
                        get(case, "expanded").as_bool().unwrap(),
                        num(case, "scrollbar"),
                        true,
                    );
                    same_rect(
                        &format!("{name} normal"),
                        &layout.normal,
                        get(expected, "normal"),
                    );
                    let r = get(expected, "reservations");
                    let reserved = layout.reservations;
                    for (edge, value) in [
                        ("top", reserved.top),
                        ("bottom", reserved.bottom),
                        ("left", reserved.left),
                        ("right", reserved.right),
                    ] {
                        assert!((value - num(r, edge)).abs() <= 1e-6, "{name}: {edge}");
                    }
                    assert_eq!(
                        layout.adapted,
                        get(expected, "adapted").as_bool().unwrap(),
                        "{name}: adapted"
                    );
                    assert_eq!(
                        layout.feasible,
                        get(expected, "feasible").as_bool().unwrap(),
                        "{name}: feasible"
                    );
                    let panels = array(expected, "panels");
                    assert_eq!(layout.panels.len(), panels.len(), "{name}: panels");
                    for ((id, p), e) in layout.panels.iter().zip(panels) {
                        let context = format!("{name} {id}");
                        assert_eq!(id, text(e, "id"), "{context}");
                        same_rect(
                            &format!("{context} expanded"),
                            &p.expanded,
                            get(e, "expanded"),
                        );
                        same_rect(
                            &format!("{context} collapsed"),
                            &p.collapsed,
                            get(e, "collapsed"),
                        );
                        assert_eq!(
                            p.shown,
                            get(e, "shown").as_bool().unwrap(),
                            "{context}: shown"
                        );
                        assert_eq!(
                            p.adapted,
                            get(e, "adapted").as_bool().unwrap(),
                            "{context}: adapted"
                        );
                    }
                }
                "normal" => {
                    counts.2 += 1;
                    let size = get(case, "size");
                    let result = return_to_normal(
                        &source,
                        text(case, "id"),
                        Size::new(num(size, "width"), num(size, "height")),
                        &registry,
                        false,
                        0.0,
                    );
                    match (result, expected) {
                        (Ok(None) | Err(_), Json::Null) => {}
                        (Ok(Some(next)), Json::String(raw)) => assert_eq!(
                            &serialize_workbench(&next, &registry).unwrap(),
                            raw,
                            "{name}"
                        ),
                        (result, _) => {
                            panic!("{name}: unexpected {:?}", result.map(|n| n.is_some()))
                        }
                    }
                }
                other => panic!("{name}: unknown kind {other}"),
            }
        }
        assert_eq!(counts, (12, 70, 5));
    }
}

#[test]
fn presentations_pairs_and_swaps_follow_the_transaction() {
    use geppio_core::layout::{Axis, Region, Size};
    use geppio_core::workbench::commands::{ResizePair, resize_pair};
    use geppio_core::workbench::presentations::{PresentationPatch, presentation_for};
    use geppio_core::workbench::{
        Edge, EditSession, Presentation, SessionError, model::active_placements, widget_registry,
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
    let mut session = EditSession::open(widget_registry(&[], true), None, true);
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
        crate::pt_text(session.message()),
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
    assert_eq!(crate::pt_text(session.message()), "Apresentação salva.");
    assert_ne!(store.raw, saved);
    assert!(
        !presentation_for(session.draft(), "properties", session.registry())
            .unwrap()
            .open
    );

    // Pairs: two frames of one region 10px apart.
    let mut store = MemoryStore::default();
    let mut session = EditSession::open(widget_registry(&[], true), None, true);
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
    assert_eq!(
        crate::pt_text(session.message()),
        "Redimensionamento salvo."
    );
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
        crate::pt_text(session.message()),
        "Troca incompatível ou sem espaço."
    );
    session.cancel();
    assert!(matches!(
        session.swap(&surfaces, &first, &second),
        Err(SessionError::NotEditing)
    ));
}

#[test]
fn demo_flag_round_trip_never_loses_data() {
    use geppio_core::workbench::{
        EditSession, initial_workbench, serialize_workbench, widget_registry,
    };
    let (demo, plain) = (widget_registry(&[], true), widget_registry(&[], false));
    let demo_count = |s: &EditSession| {
        s.committed()
            .organization
            .views
            .iter()
            .filter(|v| demo.get(&v.type_id).is_some_and(|t| t.fixture.is_some()))
            .count()
    };
    // A profile saved with the demo widgets.
    let stored = serialize_workbench(&initial_workbench(true), &demo).unwrap();
    // Without the flag they are archived.
    let off = EditSession::open(plain.clone(), Some(&stored), false);
    assert!(!off.recovery());
    assert_eq!(demo_count(&off), 0);
    assert!(off.committed().retired_demos.is_some());
    let archived = serialize_workbench(off.committed(), &plain).unwrap();
    // With the flag they come back from the archive (native round trip).
    let on = EditSession::open(demo.clone(), Some(&archived), true);
    assert!(!on.recovery());
    assert_eq!(demo_count(&on), 7);
    assert!(on.committed().retired_demos.is_none());
    // A save after the retirement may change the document's reference sizes; the archived
    // placements are projected into them.
    let mut resized = off.committed().clone();
    resized.reference.main.width += 40.0;
    let resized = serialize_workbench(&resized, &plain).unwrap();
    let on = EditSession::open(demo.clone(), Some(&resized), true);
    assert!(!on.recovery());
    assert_eq!(demo_count(&on), 7);
    // The flag's sessions use their own document (see `FileStore`), so the owner's document
    // never holds live demos next to an archive.
    assert!(on.committed().retired_demos.is_none());
}

/// Explorer: `fixtures/explorer.json` records the grant, rules and session run against the
/// in-memory Windows volume that [`FakeFs`] reproduces here, with ids issued in order
/// (`NodeId(n)` is the n-th UUID).
mod explorer {
    use std::collections::{HashMap, HashSet};

    use geppio_core::explorer::limits::{self, ExplorerError};
    use geppio_core::explorer::listing::{self, Stat, StatKind};
    use geppio_core::explorer::names::{self, RawName};
    use geppio_core::explorer::session::{self, ExplorerBridge, ExplorerSession};
    use geppio_core::explorer::store::{self, DirectoryStore, Expect, ExplorerFs};
    use geppio_core::explorer::tree::{self, Key, KeyEffect};
    use geppio_core::explorer::{
        ExplorerNode, Mutation, NodeId, NodeKind, WriteRefusal, paths, sort,
    };
    use geppio_core::json::{self, Json};

    use super::{array, fixture, get, num, text};

    const SEPARATOR: u16 = b'\\' as u16;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }
    /// A fixture spelling: a string, or the UTF-16 units of one with an unpaired surrogate.
    fn spelled(v: &Json) -> Vec<u16> {
        match v {
            Json::String(text) => units(text),
            Json::Array(items) => items
                .iter()
                .map(|unit| unit.as_f64().expect("code unit") as u16)
                .collect(),
            other => panic!("not a spelling: {}", other.stringify()),
        }
    }
    fn id(v: &Json) -> NodeId {
        NodeId(v.as_f64().expect("node id") as u64)
    }
    fn optional_id(v: &Json) -> Option<NodeId> {
        (*v != Json::Null).then(|| id(v))
    }
    fn kind(v: &Json) -> NodeKind {
        NodeKind::parse(v.as_str().expect("kind")).expect("known kind")
    }
    fn code(v: &Json) -> ExplorerError {
        ExplorerError::parse(v.as_str().expect("code")).expect("known code")
    }
    fn flag(v: &Json, key: &str) -> bool {
        get(v, key).as_bool().expect("boolean")
    }
    fn uuid(id: NodeId) -> String {
        format!("00000000-0000-4000-8000-{:012}", id.0)
    }
    /// The generator's FNV-1a (32-bit) over UTF-16 code units.
    fn fnv1a(text: &str) -> String {
        let mut hash: u32 = 0x811c_9dc5;
        for unit in text.encode_utf16() {
            hash ^= u32::from(unit);
            hash = hash.wrapping_mul(0x0100_0193);
        }
        format!("{hash:08x}")
    }
    fn same_node(context: &str, actual: &ExplorerNode, expected: &Json) {
        let e = expected.as_array().expect("[id, name, kind]");
        // A volume root has no name of its own; the tree shows its label.
        let name = crate::pt_arg(&actual.label());
        assert_eq!(
            (actual.id, name.as_str(), actual.kind),
            (id(&e[0]), e[1].as_str().expect("name"), kind(&e[2])),
            "{context}: node"
        );
    }
    /// The JSON serialization of the children with the UUID spelling of each id.
    fn children_json(children: &[ExplorerNode]) -> String {
        let items: Vec<String> = children
            .iter()
            .map(|child| {
                format!(
                    r#"{{"id":"{}","name":{},"kind":"{}"}}"#,
                    uuid(child.id),
                    json::quote(&child.name),
                    child.kind.as_str()
                )
            })
            .collect();
        format!("[{}]", items.join(","))
    }
    /// The children spelled out, or their count, first three, last and digest;
    /// the serialized byte count either way.
    fn same_listing(context: &str, actual: &[ExplorerNode], expected: &Json) {
        let serialized = children_json(actual);
        assert_eq!(
            serialized.len(),
            num(expected, "bytes") as usize,
            "{context}: bytes"
        );
        let accounted = limits::serialized_bytes(actual.iter().map(|c| (c.name.as_str(), c.kind)));
        assert_eq!(accounted, serialized.len(), "{context}: byte accounting");
        if let Some(children) = expected.get("children").and_then(Json::as_array) {
            assert_eq!(actual.len(), children.len(), "{context}: count");
            for (a, e) in actual.iter().zip(children) {
                same_node(context, a, e);
            }
        } else {
            assert_eq!(
                actual.len(),
                num(expected, "count") as usize,
                "{context}: count"
            );
            for (a, e) in actual.iter().zip(array(expected, "head")) {
                same_node(context, a, e);
            }
            same_node(
                context,
                actual.last().expect("children"),
                get(expected, "last"),
            );
            assert_eq!(
                fnv1a(&serialized),
                text(expected, "digest"),
                "{context}: digest"
            );
        }
    }
    /// The accepted value, or `None` after checking the expected refusal.
    fn outcome<T>(context: &str, actual: Result<T, ExplorerError>, expected: &Json) -> Option<T> {
        match (actual, flag(expected, "ok")) {
            (Ok(value), true) => Some(value),
            (Err(error), false) => {
                assert_eq!(error, code(get(expected, "code")), "{context}: refusal");
                None
            }
            (Ok(_), false) => panic!("{context}: accepted, expected {}", expected.stringify()),
            (Err(error), true) => panic!("{context}: refused ({})", error.code()),
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum FakeKind {
        Directory,
        File,
        Link,
        Other,
    }
    struct FakeEntry {
        kind: FakeKind,
        links: u64,
        ino: u64,
        children: Vec<Vec<u16>>,
    }
    /// The generator's `FakeFs`: one volume `C:\` (ino 1); each created entry takes the next
    /// ino; a folder enumerates in creation order; a link may hold children (a junction's
    /// target) but is never enumerated. Identities are `7:{ino}:{ino * 1000}`.
    struct FakeFs {
        entries: HashMap<Vec<u16>, FakeEntry>,
        canonical: HashMap<String, String>,
        unreadable: HashSet<Vec<u16>>,
        ino: u64,
    }
    fn split(path: &[u16]) -> (Vec<u16>, Vec<u16>) {
        let at = path
            .iter()
            .rposition(|&u| u == SEPARATOR)
            .expect("separator");
        let parent = if at == 2 { &path[..3] } else { &path[..at] };
        (parent.to_vec(), path[at + 1..].to_vec())
    }
    fn fake_kind(name: &str) -> FakeKind {
        match name {
            "dir" | "directory" => FakeKind::Directory,
            "file" => FakeKind::File,
            "symlink" => FakeKind::Link,
            "other" => FakeKind::Other,
            other => panic!("unknown fixture kind {other}"),
        }
    }
    impl FakeFs {
        fn new() -> Self {
            let root = FakeEntry {
                kind: FakeKind::Directory,
                links: 1,
                ino: 1,
                children: Vec::new(),
            };
            Self {
                entries: HashMap::from([(units("C:\\"), root)]),
                canonical: HashMap::new(),
                unreadable: HashSet::new(),
                ino: 1,
            }
        }
        fn create(&mut self, path: Vec<u16>, kind: FakeKind, links: u64) {
            let (parent, name) = split(&path);
            let holder = self.entries.get_mut(&parent).expect("fixture parent");
            assert!(
                matches!(holder.kind, FakeKind::Directory | FakeKind::Link),
                "fixture parent kind"
            );
            assert!(!self.entries.contains_key(&path), "fixture duplicate");
            self.entries.get_mut(&parent).unwrap().children.push(name);
            self.ino += 1;
            let entry = FakeEntry {
                kind,
                links,
                ino: self.ino,
                children: Vec::new(),
            };
            self.entries.insert(path, entry);
        }
        fn drop_tree(&mut self, path: &[u16], itself: bool) {
            let mut prefix = path.to_vec();
            prefix.push(SEPARATOR);
            self.entries
                .retain(|key, _| !(key.starts_with(&prefix) || itself && key == path));
        }
        fn apply(&mut self, op: &Json) {
            let links = op
                .get("links")
                .and_then(Json::as_f64)
                .map_or(1, |n| n as u64);
            match text(op, "op") {
                name @ ("dir" | "file" | "symlink" | "other") => {
                    self.create(spelled(get(op, "path")), fake_kind(name), links);
                }
                "many" => {
                    let (dir, prefix) = (text(op, "dir"), text(op, "prefix"));
                    let suffix = op.get("suffix").and_then(Json::as_str).unwrap_or("");
                    let kind = fake_kind(text(op, "kind"));
                    for i in 0..num(op, "count") as usize {
                        self.create(units(&format!("{dir}\\{prefix}{i}{suffix}")), kind, links);
                    }
                }
                "remove" => {
                    let path = units(text(op, "path"));
                    let (parent, name) = split(&path);
                    let holder = self.entries.get_mut(&parent).expect("fixture parent");
                    holder.children.retain(|child| *child != name);
                    self.drop_tree(&path, true);
                }
                "replace" => {
                    let path = units(text(op, "path"));
                    self.drop_tree(&path, false);
                    self.ino += 1;
                    let entry = self.entries.get_mut(&path).expect("fixture entry");
                    entry.ino = self.ino;
                    entry.children.clear();
                }
                "unreadable" => {
                    self.unreadable.insert(units(text(op, "path")));
                }
                "readable" => {
                    self.unreadable.remove(&units(text(op, "path")));
                }
                "canonical" => {
                    let (path, value) = (text(op, "path"), text(op, "value"));
                    self.canonical.insert(path.to_owned(), value.to_owned());
                }
                other => panic!("unknown fixture operation {other}"),
            }
        }
    }
    impl ExplorerFs for FakeFs {
        type Dir = std::vec::IntoIter<Vec<u16>>;
        fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
            let entry = self
                .entries
                .get(&units(path))
                .ok_or(ExplorerError::Unavailable)?;
            let kind = match entry.kind {
                FakeKind::Directory => StatKind::Directory,
                FakeKind::File => StatKind::File,
                FakeKind::Link => StatKind::Link,
                FakeKind::Other => StatKind::Other,
            };
            Ok(Stat {
                kind,
                links: entry.links,
                identity: format!("7:{}:{}", entry.ino, entry.ino * 1000),
            })
        }
        fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
            if !self.entries.contains_key(&units(path)) {
                return Err(ExplorerError::Unavailable);
            }
            Ok(self
                .canonical
                .get(path)
                .cloned()
                .unwrap_or_else(|| path.to_owned()))
        }
        fn open_dir(&mut self, path: &str) -> Result<Self::Dir, ExplorerError> {
            let key = units(path);
            match self.entries.get(&key) {
                Some(entry)
                    if entry.kind == FakeKind::Directory && !self.unreadable.contains(&key) =>
                {
                    Ok(entry.children.clone().into_iter())
                }
                _ => Err(ExplorerError::Unavailable),
            }
        }
        fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<RawName, ExplorerError>> {
            dir.next().map(|name| Ok(RawName::from_utf16(&name)))
        }
    }

    /// Exact names first, else a unique case-folded match; folders, then a
    /// file; a link is never traversed; invalid names refuse before any listing.
    #[test]
    fn remembered_files_resolve_through_the_listing() {
        let mut fs = FakeFs::new();
        for (path, kind) in [
            (r"C:\p", FakeKind::Directory),
            (r"C:\p\src", FakeKind::Directory),
            (r"C:\p\src\a.ts", FakeKind::File),
            (r"C:\p\Dup.md", FakeKind::File),
            (r"C:\p\dup.md", FakeKind::File),
            (r"C:\p\Only.TXT", FakeKind::File),
            (r"C:\p\folder.md", FakeKind::Directory),
            (r"C:\p\link", FakeKind::Link),
            (r"C:\p\link\x", FakeKind::File),
        ] {
            fs.create(units(path), kind, 1);
        }
        let mut store = DirectoryStore::new();
        let root = store.select(r"C:\p", &mut fs).expect("root").id;
        let names = |n: &[&str]| n.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let mut path_of = |n: &[&str]| {
            store
                .resolve_file(root, &names(n), &mut fs)
                .and_then(|id| store.file(root, id, &mut fs))
        };
        assert_eq!(path_of(&["src", "a.ts"]).as_deref(), Ok(r"C:\p\src\a.ts"));
        assert_eq!(path_of(&["SRC", "A.TS"]).as_deref(), Ok(r"C:\p\src\a.ts"));
        assert_eq!(path_of(&["only.txt"]).as_deref(), Ok(r"C:\p\Only.TXT"));
        // The exact name wins over a case-folded twin; an ambiguous fold refuses.
        assert_eq!(path_of(&["dup.md"]).as_deref(), Ok(r"C:\p\dup.md"));
        assert_eq!(path_of(&["Dup.md"]).as_deref(), Ok(r"C:\p\Dup.md"));
        assert_eq!(path_of(&["DUP.MD"]), Err(ExplorerError::Stale));
        // Kinds: a folder is not a file, a file is not a folder, a link is not traversed.
        assert_eq!(path_of(&["folder.md"]), Err(ExplorerError::Stale));
        assert_eq!(path_of(&["src"]), Err(ExplorerError::Stale));
        assert_eq!(path_of(&["src", "a.ts", "x"]), Err(ExplorerError::Stale));
        assert_eq!(path_of(&["link", "x"]), Err(ExplorerError::Stale));
        assert_eq!(path_of(&["missing.txt"]), Err(ExplorerError::Stale));
        // Invalid names never list.
        assert_eq!(path_of(&[]), Err(ExplorerError::Invalid));
        assert_eq!(path_of(&[".git", "config"]), Err(ExplorerError::Invalid));
        assert_eq!(path_of(&["a\\b"]), Err(ExplorerError::Invalid));
        assert_eq!(path_of(&[".."]), Err(ExplorerError::Invalid));
    }

    /// The generator's `OpenFs`: every path is a directory (ino 1); calls are recorded.
    struct OpenFs {
        calls: Vec<(&'static str, String)>,
        canonical: Option<String>,
    }
    impl ExplorerFs for OpenFs {
        type Dir = ();
        fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
            self.calls.push(("lstat", path.to_owned()));
            Ok(Stat {
                kind: StatKind::Directory,
                links: 1,
                identity: "7:1:1000".to_owned(),
            })
        }
        fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
            self.calls.push(("realpath", path.to_owned()));
            Ok(self.canonical.clone().unwrap_or_else(|| path.to_owned()))
        }
        fn open_dir(&mut self, _: &str) -> Result<(), ExplorerError> {
            Err(ExplorerError::Unavailable)
        }
        fn next_entry(&mut self, _: &mut ()) -> Option<Result<RawName, ExplorerError>> {
            None
        }
    }

    #[test]
    fn explorer_limits_and_messages() {
        let f = fixture("explorer.json");
        let l = get(&f, "limits");
        let expected = [
            ("entries", limits::ENTRIES),
            ("depth", limits::DEPTH),
            ("nodes", limits::NODES),
            ("name", limits::NAME),
            ("bytes", limits::BYTES),
            ("path", limits::PATH),
            ("idLength", limits::ID_LENGTH),
        ];
        for (key, value) in expected {
            assert_eq!(num(l, key) as usize, value, "{key}");
        }
        let messages = get(l, "messages");
        assert_eq!(
            messages.as_object().unwrap().len(),
            ExplorerError::ALL.len()
        );
        for error in ExplorerError::ALL {
            assert_eq!(
                crate::pt(error.message()),
                text(messages, error.code()),
                "{}",
                error.code()
            );
        }
    }

    #[test]
    fn explorer_names_match_the_recorded_results() {
        let f = fixture("explorer.json");
        let cases = array(&f, "names");
        for case in cases {
            let spelling = spelled(get(case, "name"));
            let (safe, basename) = (flag(case, "safe"), flag(case, "basename"));
            assert_eq!(names::safe_name_utf16(&spelling), safe, "{spelling:?}");
            match String::from_utf16(&spelling) {
                Ok(name) => {
                    assert_eq!(names::safe_name(&name), safe, "safe {name:?}");
                    assert_eq!(names::valid_basename(&name), basename, "basename {name:?}");
                }
                Err(_) => assert!(!safe && !basename),
            }
        }
        assert!(cases.len() >= 120);
    }

    #[test]
    fn explorer_paths_match_the_recorded_results() {
        let f = fixture("explorer.json");
        for case in array(&f, "paths") {
            let expected = get(case, "expected");
            let Ok(path) = String::from_utf16(&spelled(get(case, "path"))) else {
                // Not representable as `str`: the host refuses such a path before any call
                // (the recorded run may first `lstat` a valid descendant of the bad component).
                assert_eq!(code(get(expected, "code")), ExplorerError::Unsupported);
                continue;
            };
            let context: String = path.chars().take(40).collect();
            let canonical = get(case, "canonical").as_str().map(str::to_owned);
            let mut fs = OpenFs {
                calls: Vec::new(),
                canonical,
            };
            let inspected = store::inspect(&path, Expect::Directory, &mut fs);
            if let Some(evidence) = outcome(&context, inspected, expected) {
                assert_eq!(evidence.chain, text(expected, "chain"), "{context}: chain");
                assert_eq!(evidence.path, path);
            }
            let calls = array(case, "calls");
            assert_eq!(fs.calls.len(), calls.len(), "{context}: calls");
            for ((op, called), e) in fs.calls.iter().zip(calls) {
                let e = e.as_array().expect("[op, path]");
                assert_eq!(*op, e[0].as_str().unwrap(), "{context}: call");
                match &e[1] {
                    Json::Number(length) => {
                        assert_eq!(names::utf16_len(called), *length as usize, "{context}")
                    }
                    spelling => {
                        assert_eq!(units(called), spelled(spelling), "{context}: call path")
                    }
                }
            }
            // Nothing is inspected for a non-lexical path or a refused last component.
            let target = paths::lexical(&path).then(|| paths::basename(&path));
            let refused_target =
                target.is_some_and(|name| !name.is_empty() && !names::safe_name(name));
            assert_eq!(
                calls.is_empty(),
                !paths::lexical(&path) || refused_target,
                "{context}: lexical"
            );
        }
    }

    #[test]
    fn explorer_sort_matches_the_recorded_results() {
        let f = fixture("explorer.json");
        for case in array(&f, "sorts") {
            let nodes: Vec<(String, NodeKind, usize)> = array(case, "nodes")
                .iter()
                .enumerate()
                .map(|(i, node)| {
                    let node = node.as_array().unwrap();
                    (node[0].as_str().unwrap().to_owned(), kind(&node[1]), i)
                })
                .collect();
            let order: Vec<usize> = array(case, "order")
                .iter()
                .map(|i| i.as_f64().unwrap() as usize)
                .collect();
            let mut cached = nodes.clone();
            sort::sort_by_name(&mut cached, |(name, kind, _)| (name.as_str(), *kind));
            assert_eq!(
                cached.iter().map(|n| n.2).collect::<Vec<_>>(),
                order,
                "{nodes:?}"
            );
            let mut compared = nodes.clone();
            compared.sort_by(|a, b| sort::compare((&a.0, a.1), (&b.0, b.1)));
            assert_eq!(
                compared.iter().map(|n| n.2).collect::<Vec<_>>(),
                order,
                "{nodes:?}"
            );
        }
    }

    #[test]
    fn explorer_find_child_matches_the_recorded_results() {
        let f = fixture("explorer.json");
        for case in array(&f, "findChild") {
            let nodes: Vec<ExplorerNode> = array(case, "nodes")
                .iter()
                .enumerate()
                .map(|(i, name)| ExplorerNode {
                    id: NodeId(i as u64 + 1),
                    name: name.as_str().unwrap().to_owned(),
                    kind: NodeKind::File,
                })
                .collect();
            let found =
                session::find_child(&nodes, text(case, "name"), flag(case, "caseInsensitive"))
                    .map(|node| node.id.0 as usize - 1);
            let expected = get(case, "found").as_f64().map(|i| i as usize);
            assert_eq!(found, expected, "{}", case.stringify());
        }
    }

    #[test]
    fn explorer_listings_match_the_recorded_results() {
        let f = fixture("explorer.json");
        for case in array(&f, "listings") {
            let name = text(case, "name");
            let expected = get(case, "expected");
            let mut fs = FakeFs::new();
            fs.create(units("C:\\l"), FakeKind::Directory, 1);
            for op in array(case, "ops") {
                fs.apply(op);
            }
            // The listing rules alone, over the enumerated and classified folder.
            let enumerated = fs.entries[&units("C:\\l")].children.clone();
            let raw: Vec<(RawName, NodeKind)> = enumerated
                .iter()
                .map(|spelling| {
                    let raw = RawName::from_utf16(spelling);
                    let kind = raw.as_str().map_or(NodeKind::Blocked, |text| {
                        let stat = fs.lstat(&paths::join("C:\\l", text)).unwrap();
                        listing::classify(stat.kind, stat.links)
                    });
                    (raw, kind)
                })
                .collect();
            if let Some(entries) = outcome(name, listing::accept(raw), expected) {
                let named: Vec<(&str, NodeKind)> =
                    entries.iter().map(|e| (e.name.as_str(), e.kind)).collect();
                assert_eq!(
                    limits::serialized_bytes(named.iter().copied()),
                    num(expected, "bytes") as usize,
                    "{name}: bytes"
                );
                let spelled_out = expected.get("children").and_then(Json::as_array);
                let shown = spelled_out.map_or_else(|| array(expected, "head"), Vec::as_slice);
                for (&(entry, kind), e) in named.iter().zip(shown) {
                    let e = e.as_array().unwrap();
                    assert_eq!(
                        (entry, kind),
                        (e[1].as_str().unwrap(), self::kind(&e[2])),
                        "{name}"
                    );
                }
            }
            // Through the grant, with its ids.
            let mut store = DirectoryStore::new();
            let root = store.select("C:\\l", &mut fs).expect("listing root");
            if let Some(children) = outcome(name, store.list(root.id, root.id, &mut fs), expected) {
                same_listing(name, &children, expected);
            }
        }
    }

    #[test]
    fn explorer_store_scenarios_match_the_recorded_results() {
        let f = fixture("explorer.json");
        for scenario in array(&f, "stores") {
            let name = text(scenario, "name");
            let (mut fs, mut store) = (FakeFs::new(), DirectoryStore::new());
            for (index, step) in array(scenario, "steps").iter().enumerate() {
                let op = text(step, "op");
                let context = format!("{name}#{index} {op}");
                if op == "fs" {
                    fs.apply(get(step, "change"));
                    continue;
                }
                let expected = get(step, "expected");
                match op {
                    "select" => {
                        let path = String::from_utf16(&spelled(get(step, "path"))).unwrap();
                        if let Some(root) =
                            outcome(&context, store.select(&path, &mut fs), expected)
                        {
                            same_node(&context, &root, get(expected, "root"));
                        }
                    }
                    "list" => {
                        let listed =
                            store.list(id(get(step, "root")), id(get(step, "node")), &mut fs);
                        if let Some(children) = outcome(&context, listed, expected) {
                            same_listing(&context, &children, expected);
                        }
                    }
                    "file" => {
                        let path =
                            store.file(id(get(step, "root")), id(get(step, "node")), &mut fs);
                        if let Some(path) = outcome(&context, path, expected) {
                            assert_eq!(path, text(expected, "path"), "{context}");
                        }
                    }
                    "release" => {
                        outcome(&context, store.release(id(get(step, "root"))), expected);
                    }
                    "target" | "create" => {
                        let operation = if op == "target" {
                            Mutation::parse(text(step, "operation")).expect("operation")
                        } else {
                            Mutation::CreateFile
                        };
                        let resolved = store
                            .mutation_target(
                                id(get(step, "root")),
                                id(get(step, "node")),
                                operation,
                                text(step, "name"),
                            )
                            .map_err(WriteRefusal::Explorer)
                            .and_then(|target| store.authorize(&target, &mut fs).map(|()| target));
                        let target = match (resolved, flag(expected, "ok")) {
                            (Ok(target), true) => target,
                            (Err(refusal), false) => {
                                let code = match refusal {
                                    WriteRefusal::Exists => "exists",
                                    WriteRefusal::Explorer(error) => error.code(),
                                };
                                assert_eq!(code, text(expected, "code"), "{context}: refusal");
                                assert_eq!(
                                    store.retained(),
                                    num(step, "nodes") as usize,
                                    "{context}: retained"
                                );
                                continue;
                            }
                            (Ok(_), false) => {
                                panic!("{context}: accepted, expected {}", expected.stringify())
                            }
                            (Err(refusal), true) => panic!("{context}: refused ({refusal:?})"),
                        };
                        if op == "target" {
                            assert_eq!(target.parent, text(expected, "parent"), "{context}");
                            assert_eq!(
                                target.parent_chain,
                                text(expected, "parentChain"),
                                "{context}"
                            );
                            assert_eq!(
                                target.destination,
                                text(expected, "destination"),
                                "{context}"
                            );
                            let source = get(expected, "source");
                            assert_eq!(
                                target.source.as_ref().map(|s| s.path.as_str()),
                                source.as_str(),
                                "{context}: source"
                            );
                            assert_eq!(
                                target.source.as_ref().map(|s| s.chain.as_str()),
                                get(expected, "sourceChain").as_str(),
                                "{context}: source chain"
                            );
                        } else {
                            // The created file appears between authorize and registerFile.
                            fs.apply(
                                &json::parse(&format!(
                                    r#"{{"op":"file","path":{}}}"#,
                                    json::quote(&target.destination)
                                ))
                                .unwrap(),
                            );
                            let stat = fs.lstat(&target.destination).expect("created file");
                            let chain = format!("{}/{}", stat.identity, target.parent_chain);
                            let created = store.register_file(&target, &chain);
                            assert_eq!(
                                created,
                                optional_id(get(expected, "created")),
                                "{context}: created"
                            );
                        }
                    }
                    other => panic!("unknown store step {other}"),
                }
                assert_eq!(
                    store.retained(),
                    num(step, "nodes") as usize,
                    "{context}: retained"
                );
            }
        }
    }

    /// The fixture host: the grant over the fixture volume, the picker answering `pick`.
    struct Bridge {
        store: DirectoryStore,
        fs: FakeFs,
        pick: Option<String>,
    }
    impl ExplorerBridge for Bridge {
        fn select(&mut self) -> Result<Option<ExplorerNode>, ExplorerError> {
            match &self.pick {
                None => Ok(None),
                Some(path) => self.store.select(path, &mut self.fs).map(Some),
            }
        }
        fn list(&mut self, root: NodeId, id: NodeId) -> Result<Vec<ExplorerNode>, ExplorerError> {
            self.store.list(root, id, &mut self.fs)
        }
        fn release(&mut self, root: NodeId) -> Result<(), ExplorerError> {
            self.store.release(root)
        }
    }
    /// The document owner's open: the grant's revalidated file, or its message.
    fn open_file(
        bridge: &mut Bridge,
    ) -> impl FnOnce(NodeId, NodeId) -> Result<(), Option<geppio_i18n::Text>> + '_ {
        move |root, id| {
            bridge
                .store
                .file(root, id, &mut bridge.fs)
                .map(drop)
                .map_err(|error| Some(error.message().into()))
        }
    }
    fn apply(session: &mut ExplorerSession, bridge: &mut Bridge, effect: KeyEffect) {
        match effect {
            KeyEffect::None => {}
            KeyEffect::Focus(id) => session.set_focus(Some(id)),
            KeyEffect::Toggle(id) => session.toggle(id, NodeKind::Directory, bridge),
            KeyEffect::Open(id) => session.open(id, NodeKind::File, open_file(bridge)),
        }
    }
    fn same_effect(context: &str, actual: KeyEffect, expected: &Json) {
        let wanted = match text(expected, "kind") {
            "none" => KeyEffect::None,
            "focus" => KeyEffect::Focus(id(get(expected, "id"))),
            "toggle" => KeyEffect::Toggle(id(get(expected, "id"))),
            "open" => KeyEffect::Open(id(get(expected, "id"))),
            other => panic!("unknown effect {other}"),
        };
        assert_eq!(actual, wanted, "{context}: effect");
    }
    fn same_session(context: &str, session: &ExplorerSession, bridge: &Bridge, expected: &Json) {
        match (session.root(), get(expected, "root")) {
            (None, Json::Null) => {}
            (Some(root), e) if *e != Json::Null => same_node(context, root, e),
            (root, e) => panic!("{context}: root {root:?}, expected {}", e.stringify()),
        }
        let listings: Vec<_> = session.listings().collect();
        let children = array(expected, "children");
        assert_eq!(listings.len(), children.len(), "{context}: listings");
        for ((parent, nodes), e) in listings.iter().zip(children) {
            let e = e.as_array().unwrap();
            assert_eq!(*parent, id(&e[0]), "{context}: listed folder");
            let listed = e[1].as_array().unwrap();
            assert_eq!(nodes.len(), listed.len(), "{context}: listing size");
            for (a, b) in nodes.iter().zip(listed) {
                same_node(context, a, b);
            }
        }
        let expanded: Vec<NodeId> = array(expected, "expanded").iter().map(id).collect();
        assert_eq!(
            session.expanded().collect::<Vec<_>>(),
            expanded,
            "{context}: expanded"
        );
        let errors: Vec<(NodeId, &str)> = array(expected, "errors")
            .iter()
            .map(|e| {
                let e = e.as_array().unwrap();
                (id(&e[0]), e[1].as_str().unwrap())
            })
            .collect();
        let actual: Vec<_> = session
            .errors()
            .map(|(id, error)| (id, crate::pt(error.message())))
            .collect();
        assert_eq!(actual, errors, "{context}: folder errors");
        assert_eq!(
            session.error().map(crate::pt_text).as_deref(),
            get(expected, "error").as_str(),
            "{context}: error"
        );
        assert_eq!(
            session.active(),
            optional_id(get(expected, "active")),
            "{context}: active"
        );
        assert_eq!(
            session.disk_version() as f64,
            num(expected, "diskVersion"),
            "{context}: disk version"
        );
        assert_eq!(
            session.focus(),
            optional_id(get(expected, "focus")),
            "{context}: focus"
        );
        assert_eq!(
            bridge.store.retained(),
            num(expected, "nodes") as usize,
            "{context}: retained"
        );
        let rows = tree::rows(session);
        let wanted = array(expected, "rows");
        assert_eq!(rows.len(), wanted.len(), "{context}: rows");
        for (row, e) in rows.iter().zip(wanted) {
            let e = e.as_array().unwrap();
            let actual = (
                row.node.id,
                row.path.as_str(),
                row.level,
                row.parent,
                row.position,
                row.count,
            );
            let reference = (
                id(&e[0]),
                e[1].as_str().unwrap(),
                e[2].as_f64().unwrap() as usize,
                optional_id(&e[3]),
                e[4].as_f64().unwrap() as usize,
                e[5].as_f64().unwrap() as usize,
            );
            assert_eq!(actual, reference, "{context}: row");
        }
        assert_eq!(
            tree::focused(&rows, session.focus()),
            optional_id(get(expected, "focused")),
            "{context}: focused"
        );
    }

    #[test]
    fn explorer_sessions_match_the_recorded_results() {
        let f = fixture("explorer.json");
        for scenario in array(&f, "sessions") {
            let name = text(scenario, "name");
            let mut session = ExplorerSession::new();
            let mut bridge = Bridge {
                store: DirectoryStore::new(),
                fs: FakeFs::new(),
                pick: None,
            };
            for (index, step) in array(scenario, "steps").iter().enumerate() {
                let op = text(step, "op");
                let context = format!("{name}#{index} {op}");
                match op {
                    "fs" => {
                        bridge.fs.apply(get(step, "change"));
                        continue;
                    }
                    "select" => {
                        bridge.pick = get(step, "path").as_str().map(str::to_owned);
                        session.select(&mut bridge);
                    }
                    "key" => {
                        let key = Key::parse(text(step, "key")).expect("tree key");
                        let effect = {
                            let rows = tree::rows(&session);
                            let index =
                                tree::focused_index(&rows, session.focus()).expect("a focused row");
                            tree::key(&session, &rows, index, key)
                        };
                        same_effect(&context, effect, get(step, "effect"));
                        apply(&mut session, &mut bridge, effect);
                    }
                    "click" => {
                        let target = id(get(step, "id"));
                        let effect = {
                            let rows = tree::rows(&session);
                            let row = rows
                                .iter()
                                .find(|row| row.node.id == target)
                                .expect("clicked row");
                            tree::activate(row.node)
                        };
                        same_effect(&context, effect, get(step, "effect"));
                        session.set_focus(Some(target));
                        apply(&mut session, &mut bridge, effect);
                    }
                    "toggle" => {
                        session.toggle(id(get(step, "id")), kind(get(step, "kind")), &mut bridge)
                    }
                    "open" => session.open(
                        id(get(step, "id")),
                        kind(get(step, "kind")),
                        open_file(&mut bridge),
                    ),
                    "refresh" => session.refresh(&mut bridge),
                    "release" => session.release(&mut bridge),
                    other => panic!("unknown session step {other}"),
                }
                same_session(&context, &session, &bridge, get(step, "state"));
            }
        }
    }
}

/// Remembered project: `fixtures/workspace.json` holds the bytes of a record (decoded as
/// UTF-8 and parsed as JSON), its verdict and, for an accepted record, the record serialized
/// in its field order and the name the popover shows.
mod workspace {
    use geppio_core::document::groups::{TabArrangement, valid_tab_arrangement};
    use geppio_core::json::Json;
    use geppio_core::workspace::{
        self, METADATA_ERROR, Missing, OpenTab, OpenTabs, WorkspaceRecord,
    };

    use super::{array, fixture, flag, get, num, text};

    #[test]
    fn session_records_match_the_recorded_results() {
        let f = fixture("workspace.json");
        assert_eq!(num(&f, "limit") as usize, workspace::LIMIT);
        assert_eq!(text(&f, "metadataError"), crate::pt(METADATA_ERROR));
        for (index, case) in array(&f, "cases").iter().enumerate() {
            let bytes: Vec<u8> = match case.get("bytes") {
                Some(Json::Array(items)) => items
                    .iter()
                    .map(|b| b.as_f64().expect("byte") as u8)
                    .collect(),
                _ => text(case, "text").as_bytes().to_vec(),
            };
            let context = format!("case {index}: {}", String::from_utf8_lossy(&bytes));
            let expected = get(case, "expected");
            let parsed = workspace::parse(&bytes);
            if !flag(expected, "ok") {
                assert!(parsed.is_err(), "{context}: accepted");
                continue;
            }
            // Deliberate: a project path that is not a drive path (`\server\share\x`) is
            // refused as damaged metadata. It would be accepted here and refused at
            // restoration; the application only ever writes drive paths.
            if text(expected, "json").contains(r#""path":"\\\\"#) {
                assert!(parsed.is_err(), "{context}: a non-drive project path");
                continue;
            }
            let record = parsed.unwrap_or_else(|_| panic!("{context}: refused"));
            assert_eq!(record.serialize(), text(expected, "json"), "{context}");
            assert_eq!(
                record.files.len(),
                num(expected, "tabs") as usize,
                "{context}"
            );
            assert_eq!(
                record.unsaved(),
                num(expected, "unsaved") as usize,
                "{context}"
            );
            assert_eq!(
                record
                    .project
                    .as_ref()
                    .map(|p| crate::pt_arg(&workspace::recovery_name(&p.path))),
                get(expected, "name").as_str().map(str::to_owned),
                "{context}: name"
            );
        }
    }

    fn selection(value: &Json) -> workspace::Selection {
        workspace::Selection {
            start: num(value, "start"),
            end: num(value, "end"),
            top: num(value, "top"),
            left: num(value, "left"),
        }
    }

    /// An arrangement over `ids` (strings or indices) as positions in `ids`.
    fn arrangement_over(value: &Json, ids: &[Json]) -> TabArrangement<usize> {
        let available: Vec<usize> = (0..ids.len()).collect();
        valid_tab_arrangement(value, &available, |item| {
            ids.iter().position(|id| id == item)
        })
        .expect("a valid arrangement")
    }

    /// The record with the missing files retained: the window's documents in
    /// opening order, the views, the arrangement and the pending missing files give the
    /// recorded record or its refusal, and the same files stay missing.
    #[test]
    fn remembered_documents_match_the_recorded_results() {
        let f = fixture("workspace.json");
        for (index, case) in array(&f, "records").iter().enumerate() {
            let context = format!("record {index}");
            let documents = array(case, "documents");
            let ids: Vec<Json> = documents.iter().map(|d| get(d, "id").clone()).collect();
            let views = array(case, "views");
            let tabs = documents
                .iter()
                .map(|document| {
                    let path = get(document, "path").as_str()?;
                    let view = views.iter().find(|v| get(v, "id") == get(document, "id"));
                    Some(OpenTab {
                        path: path.to_owned(),
                        hash: get(document, "hash").as_str().map(str::to_owned),
                        dirty: view.is_some_and(|v| flag(v, "dirty")),
                        language: view.and_then(|v| get(v, "language").as_str().map(str::to_owned)),
                        selection: view.map_or(
                            workspace::Selection {
                                start: 0.0,
                                end: 0.0,
                                top: 0.0,
                                left: 0.0,
                            },
                            |v| selection(get(v, "selection")),
                        ),
                    })
                })
                .collect();
            let open = OpenTabs {
                tabs,
                active: ids.iter().position(|id| id == get(case, "active")),
                arrangement: case.get("arrangement").map(|a| arrangement_over(a, &ids)),
            };
            let project = get(case, "project");
            let descriptor = project
                .as_object()
                .map(|_| (text(project, "path"), text(project, "chain")));
            let clean = case.get("clean").is_some_and(|c| c.as_bool() == Some(true));
            let mut missing = case.get("missing").map(|m| Missing {
                source: workspace::validate(get(m, "source")).expect("a valid source"),
                indices: array(m, "indices")
                    .iter()
                    .map(|i| i.as_f64().expect("index") as usize)
                    .collect(),
            });
            let mut record = WorkspaceRecord::of_tabs(true, descriptor, &open, clean);
            let kept = match missing.as_mut() {
                Some(missing) => missing.retain(&mut record),
                None => Ok(()),
            };
            let expected = get(case, "expected");
            if flag(expected, "ok") {
                assert_eq!(kept, Ok(()), "{context}");
                assert_eq!(record.serialize(), text(expected, "json"), "{context}");
                assert_eq!(
                    workspace::parse(record.serialize().as_bytes()),
                    Ok(record),
                    "{context}"
                );
            } else {
                assert_eq!(kept, Err(workspace::Budget), "{context}");
                assert_eq!(
                    text(expected, "error"),
                    crate::pt(workspace::BUDGET_KEPT),
                    "{context}"
                );
            }
            let still: Option<Vec<usize>> = match get(expected, "missing") {
                Json::Null => None,
                list => Some(
                    list.as_array()
                        .expect("indices")
                        .iter()
                        .map(|i| i.as_f64().expect("index") as usize)
                        .collect(),
                ),
            };
            assert_eq!(
                missing.map(|m| m.indices.into_iter().collect::<Vec<_>>()),
                still,
                "{context}: missing"
            );
        }
    }

    /// The tail of `WorkspaceOwner.restore` (`restorations`): the arrangement mapped to the
    /// restored files, the focus off an empty focused group and the file to activate.
    #[test]
    fn restorations_map_the_arrangement_as_recorded() {
        let f = fixture("workspace.json");
        for (index, case) in array(&f, "restorations").iter().enumerate() {
            let context = format!("restoration {index}");
            let file = workspace::RememberedFile {
                names: vec!["x".to_owned()],
                hash: "0".repeat(64),
                dirty: false,
                language: None,
                selection: workspace::Selection {
                    start: 0.0,
                    end: 0.0,
                    top: 0.0,
                    left: 0.0,
                },
            };
            let saved = get(case, "arrangement");
            let arrangement = saved.as_object().map(|_| {
                let mut ids: Vec<Json> = Vec::new();
                for side in array(saved, "sides") {
                    for id in side.as_array().expect("side") {
                        ids.push(id.clone());
                    }
                }
                ids.sort_by(|a, b| a.as_f64().partial_cmp(&b.as_f64()).expect("order"));
                let positions = arrangement_over(saved, &ids);
                let at = |p: usize| ids[p].as_f64().expect("index") as usize;
                workspace::Arrangement::of_tabs(&TabArrangement {
                    split: positions.split,
                    active: positions.active,
                    sides: positions
                        .sides
                        .clone()
                        .map(|side| side.into_iter().map(at).collect()),
                    selected: positions.selected.map(|s| s.map(at)),
                    pinned: positions.pinned.iter().map(|&p| at(p)).collect(),
                })
            });
            let record = WorkspaceRecord {
                remember: true,
                project: Some(workspace::Project {
                    path: r"C:\p".to_owned(),
                    chain: "1".to_owned(),
                }),
                files: vec![file; 3],
                active: num(case, "active") as i64,
                arrangement,
            };
            let restored: Vec<usize> = array(case, "restored")
                .iter()
                .map(|i| i.as_f64().expect("index") as usize)
                .collect();
            let (layout, active) = workspace::restored_layout(&record, &restored);
            let output = get(case, "output");
            let index_of = |v: &Json| v.as_f64().map(|n| n as usize);
            assert_eq!(active, index_of(get(output, "active")), "{context}: active");
            let expected = get(output, "arrangement");
            match layout {
                None => assert_eq!(*expected, Json::Null, "{context}"),
                Some(layout) => {
                    assert_eq!(layout.split, flag(expected, "split"), "{context}");
                    assert_eq!(
                        layout.active.index() as f64,
                        num(expected, "active"),
                        "{context}"
                    );
                    let list = |v: &Json| -> Vec<usize> {
                        v.as_array()
                            .expect("list")
                            .iter()
                            .filter_map(index_of)
                            .collect()
                    };
                    let sides = array(expected, "sides");
                    assert_eq!(
                        layout.sides,
                        [list(&sides[0]), list(&sides[1])],
                        "{context}"
                    );
                    let selected = array(expected, "selected");
                    assert_eq!(
                        layout.selected,
                        [index_of(&selected[0]), index_of(&selected[1])],
                        "{context}"
                    );
                    assert_eq!(layout.pinned, list(get(expected, "pinned")), "{context}");
                }
            }
        }
    }
}

/// Documents: the codec, line endings, draft edits, history budget and status labels against
/// `documents.json`. Fixture offsets are UTF-16 units of the LF model and convert to
/// UTF-8 offsets here; large texts compare by UTF-16 length, UTF-8 size and digest.
mod documents {
    use geppio_core::document::{
        self, DOCUMENT_LANGUAGES, DocumentError, EndingsLedger, TextChange, codec,
        draft::ModelStep,
        edits::{apply_document_changes, apply_editor_text},
        eol, history, session, status,
    };
    use geppio_core::json::Json;

    use super::{array, fixture, flag, fnv1a, get, num, text};

    fn spec_text(v: &Json) -> String {
        match v {
            Json::String(s) => s.clone(),
            _ => format!(
                "{}{}{}",
                v.get("prefix").and_then(Json::as_str).unwrap_or(""),
                text(v, "repeat").repeat(num(v, "count") as usize),
                v.get("suffix").and_then(Json::as_str).unwrap_or("")
            ),
        }
    }
    fn byte_list(v: Option<&Json>) -> Vec<u8> {
        v.and_then(Json::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|b| b.as_f64().expect("byte") as u8)
                    .collect()
            })
            .unwrap_or_default()
    }
    fn spec_bytes(v: &Json) -> Vec<u8> {
        if let Some(t) = v.get("text") {
            return t.as_str().expect("text").as_bytes().to_vec();
        }
        if v.get("bytes").is_some() {
            return byte_list(v.get("bytes"));
        }
        let mut out = byte_list(v.get("prefix"));
        if v.get("fill").is_some() {
            out.extend(std::iter::repeat_n(
                num(v, "fill") as u8,
                num(v, "count") as usize,
            ));
            out.extend(byte_list(v.get("suffix")));
        } else {
            out.extend(
                text(v, "repeat")
                    .repeat(num(v, "count") as usize)
                    .into_bytes(),
            );
        }
        out
    }
    /// `actual` is the text an output describes: inline, or by length, size and digest.
    fn same_text(context: &str, actual: &str, expected: &Json) {
        if let Some(t) = expected.get("text") {
            assert_eq!(actual, t.as_str().expect("text"), "{context}");
            return;
        }
        assert_eq!(
            actual.encode_utf16().count(),
            num(expected, "length") as usize,
            "{context}: UTF-16 length"
        );
        assert_eq!(
            actual.len(),
            num(expected, "size") as usize,
            "{context}: size"
        );
        assert_eq!(fnv1a(actual), text(expected, "digest"), "{context}: digest");
    }
    /// The UTF-8 offset of UTF-16 offset `units` in `model`; past the end by the excess.
    fn utf8_offset(model: &str, units: usize) -> usize {
        let mut count = 0;
        for (at, c) in model.char_indices() {
            if count >= units {
                assert_eq!(count, units, "fixture offset inside a surrogate pair");
                return at;
            }
            count += c.len_utf16();
        }
        assert!(units >= count, "fixture offset inside a surrogate pair");
        model.len() + (units - count)
    }
    /// A fixture change `[offset, length, text]` in UTF-16 units of `model`.
    fn change(model: &str, v: &Json) -> TextChange {
        let items = v.as_array().expect("change");
        let offset = items[0].as_f64().expect("offset") as usize;
        let length = items[1].as_f64().expect("length") as usize;
        let start = utf8_offset(model, offset);
        let end = utf8_offset(model, offset + length);
        TextChange::new(start, end - start, items[2].as_str().expect("text"))
    }

    #[test]
    fn limits_messages_names_and_languages_match() {
        let f = fixture("documents.json");
        let limits = get(&f, "limits");
        assert_eq!(num(limits, "document") as usize, document::DOCUMENT_LIMIT);
        assert_eq!(num(limits, "count") as usize, document::SESSION_COUNT);
        assert_eq!(num(limits, "bytes") as usize, document::SESSION_BYTES);
        assert_eq!(num(limits, "historyBytes") as u64, history::HISTORY_BYTES);
        assert_eq!(
            num(limits, "historyVersions") as u64,
            history::HISTORY_VERSIONS
        );
        let labels: Vec<&str> = array(&f, "languages")
            .iter()
            .map(|l| l.as_str().expect("label"))
            .collect();
        let ours: Vec<&str> = DOCUMENT_LANGUAGES
            .iter()
            .map(|l| crate::pt(l.label()))
            .collect();
        assert_eq!(labels, ours);
        for message in array(&f, "messages") {
            let code = DocumentError::parse(text(message, "code")).expect("known code");
            assert_eq!(
                crate::pt(code.message()),
                text(message, "error"),
                "{}",
                code.code()
            );
        }
        for (index, name) in array(&f, "untitled").iter().enumerate() {
            match name.as_str() {
                Some(name) => {
                    assert!(session::admits_untitled(index).is_ok());
                    assert_eq!(crate::pt_text(&session::untitled_name(index + 1)), name);
                }
                None => {
                    assert_eq!(text(name, "code"), "limit");
                    assert_eq!(session::admits_untitled(index), Err(DocumentError::Limit));
                }
            }
        }
        for case in array(&f, "language") {
            let items = case.as_array().expect("pair");
            let name = items[0].as_str().expect("name");
            assert_eq!(
                crate::pt(document::document_language(name).label()),
                items[1].as_str().expect("label"),
                "{name:?}"
            );
        }
    }

    #[test]
    fn decoding_and_saving_match() {
        let f = fixture("documents.json");
        let decode = array(&f, "decode");
        for (index, case) in decode.iter().enumerate() {
            let bytes = spec_bytes(get(case, "input"));
            let context = format!("decode {index} ({} bytes)", bytes.len());
            let expected = get(case, "expected");
            match codec::decode(&bytes) {
                Ok(decoded) => {
                    assert!(flag(expected, "ok"), "{context}: accepted");
                    assert_eq!(decoded.bom, flag(expected, "bom"), "{context}: bom");
                    same_text(&context, &decoded.text, expected);
                }
                Err(error) => {
                    assert!(!flag(expected, "ok"), "{context}: refused with {error:?}");
                    assert_eq!(error.code(), text(expected, "code"), "{context}");
                }
            }
        }
        let save = array(&f, "save");
        for (index, case) in save.iter().enumerate() {
            let draft = spec_text(get(case, "text"));
            let bom = flag(case, "bom");
            let context = format!("save {index} ({} bytes, bom {bom})", draft.len());
            let expected = get(case, "expected");
            match codec::encode(&draft, bom) {
                Ok(bytes) => {
                    assert!(flag(expected, "ok"), "{context}: written");
                    assert_eq!(bytes.len(), num(expected, "written") as usize, "{context}");
                    assert_eq!(bytes.starts_with(&codec::BOM), flag(expected, "bom"));
                    let written = codec::decode(&bytes).expect("written bytes decode");
                    same_text(&context, &written.text, expected);
                }
                Err(error) => {
                    assert!(!flag(expected, "ok"), "{context}: refused with {error:?}");
                    assert_eq!(error.code(), text(expected, "code"), "{context}");
                }
            }
        }
        assert!(decode.len() >= 80 && save.len() >= 30);
    }

    #[test]
    fn endings_patterns_and_cursors_match() {
        let f = fixture("documents.json");
        for case in array(&f, "eol") {
            let exact = text(case, "text");
            assert_eq!(
                crate::pt(eol::document_eol(exact).label()),
                text(case, "eol"),
                "{exact:?}"
            );
            assert_eq!(eol::editor_text(exact), text(case, "model"), "{exact:?}");
            assert_eq!(
                eol::model_endings(exact),
                text(case, "endings"),
                "{exact:?}"
            );
        }
        for case in array(&f, "patterns") {
            let items = case.as_array().expect("triple");
            let (model, pattern) = (items[0].as_str().unwrap(), items[1].as_str().unwrap());
            assert_eq!(
                eol::apply_model_endings(model, pattern),
                items[2].as_str().unwrap(),
                "{model:?} {pattern:?}"
            );
        }
        let mut positions = 0;
        for case in array(&f, "cursor") {
            let exact = text(case, "text");
            let model = eol::editor_text(exact);
            let boundaries: Vec<usize> = std::iter::once(0)
                .chain(model.chars().scan(0, |units, c| {
                    *units += c.len_utf16();
                    Some(*units)
                }))
                .collect();
            for item in array(case, "positions") {
                let p = item.as_array().expect("position");
                let offset = p[0].as_f64().unwrap() as usize;
                let expected = (
                    p[1].as_f64().unwrap() as usize,
                    p[2].as_f64().unwrap() as usize,
                );
                let at = status::document_cursor(exact, offset);
                assert_eq!((at.line, at.column), expected, "{exact:?} at {offset}");
                if boundaries.contains(&offset) {
                    let native = status::cursor_at(&model, utf8_offset(&model, offset));
                    assert_eq!(
                        (native.line, native.column),
                        expected,
                        "{exact:?} at {offset}"
                    );
                }
                positions += 1;
            }
        }
        assert!(positions >= 150, "{positions} positions");
    }

    #[test]
    fn editor_text_and_simultaneous_changes_match() {
        let f = fixture("documents.json");
        let editor = array(&f, "editorText");
        for case in editor {
            let (previous, next) = (text(case, "previous"), text(case, "next"));
            assert_eq!(
                apply_editor_text(previous, next),
                text(case, "expected"),
                "{previous:?} -> {next:?}"
            );
        }
        let changes = array(&f, "changes");
        let mut refused = 0;
        for (index, case) in changes.iter().enumerate() {
            let previous = text(case, "previous");
            let model = eol::editor_text(previous);
            let list: Vec<TextChange> = array(case, "changes")
                .iter()
                .map(|c| change(&model, c))
                .collect();
            let result = apply_document_changes(previous, &list, text(case, "fallback"));
            match get(case, "expected") {
                Json::Null => {
                    assert!(result.is_err(), "change {index}: accepted {result:?}");
                    refused += 1;
                }
                expected => assert_eq!(
                    result.as_deref(),
                    Ok(expected.as_str().expect("text")),
                    "change {index}: {previous:?} {list:?}"
                ),
            }
        }
        assert!(editor.len() >= 150 && changes.len() >= 200 && refused >= 4);
    }

    #[test]
    fn history_budgets_match() {
        let f = fixture("documents.json");
        let mut ops = 0;
        for case in array(&f, "budgets") {
            let (bytes, versions) = (num(case, "bytes") as i64, num(case, "versions") as i64);
            let budget = history::DocumentHistoryBudget::new(bytes, versions);
            if !flag(case, "valid") {
                assert!(budget.is_err(), "{bytes}/{versions} accepted");
                continue;
            }
            let mut budget = budget.unwrap_or_else(|_| panic!("{bytes}/{versions} refused"));
            for op in array(case, "script") {
                let items = op.as_array().expect("op");
                let (name, id) = (items[0].as_str().unwrap(), items[1].as_str().unwrap());
                let context = format!("{bytes}/{versions}: {}", op.stringify());
                match name {
                    "release" => budget.release(id),
                    _ => {
                        let value = items[2].as_f64().unwrap() as i64;
                        let result = if name == "retain" {
                            budget.retain(id, value)
                        } else {
                            budget.fits(id, value)
                        };
                        assert_eq!(result, items[3].as_bool().unwrap(), "{context}");
                    }
                }
                ops += 1;
            }
        }
        assert!(ops >= 150, "{ops} operations");
    }

    #[test]
    fn draft_acceptance_matches() {
        let f = fixture("documents.json");
        for (index, case) in array(&f, "accept").iter().enumerate() {
            let disk = spec_text(get(case, "disk"));
            let value = spec_text(get(case, "value"));
            let bom = flag(case, "bom");
            let proposed = session::restore_disk_text(&value, &disk);
            let accepted = session::accepts_draft(proposed, bom, 0);
            let context = format!("accept {index}");
            assert_eq!(accepted, flag(case, "accepted"), "{context}");
            let draft = if accepted { proposed } else { disk.as_str() };
            same_text(&context, draft, case);
            assert_eq!(draft != disk, flag(case, "dirty"), "{context}: dirty");
            match get(case, "error") {
                Json::Null => assert!(accepted, "{context}"),
                error => assert_eq!(
                    error.as_str(),
                    Some(crate::pt(session::DRAFT_REFUSED)),
                    "{context}"
                ),
            }
        }
    }

    /// One state of the replayed model: its LF text, alternative version id and the change
    /// (UTF-8, in the previous state's coordinates) that produced it.
    struct State {
        model: String,
        id: u64,
        change: Option<TextChange>,
    }

    #[test]
    fn draft_sequences_match() {
        let f = fixture("documents.json");
        let (mut steps, mut known, mut refused) = (0, 0, 0);
        for (index, script) in array(&f, "drafts").iter().enumerate() {
            let disk = spec_text(get(script, "disk"));
            let bom = flag(script, "bom");
            let mut states = vec![State {
                model: eol::editor_text(&disk).into_owned(),
                id: 1,
                change: None,
            }];
            let (mut at, mut issued) = (0, 1);
            let mut exact = disk.clone();
            let mut ledger = EndingsLedger::new(1, &disk);
            for (number, step) in array(script, "steps").iter().enumerate() {
                let context = format!("draft {index} step {number}");
                let kind = text(step, "kind");
                if step.get("skipped").is_some() {
                    assert!(
                        (kind == "undo" && at == 0) || (kind == "redo" && at + 1 == states.len()),
                        "{context}: skipped"
                    );
                    continue;
                }
                let (change, model_step) = match kind {
                    "edit" => {
                        let model = &states[at].model;
                        let change = change(model, get(step, "change"));
                        let next = format!(
                            "{}{}{}",
                            &model[..change.offset],
                            eol::editor_text(&change.text),
                            &model[change.offset + change.length..]
                        );
                        states.truncate(at + 1);
                        issued += 1;
                        states.push(State {
                            model: next,
                            id: issued,
                            change: Some(change.clone()),
                        });
                        at += 1;
                        (change, ModelStep::Edit)
                    }
                    "undo" => {
                        let forward = states[at].change.clone().expect("forward change");
                        let before = &states[at - 1].model;
                        at -= 1;
                        let inverse = TextChange::new(
                            forward.offset,
                            eol::editor_text(&forward.text).len(),
                            &before[forward.offset..forward.offset + forward.length],
                        );
                        (inverse, ModelStep::Undo)
                    }
                    _ => {
                        at += 1;
                        let forward = states[at].change.clone().expect("forward change");
                        (forward, ModelStep::Redo)
                    }
                };
                let version = states[at].id;
                assert_eq!(version, num(step, "version") as u64, "{context}: version");
                let candidate = ledger
                    .candidate(
                        &exact,
                        &disk,
                        &[change],
                        model_step,
                        version,
                        &states[at].model,
                    )
                    .unwrap_or_else(|_| panic!("{context}: invalid change"));
                known += usize::from(candidate.known);
                let proposed = session::restore_disk_text(&candidate.text, &disk);
                let accepted = session::accepts_draft(proposed, bom, 0);
                assert_eq!(accepted, flag(step, "accepted"), "{context}: accepted");
                if accepted {
                    exact = proposed.to_owned();
                    ledger.record(version, &exact);
                } else {
                    // The presentation undoes the refused change; it stays redoable.
                    at -= 1;
                    refused += 1;
                }
                same_text(&context, &exact, step);
                assert_eq!(exact != disk, flag(step, "dirty"), "{context}: dirty");
                steps += 1;
            }
        }
        assert!(
            steps >= 200 && known >= 30 && refused >= 5,
            "{steps} {known} {refused}"
        );
    }
}

/// Editor groups against `groups.json`: `EditorGroups` scripts, tab arrangement validation,
/// the tab arrangement mapping and the editor session's group and tab operations replayed
/// through the plan/apply API by a host that models the document store, the "Organizar abas"
/// menu and the divider geometry.
mod groups {
    use geppio_core::document::groups::{
        Close, CloseScope, DividerKey, EditorGroups, Focus, MenuItem, Side, SplitGeometry,
        TabArrangement, close_tabs_feedback, map_tab_arrangement, tab_actions,
        valid_tab_arrangement,
    };
    use geppio_core::json::{Json, JsonObject};

    use super::{array, fixture, get, num, text};

    fn side(v: &Json) -> Side {
        Side::from_index(v.as_f64().expect("side") as usize).expect("0 or 1")
    }
    fn id(v: &Json) -> String {
        v.as_str().expect("id").to_owned()
    }
    fn opt(v: &Json) -> Option<String> {
        v.as_str().map(str::to_owned)
    }
    fn ids(v: &Json) -> Vec<String> {
        v.as_array().expect("ids").iter().map(id).collect()
    }
    fn arrangement(v: &Json) -> TabArrangement<String> {
        let sides = array(v, "sides");
        let selected = array(v, "selected");
        TabArrangement {
            split: get(v, "split").as_bool().expect("split"),
            active: side(get(v, "active")),
            sides: [ids(&sides[0]), ids(&sides[1])],
            selected: [opt(&selected[0]), opt(&selected[1])],
            pinned: ids(get(v, "pinned")),
        }
    }
    fn snapshot(groups: &EditorGroups<String>) -> String {
        groups
            .snapshot()
            .to_json(|s| Json::from(s.as_str()))
            .stringify()
    }
    fn menu(items: &[MenuItem; 6]) -> String {
        Json::Array(
            items
                .iter()
                .map(|i| {
                    Json::Array(vec![
                        crate::pt(i.label).into(),
                        i.enabled.into(),
                        crate::pt(i.title).into(),
                    ])
                })
                .collect(),
        )
        .stringify()
    }

    #[test]
    fn group_scripts_match() {
        let f = fixture("groups.json");
        let mut count = 0;
        for (s, script) in array(&f, "scripts").iter().enumerate() {
            let mut groups = EditorGroups::<String>::new();
            for (n, op) in script.as_array().expect("ops").iter().enumerate() {
                let op = op.as_array().expect("op");
                let context = format!("script {s} op {n}: {}", Json::Array(op.clone()).stringify());
                match op[0].as_str().expect("name") {
                    "sync" => groups.sync(&ids(&op[1]), opt(&op[2]).as_ref()),
                    "reorder" => {
                        let index = op[3].as_f64().expect("index");
                        let moved = index >= 0.0
                            && groups.reorder(side(&op[1]), &id(&op[2]), index as usize);
                        assert_eq!(Json::Bool(moved), op[4], "{context}");
                    }
                    "remove" => groups.remove(side(&op[1]), &id(&op[2])),
                    "send" => groups.send(&id(&op[1]), op[2].as_bool().expect("move")),
                    "merge" => groups.merge(),
                    "pin" => groups.toggle_pin(&id(&op[1])),
                    "restore" => groups.restore(&arrangement(&op[1])),
                    "active" => groups.active = side(&op[1]),
                    other => panic!("{other}"),
                }
                assert_eq!(
                    snapshot(&groups),
                    op.last().unwrap().stringify(),
                    "{context}"
                );
                count += 1;
            }
        }
        assert!(count >= 700, "{count}");
    }

    #[test]
    fn arrangements_validate_and_map_as_recorded() {
        let f = fixture("groups.json");
        for (index, case) in array(&f, "arrangements").iter().enumerate() {
            let value = get(case, "value");
            let available = array(case, "available");
            let valid = if available.iter().all(|a| a.as_str().is_some()) {
                let names: Vec<String> = available.iter().map(id).collect();
                valid_tab_arrangement(value, &names, |j| j.as_str().map(str::to_owned)).is_some()
            } else {
                let numbers: Vec<f64> = available.iter().map(|a| a.as_f64().unwrap()).collect();
                valid_tab_arrangement(value, &numbers, Json::as_f64).is_some()
            };
            assert_eq!(
                Json::Bool(valid),
                *get(case, "valid"),
                "case {index}: {}",
                value.stringify()
            );
        }
        for (index, case) in array(&f, "mapped").iter().enumerate() {
            let input = arrangement(get(case, "input"));
            let mapping: Vec<(String, String)> = array(case, "mapping")
                .iter()
                .map(|pair| {
                    let pair = pair.as_array().unwrap();
                    (id(&pair[0]), id(&pair[1]))
                })
                .collect();
            let all = ids(get(case, "all"));
            let output = map_tab_arrangement(
                &input,
                |a| mapping.iter().find(|(k, _)| k == a).map(|(_, v)| v.clone()),
                &all,
            );
            assert_eq!(
                output.to_json(|s| Json::from(s.as_str())).stringify(),
                get(case, "output").stringify(),
                "mapped {index}"
            );
        }
    }

    /// The host side of `EditorSession` over the document store: the open ids in
    /// opening order, the store's active document, the session's document and the notice.
    #[derive(Default)]
    struct Host {
        ids: Vec<String>,
        active: Option<String>,
        current: Option<String>,
        groups: EditorGroups<String>,
        canceled: Vec<String>,
        untitled: usize,
        notice: Option<geppio_i18n::Text>,
    }

    impl Host {
        fn create(&mut self) -> bool {
            self.untitled += 1;
            let name = format!("Sem título {}", self.untitled);
            self.ids.push(name.clone());
            self.active = Some(name.clone());
            self.notice = None;
            self.groups.sync(&self.ids, Some(&name));
            self.current = Some(name);
            true
        }
        fn focus(&mut self, plan: Option<Focus<String>>) -> bool {
            let Some(focus) = plan else { return false };
            if focus.activate {
                // `run('activate')`: the store activates it.
                self.active = focus.id.clone();
                self.notice = None;
            }
            self.groups.apply_focus(&focus, &self.ids);
            self.current = focus.id;
            true
        }
        fn close(&mut self, side: Side, id: Option<String>) -> bool {
            match self.groups.plan_close(side, id) {
                None => false,
                Some(Close::Release { side, id, then }) => {
                    self.notice = None;
                    if self.canceled.contains(&id) {
                        // A canceled decision keeps the document; `run` still views the
                        // session's document.
                        let current = self.current.clone();
                        self.groups.apply_release(&self.ids, current.as_ref());
                        return false;
                    }
                    let index = self.ids.iter().position(|x| *x == id).unwrap();
                    self.ids.remove(index);
                    if self.active.as_ref() == Some(&id) {
                        self.active = index
                            .checked_sub(1)
                            .map_or(self.ids.first(), |i| self.ids.get(i))
                            .cloned();
                    }
                    let active = self.active.clone();
                    self.groups.apply_release(&self.ids, active.as_ref());
                    self.current = active;
                    match then {
                        Some(next) if self.ids.contains(&next) => {
                            let plan =
                                self.groups
                                    .plan_focus(side, Some(next), self.current.as_ref());
                            self.focus(plan)
                        }
                        _ => true,
                    }
                }
                Some(Close::Occurrence { side, id, focus }) => {
                    if let Some((to, tab)) = focus {
                        let plan = self.groups.plan_focus(to, Some(tab), self.current.as_ref());
                        if !self.focus(plan) {
                            return false;
                        }
                    }
                    let current = self.current.clone();
                    self.groups
                        .apply_occurrence(side, &id, &self.ids, current.as_ref());
                    true
                }
            }
        }
        fn close_tabs(&mut self, scope: CloseScope) -> bool {
            let plan = self.groups.plan_close_tabs(scope);
            let (mut closed, mut stopped) = (0, false);
            for (side, id) in &plan {
                let done = self.close(*side, Some(id.clone()));
                if !self.groups.group(*side).tabs.contains(id) {
                    closed += 1;
                }
                if !done {
                    stopped = true;
                    break;
                }
            }
            self.notice = Some(close_tabs_feedback(
                closed,
                plan.len(),
                stopped,
                self.notice.as_ref(),
            ));
            !stopped
        }
        fn merge(&mut self) {
            let plan = self.groups.plan_merge(self.current.as_ref());
            if plan.activate {
                self.active = plan.selected.clone();
                self.notice = None;
            }
            self.groups.apply_merge(&plan, &self.ids);
            self.current = plan.selected;
        }
    }

    #[test]
    fn session_operations_match() {
        let f = fixture("groups.json");
        let mut steps = 0;
        for (s, session) in array(&f, "sessions").iter().enumerate() {
            let mut host = Host::default();
            for (n, step) in session.as_array().expect("steps").iter().enumerate() {
                let op = get(step, "op");
                let context = format!("session {s} step {n}: {}", op.stringify());
                let explicit = |key: &str| op.get(key).map(opt);
                let result: Json = match text(op, "kind") {
                    "create" => host.create().into(),
                    "focus" => {
                        let side = side(get(op, "side"));
                        let current = host.current.clone();
                        let plan = match explicit("id") {
                            None => host.groups.plan_focus_selected(side, current.as_ref()),
                            Some(id) => host.groups.plan_focus(side, id, current.as_ref()),
                        };
                        host.focus(plan).into()
                    }
                    "close" => host
                        .close(side(get(op, "side")), explicit("id").flatten())
                        .into(),
                    "closeTabs" => host
                        .close_tabs(match text(op, "scope") {
                            "others" => CloseScope::Others,
                            "group" => CloseScope::Group,
                            _ => CloseScope::All,
                        })
                        .into(),
                    "pin" => {
                        let current = host.current.clone();
                        host.groups
                            .pin(&id(get(op, "id")), &host.ids, current.as_ref());
                        Json::Null
                    }
                    "reorder" => {
                        let index = num(op, "index");
                        let current = host.current.clone();
                        (index >= 0.0
                            && host.groups.move_tab(
                                side(get(op, "side")),
                                &id(get(op, "id")),
                                index as usize,
                                &host.ids,
                                current.as_ref(),
                            ))
                        .into()
                    }
                    "send" => {
                        let current = host.current.clone();
                        host.groups.send_current(
                            get(op, "move").as_bool().unwrap(),
                            &host.ids,
                            current.as_ref(),
                        );
                        Json::Null
                    }
                    "merge" => {
                        host.merge();
                        Json::Null
                    }
                    "cancel" => {
                        let name = id(get(op, "id"));
                        match host.canceled.iter().position(|c| *c == name) {
                            Some(at) => {
                                host.canceled.remove(at);
                            }
                            None => host.canceled.push(name),
                        }
                        Json::Null
                    }
                    other => panic!("{other}"),
                };
                assert_eq!(result, *get(step, "result"), "{context}: result");
                assert_eq!(
                    host.current,
                    opt(get(step, "current")),
                    "{context}: current"
                );
                assert_eq!(
                    snapshot(&host.groups),
                    get(step, "arrangement").stringify(),
                    "{context}: arrangement"
                );
                assert_eq!(
                    menu(&tab_actions(&host.groups, false)),
                    get(step, "menu").stringify(),
                    "{context}: menu"
                );
                if let Some(notice) = step.get("notice") {
                    // A count of one now reads in the singular ("1 de 1 aba fechada.");
                    // the fixtures recorded the plural.
                    let recorded = opt(notice)
                        .map(|n| n.replace(" de 1 abas fechadas.", " de 1 aba fechada."));
                    assert_eq!(
                        host.notice.as_ref().map(crate::pt_text),
                        recorded,
                        "{context}: notice"
                    );
                }
                steps += 1;
            }
        }
        assert!(steps >= 700, "{steps}");
    }

    #[test]
    fn busy_menu_and_divider_match() {
        let f = fixture("groups.json");
        let mut groups = EditorGroups::<String>::new();
        let all = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        groups.sync(&all, Some(&all[1]));
        groups.toggle_pin(&all[0]);
        assert_eq!(
            menu(&tab_actions(&groups, true)),
            get(&f, "busyMenu").stringify()
        );
        for case in array(&f, "split") {
            let (width, ratio) = (num(case, "width"), num(case, "ratio"));
            let g = SplitGeometry::new(width, ratio);
            let context = format!("{width}x{ratio}");
            let ours = JsonObject::new()
                .with("usable", g.usable.into())
                .with("first", g.first.into())
                .with("valueMin", g.value_min.into())
                .with("valueMax", g.value_max.into())
                .with("valueNow", g.value_now.into());
            for key in ["usable", "first", "valueMin", "valueMax", "valueNow"] {
                assert_eq!(ours.get(key), case.get(key), "{context}: {key}");
            }
            let keys: Vec<Json> = [
                DividerKey::Left,
                DividerKey::Right,
                DividerKey::Home,
                DividerKey::End,
            ]
            .map(|k| g.key(k).into())
            .to_vec();
            assert_eq!(Json::Array(keys), *get(case, "keys"), "{context}: keys");
            let drags: Vec<Json> = [0.0, 4.0, 120.5, 400.0, 5000.0]
                .map(|offset| g.drag(offset).into())
                .to_vec();
            assert_eq!(Json::Array(drags), *get(case, "drags"), "{context}: drags");
        }
    }
}

/// Draft recovery against `recovery.json`: tokens, SHA-256, the file codec (byte-exact
/// encodings and every rejection), the coordinator scripts (request routing, storage outcomes,
/// tokens in order), the controls and the editor side's debounce and phase
/// machine replayed event by event with the recorded replies.
mod recovery {
    use std::collections::{BTreeMap, VecDeque};

    use geppio_core::digest::sha256_hex;
    use geppio_core::document::recovery::codec::{
        self, DraftGeneration, GenerationError, StoredDraft,
    };
    use geppio_core::document::recovery::controls::{control_label, notice, popover};
    use geppio_core::document::recovery::coordinator::{
        self, Captured, DraftRecovery, LiveDocument, Reconcile, RestoreTarget, Route, Step,
    };
    use geppio_core::document::recovery::editor::{
        Call, ConfigureAction, EditorFacts, EditorRecovery, ObservedTab, Phase, RecoveryView,
    };
    use geppio_core::document::recovery::storage::StorageError;
    use geppio_core::document::recovery::{Draft, RecoveryChoice, RecoveryStatus};
    use geppio_core::document::registry::DocumentId;
    use geppio_core::json::{Json, JsonObject};

    use super::{array, fixture, flag, fnv1a, get, num, text};
    use geppio_i18n::{Msg, Text, TextArg};

    std::thread_local! {
        /// The free-form texts of this thread's fixtures and the message each stands for.
        static STANDS_FOR: std::cell::RefCell<Vec<(Msg, String)>> = const {
            std::cell::RefCell::new(Vec::new())
        };
    }

    /// The message a fixture text stands for. The recorded storage replies and popover
    /// states carry free-form texts ("falhou", "x") that the model only passes on, so each
    /// distinct text is the message whose pt-BR text it is, or else a demonstration message
    /// set aside for it (recovery never shows one).
    fn msg_of(text: &str) -> Msg {
        if let Some(msg) = Msg::ALL.into_iter().find(|m| crate::pt(*m) == text) {
            return msg;
        }
        STANDS_FOR.with(|known| {
            let mut known = known.borrow_mut();
            if let Some((msg, _)) = known.iter().find(|(_, t)| t == text) {
                return *msg;
            }
            let msg = Msg::ALL
                .into_iter()
                .filter(|m| m.id().starts_with("demo."))
                .nth(known.len())
                .expect("a demonstration message for each free-form text");
            known.push((msg, text.to_owned()));
            msg
        })
    }
    /// The fixture text of a message: the free-form text it stands for, or its pt-BR text.
    fn text_of(msg: Msg) -> String {
        STANDS_FOR.with(|known| {
            known
                .borrow()
                .iter()
                .find(|(m, _)| *m == msg)
                .map_or_else(|| crate::pt(msg).to_owned(), |(_, t)| t.clone())
        })
    }

    fn token(n: u64) -> String {
        format!("00000000-0000-4000-8000-{n:012}")
    }
    fn spec_text(v: &Json) -> String {
        match v {
            Json::String(s) => s.clone(),
            _ => format!(
                "{}{}{}",
                v.get("prefix").and_then(Json::as_str).unwrap_or(""),
                text(v, "repeat").repeat(num(v, "count") as usize),
                v.get("suffix").and_then(Json::as_str).unwrap_or("")
            ),
        }
    }
    /// Short texts as themselves, long ones by UTF-16 length, size and FNV-1a.
    fn text_out(object: JsonObject, t: &str) -> JsonObject {
        let units = t.encode_utf16().count();
        if units <= 160 {
            object.with("text", t.into())
        } else {
            object
                .with("length", (units as f64).into())
                .with("size", (t.len() as f64).into())
                .with("digest", fnv1a(t).into())
        }
    }
    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
            .collect()
    }
    fn generation(spec: &Json) -> DraftGeneration {
        DraftGeneration {
            enabled: get(spec, "enabled").as_bool().expect("enabled"),
            records: array(spec, "records")
                .iter()
                .map(|r| StoredDraft {
                    key: text(r, "key").to_owned(),
                    version: text(r, "version").to_owned(),
                    name: text(r, "name").to_owned(),
                    bom: flag(r, "bom"),
                    text: spec_text(get(r, "text")),
                })
                .collect(),
        }
    }
    fn generation_out(g: &DraftGeneration) -> Json {
        let records = g
            .records
            .iter()
            .map(|r| {
                text_out(
                    JsonObject::new()
                        .with("key", r.key.as_str().into())
                        .with("version", r.version.as_str().into())
                        .with("name", r.name.as_str().into())
                        .with("bom", r.bom.into()),
                    &r.text,
                )
                .into()
            })
            .collect::<Vec<Json>>();
        JsonObject::new()
            .with("enabled", g.enabled.into())
            .with("records", records.into())
            .into()
    }
    fn status_out(s: &RecoveryStatus) -> Json {
        let choices = s
            .choices
            .iter()
            .map(|c| {
                Json::Array(vec![
                    c.key.as_str().into(),
                    c.name.as_str().into(),
                    c.bom.into(),
                ])
            })
            .collect::<Vec<Json>>();
        let mut object = JsonObject::new()
            .with("epoch", s.epoch.as_str().into())
            .with("enabled", s.enabled.into())
            .with("choices", choices.into())
            .with(
                "error",
                s.error
                    .map_or(Json::Null, |m| Json::from(text_of(m).as_str())),
            );
        if let Some(ids) = &s.stale_ids {
            object.insert(
                "staleIds",
                ids.iter()
                    .map(|id| (id.0 as f64).into())
                    .collect::<Vec<Json>>()
                    .into(),
            );
        }
        object.into()
    }
    fn parse_status(v: &Json) -> RecoveryStatus {
        RecoveryStatus {
            epoch: text(v, "epoch").to_owned(),
            enabled: flag(v, "enabled"),
            choices: array(v, "choices")
                .iter()
                .map(|c| {
                    let c = c.as_array().expect("choice");
                    RecoveryChoice {
                        key: c[0].as_str().unwrap().to_owned(),
                        name: c[1].as_str().unwrap().to_owned(),
                        bom: c[2].as_bool().unwrap(),
                    }
                })
                .collect(),
            error: v.get("error").and_then(Json::as_str).map(msg_of),
            stale_ids: v.get("staleIds").and_then(Json::as_array).map(|ids| {
                ids.iter()
                    .map(|id| DocumentId(id.as_f64().unwrap() as u64))
                    .collect()
            }),
        }
    }
    fn reply_of(v: &Json) -> Result<RecoveryStatus, ()> {
        match v {
            Json::String(s) if s == "reject" => Err(()),
            other => Ok(parse_status(other)),
        }
    }
    fn bytes_out(bytes: &[u8]) -> Json {
        if bytes.len() <= 4096 {
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            JsonObject::new().with("hex", hex.into()).into()
        } else {
            JsonObject::new()
                .with("size", (bytes.len() as f64).into())
                .with("sha256", sha256_hex(bytes).into())
                .into()
        }
    }
    fn parts(v: &Json) -> Vec<u8> {
        let mut out = Vec::new();
        for part in v.as_array().expect("parts") {
            if let Some(h) = part.get("hex") {
                out.extend(hex(h.as_str().unwrap()));
            } else if let Some(t) = part.get("text") {
                out.extend(t.as_str().unwrap().as_bytes());
            } else if part.get("fill").is_some() {
                out.extend(std::iter::repeat_n(
                    num(part, "fill") as u8,
                    num(part, "count") as usize,
                ));
            } else {
                out.extend((num(part, "u32") as u32).to_be_bytes());
            }
        }
        out
    }

    #[test]
    fn tokens_digests_and_the_file_codec_match() {
        let f = fixture("recovery.json");
        let limits = get(&f, "limits");
        assert_eq!(num(limits, "header") as usize, codec::HEADER_LIMIT);
        assert_eq!(num(limits, "file") as usize, codec::FILE_LIMIT);
        assert_eq!(text(limits, "name"), codec::RECOVERY_FILE);
        for pair in array(&f, "tokens") {
            let pair = pair.as_array().unwrap();
            assert_eq!(
                codec::document_token(pair[0].as_str().unwrap()),
                pair[1].as_bool().unwrap(),
                "{}",
                pair[0].stringify()
            );
        }
        for pair in array(&f, "digests") {
            let pair = pair.as_array().unwrap();
            assert_eq!(
                sha256_hex(&hex(pair[0].as_str().unwrap())),
                pair[1].as_str().unwrap()
            );
        }
        let encode = array(&f, "encode");
        for (index, case) in encode.iter().enumerate() {
            let context = format!("encode {index}");
            match codec::encode_generation(&generation(get(case, "spec"))) {
                Ok(bytes) => {
                    assert!(case.get("error").is_none(), "{context}: accepted");
                    let ours = bytes_out(&bytes);
                    for key in ["hex", "size", "sha256"] {
                        assert_eq!(ours.get(key), case.get(key), "{context}: {key}");
                    }
                }
                Err(error) => assert_eq!(
                    match error {
                        GenerationError::Quota => "quota",
                        GenerationError::Invalid => "invalid",
                    },
                    text(case, "error"),
                    "{context}"
                ),
            }
        }
        let mut rejected = 0;
        for (index, case) in array(&f, "decode").iter().enumerate() {
            let input = get(case, "input");
            let bytes = match input.get("encoded") {
                Some(i) => codec::encode_generation(&generation(get(
                    &encode[i.as_f64().unwrap() as usize],
                    "spec",
                )))
                .expect("a valid generation"),
                None => parts(get(input, "parts")),
            };
            let context = format!(
                "decode {index}: {}",
                input.stringify().chars().take(300).collect::<String>()
            );
            match codec::decode_generation(&bytes) {
                Ok(g) => {
                    assert!(flag(case, "ok"), "{context}: accepted");
                    let ours = generation_out(&g);
                    assert_eq!(ours.get("enabled"), case.get("enabled"), "{context}");
                    assert_eq!(ours.get("records"), case.get("records"), "{context}");
                }
                Err(_) => {
                    assert!(!flag(case, "ok"), "{context}: refused");
                    rejected += 1;
                }
            }
        }
        assert!(rejected >= 40, "{rejected}");
    }

    #[derive(Clone, Debug)]
    struct FakeDoc {
        id: u64,
        revision: u64,
        name: String,
        untitled: bool,
        bom: bool,
        text: String,
    }
    fn docs_of(v: &Json) -> Vec<FakeDoc> {
        v.as_array()
            .expect("docs")
            .iter()
            .map(|d| {
                let d = d.as_array().unwrap();
                FakeDoc {
                    id: d[0].as_f64().unwrap() as u64,
                    revision: d[1].as_f64().unwrap() as u64,
                    name: d[2].as_str().unwrap().to_owned(),
                    untitled: d[3].as_bool().unwrap(),
                    bom: d[4].as_bool().unwrap(),
                    text: d[5].as_str().unwrap().to_owned(),
                }
            })
            .collect()
    }
    fn live(docs: &[FakeDoc]) -> Vec<LiveDocument<'_>> {
        docs.iter()
            .map(|d| LiveDocument {
                id: DocumentId(d.id),
                revision: d.revision,
                name: &d.name,
                untitled: d.untitled,
                bom: d.bom,
                text: &d.text,
            })
            .collect()
    }
    fn drafts(v: &Json, spec: bool) -> Vec<Draft> {
        v.as_array()
            .expect("drafts")
            .iter()
            .map(|d| {
                let d = d.as_array().unwrap();
                Draft {
                    id: DocumentId(d[0].as_f64().unwrap() as u64),
                    revision: d[1].as_f64().unwrap() as u64,
                    text: if spec {
                        spec_text(&d[2])
                    } else {
                        d[2].as_str().unwrap().to_owned()
                    },
                }
            })
            .collect()
    }

    /// Finishes an operation as the scripted storage does, logging every call.
    fn finish(
        recovery: &mut DraftRecovery,
        step: Step,
        docs: &[LiveDocument],
        tokens: &mut dyn FnMut() -> String,
        storage: &mut VecDeque<String>,
        context: &str,
    ) -> RecoveryStatus {
        let write = match step {
            Step::Done(status) => return status,
            Step::Write(write) => write,
        };
        let logged = storage
            .pop_front()
            .unwrap_or_else(|| panic!("{context}: an unexpected write"));
        let outcome = match codec::encode_generation(write.generation()) {
            Err(GenerationError::Quota) => {
                assert_eq!(logged, "write:quota", "{context}");
                Err(StorageError::Quota)
            }
            Err(GenerationError::Invalid) => {
                assert_eq!(logged, "write:invalid", "{context}");
                Err(StorageError::Invalid)
            }
            Ok(_) => match logged.as_str() {
                "write:ok" if recovery.is_current(&write, docs) => Ok(()),
                "write:ok" | "write:stale" => Err(StorageError::Stale),
                "write:fail" => Err(StorageError::Invalid),
                other => panic!("{context}: {other}"),
            },
        };
        recovery.written(write, outcome, docs, tokens)
    }

    #[test]
    fn coordinator_scripts_match() {
        let f = fixture("recovery.json");
        let mut ops = 0;
        for scenario in array(&f, "coordinator") {
            let name = text(scenario, "name");
            let mut issued = 0u64;
            let mut tokens = move || {
                issued += 1;
                token(issued)
            };
            let loaded = match get(scenario, "loaded") {
                Json::Null => Err(codec::Invalid),
                spec => Ok(generation(spec)),
            };
            let mut recovery = DraftRecovery::new(
                tokens(),
                loaded,
                flag(scenario, "interrupted"),
                "Rascunho".into(),
            );
            let mut captures: BTreeMap<String, Captured> = BTreeMap::new();
            for (n, step) in array(scenario, "steps").iter().enumerate() {
                let op = text(step, "op");
                let context = format!("{name} step {n} ({op})");
                let mut storage: VecDeque<String> = step
                    .get("storage")
                    .and_then(Json::as_array)
                    .map(|s| s.iter().map(|e| e.as_str().unwrap().to_owned()).collect())
                    .unwrap_or_default();
                let mut docs = step.get("docs").map(docs_of).unwrap_or_default();
                let reply: Option<Json> = match op {
                    "start" => {
                        assert_eq!(
                            status_out(&recovery.status()),
                            *get(step, "status"),
                            "{context}"
                        );
                        continue;
                    }
                    "note" => continue,
                    "capture" => {
                        captures.insert(text(step, "name").to_owned(), recovery.capture());
                        continue;
                    }
                    "revoke" => {
                        recovery.revoke(tokens());
                        assert_eq!(recovery.epoch(), text(step, "epoch"), "{context}");
                        continue;
                    }
                    "snapshot" => {
                        let epoch = match text(step, "epoch") {
                            "current" => recovery.epoch().to_owned(),
                            other => other.to_owned(),
                        };
                        let live = live(&docs);
                        let result = recovery.snapshot(
                            &epoch,
                            num(step, "sequence") as u64,
                            drafts(get(step, "drafts"), true),
                            &live,
                            &mut tokens,
                        );
                        Some(status_out(&finish(
                            &mut recovery,
                            result,
                            &live,
                            &mut tokens,
                            &mut storage,
                            &context,
                        )))
                    }
                    "retire" => {
                        let ids: Vec<DocumentId> = array(step, "ids")
                            .iter()
                            .map(|i| DocumentId(i.as_f64().unwrap() as u64))
                            .collect();
                        let live = live(&docs);
                        let result = recovery.retire(
                            &ids,
                            &captures[text(step, "captured")],
                            &drafts(get(step, "resolved"), false),
                            &live,
                        );
                        finish(
                            &mut recovery,
                            result,
                            &live,
                            &mut tokens,
                            &mut storage,
                            &context,
                        );
                        None
                    }
                    "restore" => {
                        let expected = get(step, "reply");
                        let epoch = match text(step, "epoch") {
                            "current" => recovery.epoch().to_owned(),
                            other => other.to_owned(),
                        };
                        // The documents before the restoration: without the one it created.
                        if let Some(Json::Array(_)) =
                            expected.get("target").and_then(|t| t.get("create"))
                        {
                            let created = num(expected, "id") as u64;
                            docs.retain(|d| d.id != created);
                        }
                        let live = live(&docs);
                        match recovery.restore(&epoch, text(step, "key"), &live) {
                            Err(_) => {
                                assert_eq!(expected.as_str(), Some("stale"), "{context}");
                            }
                            Ok(restore) => {
                                let id = num(expected, "id") as u64;
                                let target = get(expected, "target");
                                match &restore.target {
                                    RestoreTarget::Activate(DocumentId(at)) => {
                                        assert_eq!(
                                            target.get("activate").and_then(Json::as_f64),
                                            Some(*at as f64),
                                            "{context}"
                                        );
                                        assert_eq!(*at, id, "{context}");
                                    }
                                    RestoreTarget::Create { name, bom } => {
                                        let create = array(target, "create");
                                        assert_eq!(
                                            create[0].as_str(),
                                            Some(name.as_str()),
                                            "{context}"
                                        );
                                        assert_eq!(create[1].as_bool(), Some(*bom), "{context}");
                                    }
                                }
                                assert_eq!(restore.text, text(expected, "text"), "{context}");
                                recovery.restored(&restore, DocumentId(id));
                            }
                        }
                        None
                    }
                    "configure" | "clear" => {
                        let epoch = recovery.epoch().to_owned();
                        let live = live(&docs);
                        let route = if op == "clear" {
                            recovery.route_clear(&epoch)
                        } else {
                            recovery.route_configure(&epoch, flag(step, "enabled"))
                        };
                        let status = match route {
                            None => coordinator::expired(),
                            Some(Route::Reconcile) => match recovery.reconcile(&epoch) {
                                Reconcile::Done(status) => status,
                                Reconcile::Storage(inspect) => {
                                    let logged = storage.pop_front().expect("a reconciliation");
                                    let result = match logged.as_str() {
                                        "reconcile:expected" => Ok(inspect.expected.clone()),
                                        "reconcile:attempted" => Ok(inspect
                                            .attempted
                                            .clone()
                                            .unwrap_or_else(|| inspect.expected.clone())),
                                        "reconcile:fail" => Err(StorageError::Invalid),
                                        other => panic!("{context}: {other}"),
                                    };
                                    let next =
                                        recovery.inspected(inspect, result, &live, &mut tokens);
                                    finish(
                                        &mut recovery,
                                        next,
                                        &live,
                                        &mut tokens,
                                        &mut storage,
                                        &context,
                                    )
                                }
                            },
                            Some(Route::Confirm { enabled }) => {
                                if flag(step, "confirm") {
                                    let next = recovery.reset(&epoch, enabled, &live);
                                    finish(
                                        &mut recovery,
                                        next,
                                        &live,
                                        &mut tokens,
                                        &mut storage,
                                        &context,
                                    )
                                } else {
                                    recovery.status()
                                }
                            }
                            Some(Route::Reset { enabled }) => {
                                let next = recovery.reset(&epoch, enabled, &live);
                                finish(
                                    &mut recovery,
                                    next,
                                    &live,
                                    &mut tokens,
                                    &mut storage,
                                    &context,
                                )
                            }
                        };
                        Some(status_out(&status))
                    }
                    other => panic!("{context}: {other}"),
                };
                assert!(
                    storage.is_empty(),
                    "{context}: storage calls left {storage:?}"
                );
                if let Some(reply) = reply {
                    assert_eq!(reply, *get(step, "reply"), "{context}: reply");
                }
                assert_eq!(
                    status_out(&recovery.status()),
                    *get(step, "status"),
                    "{context}: status"
                );
                assert_eq!(
                    generation_out(recovery.data()),
                    *get(step, "data"),
                    "{context}: data"
                );
                ops += 1;
            }
        }
        assert!(ops >= 45, "{ops}");
    }

    fn phase(key: &str) -> Phase {
        [
            Phase::Loading,
            Phase::Ready,
            Phase::Pending,
            Phase::Confirmed,
            Phase::Failed,
        ]
        .into_iter()
        .find(|p| p.key() == key)
        .expect("a phase")
    }
    fn button(label: &Text, disabled: bool, title: Option<&TextArg>) -> Json {
        Json::Array(vec![
            crate::pt_text(label).as_str().into(),
            disabled.into(),
            title.map_or(Json::Null, |t| Json::from(crate::pt_arg(t).as_str())),
        ])
    }

    #[test]
    fn control_labels_and_popovers_match() {
        let f = fixture("recovery.json");
        for (index, case) in array(&f, "controls").iter().enumerate() {
            let status = match get(case, "status") {
                Json::Null => None,
                s => Some(parse_status(s)),
            };
            let phase = phase(text(case, "phase"));
            let context = format!("controls {index}");
            for p in array(case, "popovers") {
                let view = RecoveryView {
                    status: status.clone(),
                    phase,
                    message: p.get("message").and_then(Json::as_str).map(msg_of),
                    busy: flag(p, "busy"),
                };
                assert_eq!(
                    crate::pt_text(&control_label(&view)),
                    text(case, "label"),
                    "{context}"
                );
                let (blocked, full) = (flag(p, "blocked"), flag(p, "full"));
                let ours = popover(&view, blocked, full);
                assert_eq!(
                    ours.message.map(text_of).as_deref(),
                    p.get("message").and_then(Json::as_str),
                    "{context}"
                );
                assert_eq!(
                    ours.hint.map(text_of).as_deref(),
                    p.get("hint").and_then(Json::as_str),
                    "{context}"
                );
                let choices = ours
                    .choices
                    .iter()
                    .map(|c| button(&c.button.label, !c.button.enabled, c.button.title.as_ref()))
                    .collect::<Vec<Json>>();
                assert_eq!(
                    Json::Array(choices),
                    *get(p, "choices"),
                    "{context}: choices"
                );
                assert_eq!(ours.later.is_some(), flag(p, "later"), "{context}: later");
                for (ours, key) in [(&ours.toggle, "toggle"), (&ours.clear, "clear")] {
                    assert_eq!(
                        button(&ours.label, !ours.enabled, ours.title.as_ref()),
                        *get(p, key),
                        "{context}: {key}"
                    );
                }
                let retry = ours.retry.map_or(Json::Null, |r| {
                    Json::Array(vec![
                        crate::pt_text(&r.label).as_str().into(),
                        (!r.enabled).into(),
                    ])
                });
                assert_eq!(retry, *get(p, "retry"), "{context}: retry");
                let note = notice(&view, blocked).map_or(Json::Null, |n| {
                    button(&n.label, !n.enabled, n.title.as_ref())
                });
                assert_eq!(note, *get(p, "notice"), "{context}: notice");
            }
        }
    }

    #[derive(Clone, Debug)]
    struct Tab {
        id: u64,
        revision: u64,
        untitled: bool,
        text: String,
        disk: String,
    }

    /// The fake editor and host of the recorded scenario.
    struct EditorHost {
        tabs: Vec<Tab>,
        disk_version: u64,
        busy: bool,
        connected: bool,
        now: u64,
        revisions: u64,
        held: VecDeque<(Call, Json)>,
        feedback: Vec<Msg>,
    }

    impl EditorHost {
        fn observed(&self) -> Vec<ObservedTab<'_>> {
            self.tabs
                .iter()
                .map(|t| ObservedTab {
                    id: DocumentId(t.id),
                    revision: t.revision,
                    untitled: t.untitled,
                    text: &t.text,
                    disk: &t.disk,
                    detached: false,
                })
                .collect()
        }
        fn with_facts<R>(&self, run: impl FnOnce(&EditorFacts) -> R) -> R {
            let tabs = self.observed();
            run(&EditorFacts {
                tabs: &tabs,
                disk_version: self.disk_version,
                busy: self.busy,
                locked: false,
            })
        }
        fn observe(&self, machine: &mut EditorRecovery) -> Option<Call> {
            if !self.connected {
                return None;
            }
            self.with_facts(|facts| machine.observe(facts, self.now))
        }
    }

    fn drafts_out(drafts: &[Draft]) -> Json {
        Json::Array(
            drafts
                .iter()
                .map(|d| {
                    Json::Array(vec![
                        (d.id.0 as f64).into(),
                        (d.revision as f64).into(),
                        d.text.as_str().into(),
                    ])
                })
                .collect(),
        )
    }

    /// Answers `call` and everything it leads to with the logged replies.
    fn dispatch(
        machine: &mut EditorRecovery,
        host: &mut EditorHost,
        call: Option<Call>,
        logged: &mut VecDeque<Json>,
        context: &str,
    ) {
        let mut queue: VecDeque<Call> = call.into_iter().collect();
        while let Some(call) = queue.pop_front() {
            let entry = logged
                .pop_front()
                .unwrap_or_else(|| panic!("{context}: an unexpected call {call:?}"));
            let op = text(&entry, "op");
            let reply = entry.get("reply").cloned().unwrap_or(Json::Null);
            let next = match call {
                Call::Read(ticket) => {
                    assert_eq!(op, "read", "{context}");
                    host.with_facts(|facts| {
                        machine.read_done(ticket, reply_of(&reply), facts, host.now)
                    })
                }
                Call::Snapshot(ticket) => {
                    assert_eq!(op, "snapshot", "{context}");
                    assert_eq!(ticket.epoch, text(&entry, "epoch"), "{context}");
                    assert_eq!(ticket.sequence as f64, num(&entry, "sequence"), "{context}");
                    assert_eq!(
                        drafts_out(&ticket.drafts),
                        *get(&entry, "drafts"),
                        "{context}: drafts"
                    );
                    if flag(&entry, "held") {
                        host.held.push_back((Call::Snapshot(ticket), reply));
                        None
                    } else {
                        let next = host.with_facts(|facts| {
                            machine.snapshot_done(ticket, reply_of(&reply), facts, host.now)
                        });
                        host.feedback.extend(next.feedback);
                        next.call
                    }
                }
                Call::Configure(ticket) => {
                    assert_eq!(
                        op,
                        if ticket.clears() {
                            "clear"
                        } else {
                            "configure"
                        },
                        "{context}"
                    );
                    assert_eq!(ticket.epoch, text(&entry, "epoch"), "{context}");
                    if !ticket.clears() {
                        assert_eq!(
                            Some(ticket.enabled),
                            get(&entry, "enabled").as_bool(),
                            "{context}"
                        );
                    }
                    host.with_facts(|facts| {
                        machine.configure_done(ticket, reply_of(&reply), facts, host.now)
                    })
                }
                Call::Restore(ticket) => {
                    assert_eq!(op, "restore", "{context}");
                    assert_eq!(ticket.epoch, text(&entry, "epoch"), "{context}");
                    assert_eq!(ticket.key, text(&entry, "key"), "{context}");
                    let result = get(&reply, "result");
                    let mut recovered = None;
                    if flag(result, "ok")
                        && let Some(document) = result.get("document")
                    {
                        let (id, revision) =
                            (num(document, "id") as u64, num(document, "revision") as u64);
                        host.tabs.push(Tab {
                            id,
                            revision,
                            untitled: true,
                            text: String::new(),
                            disk: String::new(),
                        });
                        queue.extend(host.observe(machine));
                        let adopted = text(&reply, "text").to_owned();
                        let tab = host.tabs.iter_mut().find(|t| t.id == id).unwrap();
                        tab.text = adopted.clone();
                        queue.extend(host.observe(machine));
                        recovered = Some(Draft {
                            id: DocumentId(id),
                            revision,
                            text: adopted,
                        });
                    }
                    host.with_facts(|facts| {
                        machine.restore_opened(ticket, recovered, facts, host.now)
                    })
                }
            };
            queue.extend(next);
        }
    }

    #[test]
    fn editor_scenarios_match() {
        let f = fixture("recovery.json");
        let mut events = 0;
        for scenario in array(&f, "editor") {
            let name = text(scenario, "name");
            let mut machine = EditorRecovery::new();
            let mut host = EditorHost {
                tabs: Vec::new(),
                disk_version: 0,
                busy: false,
                connected: false,
                now: 0,
                revisions: 100,
                held: VecDeque::new(),
                feedback: Vec::new(),
            };
            for (n, step) in array(scenario, "steps").iter().enumerate() {
                let event = text(step, "event");
                let context = format!("{name} event {n} ({event})");
                let mut logged: VecDeque<Json> = array(step, "calls").iter().cloned().collect();
                if let Some(at) = step.get("at").and_then(Json::as_f64) {
                    host.now = at as u64;
                }
                let tab_id = step.get("id").and_then(Json::as_f64).map(|i| i as u64);
                let call = match event {
                    "connect" => {
                        host.connected = true;
                        Some(machine.connect())
                    }
                    "disconnect" => {
                        host.connected = false;
                        machine.disconnect();
                        None
                    }
                    "open" => {
                        host.revisions += 1;
                        host.tabs.push(Tab {
                            id: tab_id.unwrap(),
                            revision: host.revisions,
                            untitled: flag(step, "untitled"),
                            text: text(step, "text").to_owned(),
                            disk: text(step, "disk").to_owned(),
                        });
                        host.observe(&mut machine)
                    }
                    "edit" => {
                        let tab = host.tabs.iter_mut().find(|t| Some(t.id) == tab_id).unwrap();
                        tab.text = text(step, "text").to_owned();
                        host.observe(&mut machine)
                    }
                    "save" => {
                        host.revisions += 1;
                        let revision = host.revisions;
                        let tab = host.tabs.iter_mut().find(|t| Some(t.id) == tab_id).unwrap();
                        tab.disk = tab.text.clone();
                        tab.untitled = false;
                        tab.revision = revision;
                        host.disk_version += 1;
                        host.observe(&mut machine)
                    }
                    "close" => {
                        host.tabs.retain(|t| Some(t.id) != tab_id);
                        host.disk_version += 1;
                        host.observe(&mut machine)
                    }
                    "busy" => {
                        host.busy = flag(step, "value");
                        host.observe(&mut machine)
                    }
                    "tick" => {
                        let to = num(step, "to") as u64;
                        while let Some(deadline) = machine.deadline().filter(|d| *d <= to) {
                            host.now = deadline;
                            let call = machine.flush();
                            dispatch(&mut machine, &mut host, call, &mut logged, &context);
                        }
                        host.now = to;
                        None
                    }
                    "configure" => {
                        let action = match text(step, "action") {
                            "toggle" => ConfigureAction::Toggle,
                            _ => ConfigureAction::Clear,
                        };
                        host.with_facts(|facts| machine.configure(action, facts))
                    }
                    "retry" => host.with_facts(|facts| machine.retry(facts)),
                    "restore" => {
                        let key = text(step, "key").to_owned();
                        host.with_facts(|facts| machine.restore(&key, facts))
                    }
                    "release" => match host.held.pop_front() {
                        Some((Call::Snapshot(ticket), reply)) => {
                            let next = host.with_facts(|facts| {
                                machine.snapshot_done(ticket, reply_of(&reply), facts, host.now)
                            });
                            host.feedback.extend(next.feedback);
                            next.call
                        }
                        _ => None,
                    },
                    other => panic!("{context}: {other}"),
                };
                dispatch(&mut machine, &mut host, call, &mut logged, &context);
                assert!(logged.is_empty(), "{context}: calls not made {logged:?}");
                let view = machine.view();
                assert_eq!(view.phase.key(), text(step, "phase"), "{context}: phase");
                assert_eq!(
                    view.message.map(text_of).as_deref(),
                    get(step, "message").as_str(),
                    "{context}: message"
                );
                assert_eq!(view.busy, flag(step, "busy"), "{context}: busy");
                assert_eq!(
                    view.status.as_ref().map_or(Json::Null, status_out),
                    *get(step, "status"),
                    "{context}: status"
                );
                assert_eq!(
                    machine.deadline().map(|d| d as f64),
                    get(step, "deadline").as_f64(),
                    "{context}: deadline"
                );
                assert_eq!(
                    drafts_out(machine.pending()),
                    *get(step, "pending"),
                    "{context}: pending"
                );
                let feedback: Vec<Json> = host
                    .feedback
                    .drain(..)
                    .map(|m| Json::from(text_of(m).as_str()))
                    .collect();
                assert_eq!(
                    Json::Array(feedback),
                    *get(step, "feedback"),
                    "{context}: feedback"
                );
                events += 1;
            }
        }
        assert!(events >= 90, "{events}");
    }
}
