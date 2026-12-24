//! Explorer (`cases/explorer.json`): the limits and messages, name and path rules, sorting,
//! child lookup, folder listings, the grant's store, what it holds ([`held`]), the entries that
//! the system gives no access to ([`unavailable`]), what a write adds to it ([`writes`]) and when
//! it lists nothing for one ([`in_place`]), what another program changed ([`looks`]) and the
//! session that follows it ([`follows`]), the files a project remembers ([`remembered`]), the
//! tree session with what it has to say ([`news`]) and listings in pages ([`paging`]), run against
//! the in-memory volume of [`fake`] with ids issued in order (`NodeId(n)` is the n-th id).

mod by_index;
mod fake;
mod follows;
mod grant_copy;
mod held;
mod in_place;
mod looks;
mod news;
mod paging;
mod remembered;
mod unavailable;
mod writes;

use std::sync::Arc;

use crate::common::json::{self, Json, JsonExt};
use geppio_core::explorer::limits::{self, ExplorerError};
use geppio_core::explorer::listing::{self, Stat};
use geppio_core::explorer::session::{self, ExplorerSession};
use geppio_core::explorer::store::{self, DirectoryStore, ExplorerFs, Lists};
use geppio_core::explorer::tree::{self, Key, KeyEffect};
use geppio_core::explorer::{ExplorerNode, Listed, Mutation, NodeId, NodeKind, WriteRefusal, sort};
use geppio_core::host::Expect;
use geppio_fs::name::{self as names, ListedName};
use geppio_fs::path::native as paths;

use crate::common::{
    Case, Cases, EXACT, array, count, fnv1a, get, object, pt_arg, pt_text, text, with_some,
};
use fake::{Bridge, FakeFs, FakeKind, OpenFs, apply, authorize, open_file, spelled, units};

/// A listing of more children than this is recorded by its count, first three, last and
/// digest instead of every child.
const SPELLED_OUT: usize = 64;
/// A called path longer than this (in UTF-16 units) is recorded by its length.
const CALLED_PATH: usize = 256;

