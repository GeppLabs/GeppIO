//! Remembered project (`cases/workspace.json`): the bytes of a record (decoded as UTF-8 and
//! parsed as JSON) and its verdict, with the record serialized in its field order and the
//! name the popover shows; records made from open tabs; and restored tab arrangements.

use crate::common::json::{Json, JsonExt};
use geppio_core::document::groups::{StatedArrangement, TabArrangement, valid_tab_arrangement};
use geppio_core::workspace::{self, METADATA_ERROR, Missing, OpenTab, OpenTabs, WorkspaceRecord};

use crate::common::{Cases, EXACT, array, count, flag, get, num, object, pt, pt_arg, text};

fn indices(v: &Json) -> Vec<usize> {
    v.as_array()
        .expect("indices")
        .iter()
        .map(|i| i.as_f64().expect("index") as usize)
        .collect()
}
fn indices_json(list: &[usize]) -> Json {
    Json::Array(list.iter().map(|&i| count(i)).collect())
}
fn optional_index(index: Option<usize>) -> Json {
    index.map_or(Json::Null, count)
}

#[test]
fn session_records_match_the_recorded_results() {
    let cases = Cases::load("workspace");
    let mut golden = cases.golden("constants", EXACT);
    for case in cases.section("constants") {
        let constants = object([
            ("limit", count(workspace::LIMIT)),
            ("metadataError", pt(METADATA_ERROR).into()),
        ]);
        golden.record(&case, constants);
    }
    golden.finish();
    let mut golden = cases.golden("cases", EXACT);
    for case in cases.section("cases") {
        let bytes: Vec<u8> = match case.get("bytes") {
            Some(Json::Array(items)) => items
                .iter()
                .map(|b| b.as_f64().expect("byte") as u8)
                .collect(),
            _ => text(&case, "text").as_bytes().to_vec(),
        };
        // A project path that is not a drive path (`\\server\share\x`) is refused as damaged
        // metadata: the application only ever writes drive paths.
        let result = match workspace::parse(&bytes) {
            Err(_) => object([("ok", false.into())]),
            Ok(record) => object([
                ("ok", true.into()),
                ("json", record.serialize().into()),
                ("tabs", count(record.files.len())),
                ("unsaved", count(record.unsaved())),
                (
                    "name",
                    record.project.as_ref().map_or(Json::Null, |p| {
                        pt_arg(&workspace::recovery_name(&p.path)).into()
                    }),
                ),
            ]),
        };
        golden.record(&case, result);
    }
    golden.finish();
}

fn selection(value: &Json) -> workspace::Selection {
    workspace::Selection {
        start: num(value, "start") as u64,
        end: num(value, "end") as u64,
        top: num(value, "top") as u32,
        left: num(value, "left") as u32,
    }
}

/// An arrangement over `ids` (strings or indices) as positions in `ids`.
fn arrangement_over(value: &Json, ids: &[Json]) -> TabArrangement<usize> {
    let available: Vec<usize> = (0..ids.len()).collect();
    let position = |item: &Json| ids.iter().position(|id| id == item);
    let list = |v: &Json| -> Vec<usize> {
        v.as_array()
            .expect("ids")
            .iter()
            .map(|item| position(item).expect("a known id"))
            .collect()
    };
    let sides = array(value, "sides");
    let selected = array(value, "selected");
    let stated = StatedArrangement {
        split: flag(value, "split"),
        active: num(value, "active") as u8,
        sides: [list(&sides[0]), list(&sides[1])],
        selected: [position(&selected[0]), position(&selected[1])],
        pinned: list(get(value, "pinned")),
    };
    valid_tab_arrangement(stated, &available).expect("a valid arrangement")
}

/// The record with the missing files retained: the window's documents in opening order, the
/// views, the arrangement and the pending missing files give the record or its refusal, and
/// the files that stay missing.
fn record_json(case: &Json) -> Json {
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
                selection: view.map_or(workspace::Selection::default(), |v| {
                    selection(get(v, "selection"))
                }),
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
        source: workspace::parse(get(m, "source").stringify().as_bytes()).expect("a valid source"),
        indices: indices(get(m, "indices")).into_iter().collect(),
    });
    let mut record = WorkspaceRecord::of_tabs(true, descriptor, &open, clean);
    let kept = match missing.as_mut() {
        Some(missing) => missing.retain(&mut record),
        None => Ok(()),
    };
    let still = missing.map_or(Json::Null, |m| {
        indices_json(&m.indices.into_iter().collect::<Vec<_>>())
    });
    match kept {
        Ok(()) => {
            let serialized = record.serialize();
            assert_eq!(workspace::parse(serialized.as_bytes()), Ok(record));
            object([
                ("ok", true.into()),
                ("json", serialized.into()),
                ("missing", still),
            ])
        }
        Err(workspace::Budget) => object([
            ("ok", false.into()),
            ("error", pt(workspace::BUDGET_KEPT).into()),
            ("missing", still),
        ]),
    }
}

#[test]
fn remembered_documents_match_the_recorded_results() {
    let cases = Cases::load("workspace");
    let mut golden = cases.golden("records", EXACT);
    for case in cases.section("records") {
        golden.record(&case, record_json(&case));
    }
    golden.finish();
}

/// The tail of a restoration: the arrangement mapped to the restored files, the focus off an
/// empty focused group and the file to activate.
#[test]
fn restorations_map_the_arrangement_as_recorded() {
    let cases = Cases::load("workspace");
    let mut golden = cases.golden("restorations", EXACT);
    for case in cases.section("restorations") {
        let file = workspace::RememberedFile {
            names: vec!["x".to_owned()],
            hash: "0".repeat(64),
            dirty: false,
            language: None,
            selection: workspace::Selection::default(),
        };
        let saved = get(&case, "arrangement");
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
            active: num(&case, "active") as i64,
            arrangement,
        };
        let (layout, active) =
            workspace::restored_layout(&record, &indices(get(&case, "restored")));
        let arrangement = layout.map_or(Json::Null, |layout| {
            object([
                ("split", layout.split.into()),
                ("active", count(layout.active.index())),
                (
                    "sides",
                    Json::Array(layout.sides.iter().map(|s| indices_json(s)).collect()),
                ),
                (
                    "selected",
                    Json::Array(layout.selected.iter().map(|s| optional_index(*s)).collect()),
                ),
                ("pinned", indices_json(&layout.pinned)),
            ])
        });
        golden.record(
            &case,
            object([
                ("active", optional_index(active)),
                ("arrangement", arrangement),
            ]),
        );
    }
    golden.finish();
}
