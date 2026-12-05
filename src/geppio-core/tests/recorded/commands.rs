//! Commands (`cases/commands.json`): one workbench command applied to a recorded document;
//! the resulting snapshot, or `null` when the command is refused.

use geppio_core::json::Json;
use geppio_core::layout::{Axis, Region, Size};
use geppio_core::workbench::{
    Registry, ResizePair, WorkbenchSnapshot, add_widget, configure_bar, delete_bar, fit_targets,
    move_view, parse_workbench, remove_presence, reorder_bar, resize_pair, snapshot_json,
    swap_views, update_bar,
};

use crate::common::model::{per_region, placements, region, registry, size, surface, user_bar};
use crate::common::{Cases, EXACT, array, get, num, strings, text};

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
        "add" => add_widget(
            source,
            registry,
            text(command, "typeId"),
            &surface(get(command, "surface")),
            at(command, "at"),
            &strings(get(command, "disabled")),
            slot(command),
        ),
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
                axis: Axis::parse(text(command, "axis")).expect("axis"),
                delta: num(command, "delta"),
            },
        ),
        "fit" => {
            let scopes: Vec<Region> = array(command, "scopes").iter().map(region).collect();
            fit_targets(
                source,
                registry,
                &placements(get(command, "targets")),
                &per_region(get(command, "reference")),
                &scopes,
            )
        }
        "updateBar" => update_bar(source, &user_bar(get(command, "bar"))),
        "configureBar" => configure_bar(
            source,
            registry,
            &user_bar(get(command, "bar")),
            &surface(get(command, "surface")),
            &strings(get(command, "disabled")),
        ),
        "deleteBar" => delete_bar(source, text(command, "id")),
        "reorderBar" => reorder_bar(source, text(command, "id"), num(command, "offset") as i64),
        other => panic!("unknown command {other}"),
    }
}

#[test]
fn commands_match() {
    let cases = Cases::load("commands");
    let section = cases.section("cases");
    let mut golden = cases.golden("cases", EXACT);
    let mut results = 0;
    for case in &section {
        let document = cases.named("documents", text(case, "document"));
        let registry = registry(text(document, "registry"));
        let source = parse_workbench(text(document, "raw"), &registry).expect("document");
        let before = snapshot_json(&source);
        let result = run_command(get(case, "command"), &source, &registry);
        assert_eq!(
            snapshot_json(&source),
            before,
            "{}: source mutated",
            case.label()
        );
        results += usize::from(result.is_some());
        golden.record(
            case,
            result.map_or(Json::Null, |next| snapshot_json(&next).into()),
        );
    }
    golden.finish();
    assert!(
        section.len() >= 40 && results >= 30,
        "{} cases, {results} results",
        section.len()
    );
}