fn id(v: &Json) -> NodeId {
    NodeId(v.as_f64().expect("node id") as u64)
}
fn kind(v: &Json) -> NodeKind {
    NodeKind::parse(v.as_str().expect("kind")).expect("known kind")
}
fn id_json(id: NodeId) -> Json {
    count(id.0)
}
fn optional_id_json(id: Option<NodeId>) -> Json {
    id.map_or(Json::Null, id_json)
}
fn uuid(id: NodeId) -> String {
    format!("00000000-0000-4000-8000-{:012}", id.0)
}
/// `[id, name, kind]`; a volume root has no name of its own and shows its label.
fn node_json(node: &ExplorerNode) -> Json {
    Json::Array(vec![
        id_json(node.id),
        pt_arg(&node.label()).into(),
        node.kind.as_str().into(),
    ])
}
fn refusal_json(error: ExplorerError) -> Json {
    object([("ok", false.into()), ("code", error.code().into())])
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
/// The children spelled out, or their count, first three, last and digest; the byte count
/// of their JSON serialization either way.
fn listing_json(children: &[ExplorerNode]) -> Json {
    let serialized = children_json(children);
    let base = object([("ok", true.into()), ("bytes", count(serialized.len()))]);
    if children.len() <= SPELLED_OUT {
        let nodes = children.iter().map(node_json).collect();
        return with_some(base, "children", Some(Json::Array(nodes)));
    }
    let head = children.iter().take(3).map(node_json).collect();
    let summary = [
        ("count", count(children.len())),
        ("head", Json::Array(head)),
        ("last", node_json(children.last().expect("children"))),
        ("digest", fnv1a(&serialized).into()),
    ];
    summary.into_iter().fold(base, |value, (key, member)| {
        with_some(value, key, Some(member))
    })
}
/// A grant with the case's `ceiling` and byte budget (`bytes`), when it sets ones smaller than
/// the Explorer's, so it reaches them with small folders.
fn grant(case: &Json) -> DirectoryStore {
    let mut store = DirectoryStore::new();
    if let Some(ceiling) = case.get("ceiling").and_then(Json::as_f64) {
        store = store.with_ceiling(ceiling as usize);
    }
    if let Some(budget) = case.get("bytes").and_then(Json::as_f64) {
        store = store.with_byte_budget(budget as usize);
    }
    store
}

/// The grant's counts agree with its nodes after `step` of `case`.
#[track_caller]
fn agree(store: &DirectoryStore, case: &Case, step: &Json) {
    if let Err(why) = store.counts_agree() {
        panic!("{}: after {}: {why}", case.label(), step.stringify());
    }
}

/// `outcome` with the bytes the grant holds, in a case that sets a byte budget.
fn with_bytes(case: &Json, store: &DirectoryStore, outcome: Json) -> Json {
    let held = case.get("bytes").map(|_| count(store.held_bytes()));
    with_some(outcome, "heldBytes", held)
}

fn listed(result: Result<Arc<Listed>, ExplorerError>) -> Json {
    result.map_or_else(refusal_json, |children| listing_json(&children))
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
            .resolve_file(root, &names(n), &mut Lists::default(), &mut fs)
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

#[test]
fn explorer_limits_and_messages() {
    let cases = Cases::load("explorer");
    let mut golden = cases.golden("limits", EXACT);
    for case in cases.section("limits") {
        let mut messages = json::JsonObject::new();
        for error in ExplorerError::ALL {
            messages.insert(error.code().to_owned(), pt_text(&error.text()).into());
        }
        let result = object([
            ("depth", count(limits::DEPTH)),
            ("nodes", count(limits::TOTAL)),
            ("heldBytes", count(limits::HELD_BYTES)),
            ("name", count(names::MAX_UNITS)),
            ("path", count(geppio_fs::path::MAX_UNITS)),
            ("messages", Json::Object(messages)),
        ]);
        golden.record(&case, result);
    }
    golden.finish();
}

#[test]
fn explorer_names_match_the_recorded_results() {
    let cases = Cases::load("explorer");
    let section = cases.section("names");
    let mut golden = cases.golden("names", EXACT);
    for case in &section {
        let spelling = spelled(get(case, "spelling"));
        // `safe`: listed and opened as it exists; `basename`: given to what the Explorer
        // creates or renames.
        let (safe, basename) = match ListedName::from_utf16(&spelling).as_str() {
            Some(name) => (names::shown(name).is_ok(), names::created(name).is_ok()),
            None => (false, false),
        };
        golden.record(
            case,
            object([("safe", safe.into()), ("basename", basename.into())]),
        );
    }
    golden.finish();
    assert!(section.len() >= 120);
}

/// The inspected path's evidence or refusal, and the calls it made (a long path by its
/// length).
fn inspected_json(path: &str, canonical: Option<String>) -> Json {
    let mut fs = OpenFs {
        calls: Vec::new(),
        canonical,
    };
    let result = match store::inspect(path, Expect::Directory, &mut fs) {
        Ok(evidence) => {
            assert_eq!(evidence.path, path);
            object([("ok", true.into()), ("chain", evidence.chain.into())])
        }
        Err(error) => refusal_json(error),
    };
    // Nothing is asked of the system for a path that is not lexical or has a refused component.
    let mut parts = paths::ancestors(path).filter_map(|(_, name)| name);
    let refused = !paths::lexical(path) || parts.any(|part| names::shown(part).is_err());
    assert_eq!(fs.calls.is_empty(), refused, "{path:?}: lexical");
    let calls = fs
        .calls
        .iter()
        .map(|(op, called)| {
            let length = names::units(called);
            let shown = if length > CALLED_PATH {
                count(length)
            } else {
                called.as_str().into()
            };
            Json::Array(vec![(*op).into(), shown])
        })
        .collect();
    with_some(result, "calls", Some(Json::Array(calls)))
}

#[test]
fn explorer_paths_match_the_recorded_results() {
    let cases = Cases::load("explorer");
    let mut golden = cases.golden("paths", EXACT);
    for case in cases.section("paths") {
        let result = match String::from_utf16(&spelled(get(&case, "path"))) {
            Ok(path) => {
                let canonical = get(&case, "canonical").as_str().map(str::to_owned);
                inspected_json(&path, canonical)
            }
            // Not representable as `str`: the host refuses such a path before any call.
            Err(_) => refusal_json(ExplorerError::Unsupported),
        };
        golden.record(&case, result);
    }
    golden.finish();
}

#[test]
fn explorer_sort_matches_the_recorded_results() {
    let cases = Cases::load("explorer");
    let mut golden = cases.golden("sorts", EXACT);
    for case in cases.section("sorts") {
        let nodes: Vec<(String, NodeKind, usize)> = array(&case, "nodes")
            .iter()
            .enumerate()
            .map(|(i, node)| {
                let node = node.as_array().expect("[name, kind]");
                (
                    node[0].as_str().expect("name").to_owned(),
                    kind(&node[1]),
                    i,
                )
            })
            .collect();
        let mut cached = nodes.clone();
        sort::sort_by_name(&mut cached, |(name, kind, _)| (name.as_str(), *kind));
        let mut compared = nodes.clone();
        compared.sort_by(|a, b| sort::compare((&a.0, a.1), (&b.0, b.1)));
        let order: Vec<usize> = cached.iter().map(|n| n.2).collect();
        assert_eq!(
            compared.iter().map(|n| n.2).collect::<Vec<_>>(),
            order,
            "{nodes:?}"
        );
        golden.record(&case, Json::Array(order.into_iter().map(count).collect()));
    }
    golden.finish();
}

#[test]
fn explorer_find_child_matches_the_recorded_results() {
    let cases = Cases::load("explorer");
    let mut golden = cases.golden("findChild", EXACT);
    for case in cases.section("findChild") {
        let nodes: Vec<ExplorerNode> = array(&case, "nodes")
            .iter()
            .enumerate()
            .map(|(i, name)| ExplorerNode {
                id: NodeId(i as u64 + 1),
                name: name.as_str().expect("name").into(),
                kind: NodeKind::File,
            })
            .collect();
        let insensitive = get(&case, "caseInsensitive").as_bool().expect("boolean");
        let found = session::find_child(&nodes, text(&case, "query"), insensitive)
            .map_or(Json::Null, |node| count(node.id.0 - 1));
        golden.record(&case, found);
    }
    golden.finish();
}

#[test]
fn explorer_listings_match_the_recorded_results() {
    let cases = Cases::load("explorer");
    let mut golden = cases.golden("listings", EXACT);
    for case in cases.section("listings") {
        let mut fs = FakeFs::new();
        fs.create(units("C:\\l"), FakeKind::Directory, 1);
        for op in array(&case, "ops") {
            fs.apply(op);
        }
        // The listing rules alone, over the enumerated and classified folder…
        let enumerated = fs.entries[&units("C:\\l")].children.clone();
        let raw: Vec<(ListedName, NodeKind)> = enumerated
            .iter()
            .map(|spelling| {
                let raw = ListedName::from_utf16(spelling);
                let kind = raw.as_str().map_or(NodeKind::Blocked, |text| {
                    let stat: Stat = fs.lstat(&paths::join("C:\\l", text)).expect("entry");
                    listing::classify(stat.kind, stat.links)
                });
                (raw, kind)
            })
            .collect();
        let accepted = listing::accept(raw);
        // …and through the grant, with its ids: both give the same outcome.
        let mut store = DirectoryStore::new();
        let root = store.select("C:\\l", &mut fs).expect("listing root");
        let listed_children = store.list(root.id, root.id, &mut fs);
        match (&accepted, &listed_children) {
            (Ok(entries), Ok(children)) => {
                let named: Vec<(&str, NodeKind)> =
                    entries.iter().map(|e| (e.name.as_str(), e.kind)).collect();
                let shown: Vec<(&str, NodeKind)> =
                    children.iter().map(|c| (c.name.as_str(), c.kind)).collect();
                assert_eq!(named, shown, "{}", case.label());
            }
            (Err(a), Err(b)) => assert_eq!(a, b, "{}", case.label()),
            _ => panic!("{}: the rules and the grant disagree", case.label()),
        }
        golden.record(&case, listed(listed_children));
    }
    golden.finish();
}

/// One store step: its outcome and the nodes the store retains afterwards.
fn store_step(fs: &mut FakeFs, store: &mut DirectoryStore, step: &Json) -> Json {
    let outcome = match text(step, "op") {
        "select" => {
            let path = String::from_utf16(&spelled(get(step, "path"))).expect("path");
            store.select(&path, fs).map_or_else(refusal_json, |root| {
                object([("ok", true.into()), ("root", node_json(&root))])
            })
        }
        "list" => listed(store.list(id(get(step, "root")), id(get(step, "node")), fs)),
        "file" => store
            .file(id(get(step, "root")), id(get(step, "node")), fs)
            .map_or_else(refusal_json, |path| {
                object([("ok", true.into()), ("path", path.into())])
            }),
        "release" => store
            .release(id(get(step, "root")))
            .map_or_else(refusal_json, |()| object([("ok", true.into())])),
        op @ ("target" | "create") => {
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
                .and_then(|target| Ok((authorize(store, fs, &target)?, target)));
            match resolved {
                Err(refusal) => {
                    let code = match refusal {
                        WriteRefusal::Exists => "exists",
                        WriteRefusal::Explorer(error) => error.code(),
                    };
                    object([("ok", false.into()), ("code", code.into())])
                }
                Ok((_, target)) if op == "target" => object([
                    ("ok", true.into()),
                    ("parent", target.parent.as_str().into()),
                    ("parentChain", target.parent_chain.as_str().into()),
                    ("destination", target.destination.as_str().into()),
                    (
                        "source",
                        target
                            .source
                            .as_ref()
                            .map_or(Json::Null, |s| s.path.as_str().into()),
                    ),
                    (
                        "sourceChain",
                        target
                            .source
                            .as_ref()
                            .map_or(Json::Null, |s| s.chain.as_str().into()),
                    ),
                ]),
                Ok((authorized, target)) => {
                    // The created file appears between authorize and register.
                    let created = object([
                        ("op", "file".into()),
                        ("path", target.destination.as_str().into()),
                    ]);
                    fs.apply(&created);
                    let stat = fs.lstat(&target.destination).expect("created file");
                    let chain = format!("{}/{}", stat.identity, target.parent_chain);
                    let written = authorized.written(&target, fs);
                    let made = store.register(&target, &chain, written, fs);
                    let created = made.map(|made| made.id);
                    object([("ok", true.into()), ("created", optional_id_json(created))])
                }
            }
        }
        other => panic!("unknown store step {other}"),
    };
    object([("expected", outcome), ("nodes", count(store.retained()))])
}

#[test]
fn explorer_store_scenarios_match_the_recorded_results() {
    let cases = Cases::load("explorer");
    let mut golden = cases.golden("stores", EXACT);
    for case in cases.section("stores") {
        let (mut fs, mut store) = (FakeFs::new(), grant(&case));
        let mut observed = Vec::new();
        for step in array(&case, "steps") {
            if text(step, "op") == "fs" {
                fs.apply(get(step, "change"));
                observed.push(Json::Null);
            } else {
                let outcome = store_step(&mut fs, &mut store, step);
                observed.push(with_bytes(&case, &store, outcome));
            }
            agree(&store, &case, step);
        }
        golden.record(&case, Json::Array(observed));
    }
    golden.finish();
}

fn effect_json(effect: KeyEffect) -> Json {
    let (kind, id) = match effect {
        KeyEffect::None => return object([("kind", "none".into())]),
        KeyEffect::Focus(id) => ("focus", id),
        KeyEffect::Toggle(id) => ("toggle", id),
        KeyEffect::Open(id) => ("open", id),
    };
    object([("kind", kind.into()), ("id", id_json(id))])
}

/// The session as the tree shows it: root, listings, expanded folders, errors, the active
/// file, focus, retained nodes and the rows.
fn session_json(session: &ExplorerSession, bridge: &Bridge) -> Json {
    let children = session
        .listings()
        .map(|(parent, nodes)| {
            Json::Array(vec![
                id_json(parent),
                Json::Array(nodes.iter().map(node_json).collect()),
            ])
        })
        .collect();
    let errors = session
        .errors()
        .map(|(id, error)| Json::Array(vec![id_json(id), pt_text(&error.text()).into()]))
        .collect();
    let rows = tree::rows(session);
    let row_json = rows
        .iter()
        .map(|row| {
            Json::Array(vec![
                id_json(row.node.id),
                row.path.as_str().into(),
                count(row.level),
                optional_id_json(row.parent),
                count(row.position),
                count(row.count),
            ])
        })
        .collect();
    object([
        ("root", session.root().map_or(Json::Null, node_json)),
        ("children", Json::Array(children)),
        (
            "expanded",
            Json::Array(session.expanded().map(id_json).collect()),
        ),
        ("errors", Json::Array(errors)),
        (
            "error",
            session.error().map_or(Json::Null, |e| pt_text(e).into()),
        ),
        ("active", optional_id_json(session.active())),
        ("diskVersion", count(session.disk_version())),
        ("focus", optional_id_json(session.focus())),
        ("nodes", count(bridge.store.retained())),
        ("rows", Json::Array(row_json)),
        (
            "focused",
            optional_id_json(tree::focused(&rows, session.focus())),
        ),
    ])
}

/// Runs one session step; the key and click effects are part of its result.
fn session_step(session: &mut ExplorerSession, bridge: &mut Bridge, step: &Json) -> Option<Json> {
    let mut effect = None;
    match text(step, "op") {
        "select" => {
            bridge.pick = get(step, "path").as_str().map(str::to_owned);
            session.select(bridge);
        }
        "key" => {
            let key = Key::parse(text(step, "key")).expect("tree key");
            let found = {
                let rows = tree::rows(session);
                let index = tree::focused_index(&rows, session.focus()).expect("a focused row");
                tree::key(session, &rows, index, key)
            };
            effect = Some(effect_json(found));
            apply(session, bridge, found);
        }
        "click" => {
            let target = id(get(step, "id"));
            let found = {
                let rows = tree::rows(session);
                let row = rows
                    .iter()
                    .find(|row| row.node.id == target)
                    .expect("clicked row");
                tree::activate(row.node)
            };
            effect = Some(effect_json(found));
            session.set_focus(Some(target));
            apply(session, bridge, found);
        }
        "toggle" => session.toggle(id(get(step, "id")), kind(get(step, "kind")), bridge),
        "open" => session.open(
            id(get(step, "id")),
            kind(get(step, "kind")),
            open_file(bridge),
        ),
        "refresh" => session.refresh(bridge),
        "release" => session.release(bridge),
        other => panic!("unknown session step {other}"),
    }
    effect
}

#[test]
fn explorer_sessions_match_the_recorded_results() {
    let cases = Cases::load("explorer");
    let mut golden = cases.golden("sessions", EXACT);
    for case in cases.section("sessions") {
        golden.record(&case, run_session(&case));
    }
    golden.finish();
}

fn run_session(case: &Case) -> Json {
    let mut session = ExplorerSession::new();
    let mut bridge = Bridge {
        store: DirectoryStore::new(),
        fs: FakeFs::new(),
        pick: None,
    };
    let mut observed = Vec::new();
    for step in array(case, "steps") {
        if text(step, "op") == "fs" {
            bridge.fs.apply(get(step, "change"));
            observed.push(Json::Null);
            continue;
        }
        let effect = session_step(&mut session, &mut bridge, step);
        let state = object([("state", session_json(&session, &bridge))]);
        observed.push(with_some(state, "effect", effect));
    }
    Json::Array(observed)
}
