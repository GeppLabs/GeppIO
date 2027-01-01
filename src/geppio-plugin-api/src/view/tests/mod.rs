//! A tree's reader over the vocabulary table, so a kind or a field added there is read, written
//! and refused by these tests without a new one.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde_json::{Map, json};

use super::kind::{Field, Shape};
use super::*;
use crate::limits;
use crate::text::INVISIBLE;

mod bounds;
mod refused;

fn read(view: &Value) -> Result<Tree, ApiError> {
    Tree::read(view, ApiLevel::CURRENT, &Pointer::root())
}

/// A tree that reads.
fn tree(view: &Value) -> Tree {
    read(view).unwrap_or_else(|error| panic!("{error}: {view}"))
}

/// The pointer and the problem of a tree that is refused.
fn problem(view: &Value) -> (String, ViewProblem) {
    match read(view) {
        Err(ApiError::View { path, problem }) => (path.as_str().into(), problem),
        other => panic!("expected a problem, got {other:?}: {view}"),
    }
}

fn at(path: &str, problem: ViewProblem) -> (String, ViewProblem) {
    (path.into(), problem)
}

fn node_key(text: &str) -> NodeKey {
    NodeKey::parse(text).unwrap()
}

/// `node` with the member `name` set to `value`.
fn with(mut node: Value, name: &str, value: Value) -> Value {
    node[name] = value;
    node
}

/// `node` without the member `name`.
fn without(mut node: Value, name: &str) -> Value {
    assert!(node.as_object_mut().unwrap().remove(name).is_some());
    node
}

fn column(children: Vec<Value>) -> Value {
    json!({ "kind": "column", "children": children })
}

fn divider() -> Value {
    json!({ "kind": "divider" })
}

fn button(key: &str) -> Value {
    json!({ "kind": "button", "key": key, "label": { "text": "go" } })
}

/// A list with these rows, each its key and its children.
fn list(rows: Vec<(&str, Vec<Value>)>) -> Value {
    let rows: Vec<Value> = rows
        .into_iter()
        .map(|(key, children)| {
            json!({ "kind": "listItem", "key": key, "name": { "data": key }, "children": children })
        })
        .collect();
    json!({ "kind": "list", "key": "rows", "label": { "text": "rows" }, "children": rows })
}

/// `last` as the only node of its level, `levels` deep.
fn chain(levels: usize, last: Value) -> Value {
    (1..levels).fold(last, |node, _| column(alloc::vec![node]))
}

/// A value of `field` other than its default: of a set of words, the one before the last.
fn sample(field: &Field) -> Value {
    match field.shape {
        Shape::Text(_) => json!({ "text": "a.b", "args": ["1", "{0}"] }),
        Shape::Written => json!({ "bind": "answer.text" }),
        Shape::Language => json!("c++"),
        Shape::Flag => json!({ "bind": "status.on" }),
        Shape::Length => json!(7.5),
        Shape::Color => json!("#0a1b2c80"),
        Shape::Icon => json!("git"),
        Shape::Bool => json!(true),
        Shape::Key if field.name == "of" => json!("said"),
        Shape::Key => json!("one"),
        Shape::Data => json!("main.rs"),
        Shape::Revision => json!(limits::REVISION_MAX),
        Shape::Options => json!([
            { "key": "one", "label": { "data": "One" }, "disabled": true },
            { "key": "two", "label": { "bind": "two.label", "text": "two" } },
        ]),
        Shape::Words(words) => json!(words[words.len() - 2]),
    }
}

#[test]
fn a_stack_has_its_gap_and_its_padding() {
    let read = |kind: &str| {
        let node = json!({ "kind": kind, "gap": 8, "padding": 16, "children": [] });
        tree(&node).root().content().clone()
    };
    let (Content::Column(column), Content::Row(row)) = (read("column"), read("row")) else {
        panic!("a column and a row");
    };
    for stack in [column, row] {
        let lengths = [stack.gap, stack.padding].map(Some);
        assert_eq!(lengths, [8.0, 16.0].map(Length::new));
    }
}

/// A node of `kind` with every member it may have, and one child with its own.
fn full(kind: Kind) -> Value {
    let spec = kind.spec();
    let mut node = Map::new();
    node.insert("kind".into(), kind.word().into());
    node.insert("key".into(), "one".into());
    node.insert("visible".into(), json!({ "bind": "status.shown" }));
    for field in spec.fields {
        node.insert(field.name.into(), sample(field));
    }
    if let Some(children) = spec.children {
        let child = full(children.only.unwrap_or(Kind::Divider));
        node.insert("children".into(), json!([child]));
    }
    Value::Object(node)
}

/// What a `copyButton` of these tests copies.
fn said() -> Value {
    json!({ "kind": "richText", "key": "said", "text": { "data": "a" } })
}

fn copy_button(key: &str, of: &str) -> Value {
    json!({ "kind": "copyButton", "key": key, "of": of })
}

/// A tree whose root is `node`, or that holds it where its `kind` belongs, and the pointer to
/// it.
fn placed(kind: Kind, node: Value) -> (Value, &'static str) {
    let parent = match kind {
        Kind::ListItem => Kind::List,
        Kind::Tab => Kind::Tabs,
        Kind::CopyButton => return (column(alloc::vec![node, said()]), "/children/0"),
        _ => return (node, ""),
    };
    (with(full(parent), "children", json!([node])), "/children/0")
}

/// What is written has two spellings, and a text of the tables is none of them: an argument in one
/// could change the format of what is around it.
#[test]
fn what_is_written_is_data_or_a_value() {
    for kind in [Kind::RichText, Kind::CodeBlock] {
        let read = |text: Value| {
            let view = with(full(kind), "text", text);
            match tree(&view).root().content().clone() {
                Content::RichText(node) => node.text,
                Content::CodeBlock(node) => node.text,
                other => panic!("{other:?}"),
            }
        };
        let text = "# One\n\n`two` \u{202e}";
        let data = Data::new(text).unwrap();
        assert_eq!(read(json!({ "data": text })), Written::Data(data));
        let bind = Binding::parse("answer.text").unwrap();
        assert_eq!(read(json!({ "bind": "answer.text" })), Written::Bound(bind));
        for (text, place, wrong) in [
            (json!({}), "/text/data", ViewProblem::Malformed),
            (json!("# One"), "/text", ViewProblem::Malformed),
            (json!({ "text": "a.b" }), "/text", ViewProblem::Unknown),
            (json!({ "time": 1 }), "/text", ViewProblem::Unknown),
            (
                json!({ "bind": "a.b", "text": "a" }),
                "/text",
                ViewProblem::Unknown,
            ),
            (
                json!({ "bind": "a.b", "data": "a" }),
                "/text",
                ViewProblem::Unknown,
            ),
            (
                json!({ "data": "a", "args": [] }),
                "/text",
                ViewProblem::Unknown,
            ),
            (
                json!({ "bind": "geppio.a" }),
                "/text/bind",
                ViewProblem::Reserved,
            ),
        ] {
            assert_eq!(problem(&with(full(kind), "text", text)), at(place, wrong));
        }
        let max = limits::TEXT_DATA_UNITS;
        let longest = "a".repeat(max);
        let data = |text: &str| with(full(kind), "text", json!({ "data": text }));
        assert!(self::read(&data(&longest)).is_ok());
        assert_eq!(
            problem(&data(&format!("{longest}a"))),
            at("/text/data", ViewProblem::TooLong { max })
        );
    }
    // Neither grows without a word, and a code need not say what it is written in.
    let short = json!({ "kind": "codeBlock", "key": "c", "text": { "data": "" } });
    let read = tree(&short);
    let Content::CodeBlock(node) = read.root().content() else {
        panic!("a code");
    };
    assert_eq!(
        (&node.language, &node.growing),
        (&None, &Flag::Fixed(false))
    );
    assert_eq!(read.canonical_json(), short.to_string());
    assert_eq!(
        problem(&with(short, "language", json!("Rust"))),
        at("/language", ViewProblem::Grammar)
    );
}

#[test]
fn only_a_text_and_the_body_of_an_empty_have_lines() {
    let mut many = Vec::new();
    for kind in Kind::ALL {
        for field in kind.spec().fields {
            if field.shape == Shape::Text(Lines::Many) {
                many.push((kind.word(), field.name));
            }
        }
    }
    assert_eq!(many, [("text", "text"), ("empty", "body")]);
}

#[test]
fn a_tree_reads_back_to_the_same_form() {
    for kind in Kind::ALL {
        let (view, _) = placed(*kind, full(*kind));
        let read = tree(&view);
        // Every member, in the order of the vocabulary.
        assert_eq!(read.canonical_json(), view.to_string());
        assert!(read.nodes().any(|node| node.kind() == *kind));
    }
    // One of each, side by side.
    let each = Kind::ALL.iter().enumerate();
    let all: Vec<Value> = each
        .filter(|(_, kind)| kind.spec().key != KeyRule::Child)
        .map(|(index, kind)| with(full(*kind), "key", json!(format!("node {index}"))))
        .chain([said()])
        .collect();
    // The largest one too.
    let largest = alloc::vec![divider(); limits::TREE_NODES - 1];
    for view in [column(all), column(largest)] {
        let read = tree(&view);
        let written: Value = serde_json::from_str(&read.canonical_json()).unwrap();
        assert_eq!(tree(&written), read);
    }
}

#[test]
fn the_canonical_form_follows_the_vocabulary_and_leaves_out_defaults() {
    let view = json!({
        "children": [
            { "wrap": false, "text": { "args": [], "text": "a" }, "kind": "text", "variant": "body" },
            { "revision": 0, "value": "", "label": { "data": "" }, "key": "f", "kind": "textField" },
            { "kind": "text", "text": { "text": "s", "bind": "a.b" }, "color": "#0a1b2cff" },
        ],
        "padding": 0, "visible": true, "grow": true, "align": "stretch", "gap": 8.0, "key": "k",
        "kind": "column",
    });
    assert_eq!(
        tree(&view).canonical_json(),
        concat!(
            r#"{"kind":"column","key":"k","gap":8,"grow":true,"children":["#,
            r#"{"kind":"text","text":{"text":"a"}},"#,
            r#"{"kind":"textField","key":"f","label":{"data":""}},"#,
            r##"{"kind":"text","text":{"bind":"a.b","text":"s"},"color":"#0a1b2c"}]}"##,
        )
    );
    // Children are centred across a row and stretch across a column, unless it says otherwise.
    let stack = |kind: &str, align: &str| json!({ "kind": kind, "align": align, "children": [] });
    for (kind, usual, other) in [
        ("row", "center", "stretch"),
        ("column", "stretch", "center"),
    ] {
        let short = without(stack(kind, usual), "align");
        assert_eq!(tree(&short), tree(&stack(kind, usual)), "{kind}");
        assert_eq!(tree(&short).canonical_json(), short.to_string());
        let other = stack(kind, other);
        assert_eq!(tree(&other).canonical_json(), other.to_string());
    }
}

#[test]
fn a_view_file_is_read_by_the_steps_of_every_file() {
    use ManifestProblem::{
        DuplicateKey, Malformed, TooDeep, TooLarge, UnsupportedVersion, WrongKind,
    };
    let parse = |text: &str| Tree::parse_file(text.as_bytes(), ApiLevel::CURRENT);
    let good = r#"{"kind":"geppio-plugin-view","version":1,"view":{"kind":"divider"}}"#;
    assert_eq!(parse(good), Ok(tree(&divider())));
    assert_eq!(parse(&format!("\u{feff}{good}")), Ok(tree(&divider())));
    let deep = format!("{}{}", "[".repeat(70), "]".repeat(70));
    for (text, expected) in [
        (good.replace("-view", "-texts"), WrongKind),
        (
            good.replace("\"version\":1", "\"version\":2"),
            UnsupportedVersion,
        ),
        (
            good.replace("\"view\"", "\"view\":{},\"view\""),
            DuplicateKey,
        ),
        (good.replace("{\"kind\":\"divider\"}", &deep), TooDeep),
        (
            good.replace("\"view\"", "\"api\":\"1.1\",\"view\""),
            Malformed,
        ),
        (good.replace("\"view\"", "\"tree\""), Malformed),
        (
            good.replace(",\"view\":{\"kind\":\"divider\"}", ""),
            Malformed,
        ),
        (String::new(), Malformed),
        (" ".repeat(limits::VIEW_BYTES + 1), TooLarge),
    ] {
        let first = text.chars().take(80).collect::<String>();
        assert_eq!(
            parse(&text),
            Err(ApiError::View {
                path: Pointer::root(),
                problem: ViewProblem::File(expected)
            }),
            "{first}"
        );
    }
    // One byte-order mark at the start, not two; and only UTF-8.
    let twice = format!("\u{feff}\u{feff}{good}");
    for bytes in [twice.as_bytes(), b"\xff"] {
        assert_eq!(
            Tree::parse_file(bytes, ApiLevel::CURRENT),
            Err(ApiError::View {
                path: Pointer::root(),
                problem: ViewProblem::File(Malformed)
            })
        );
    }
    // Inside the file the tree starts at its member, and is of the level of its plugin.
    let kind = |problem: ViewProblem| {
        Err(ApiError::View {
            path: Pointer::root().key("view").key("kind"),
            problem,
        })
    };
    let node = good.replace("divider", "dividers");
    assert_eq!(parse(&node), kind(ViewProblem::Unknown));
    assert_eq!(
        Tree::parse_file(good.as_bytes(), ApiLevel::new(1, 0)),
        kind(ViewProblem::NotInApi { since: 1 })
    );
}

#[test]
fn the_nodes_come_from_the_root_down_in_order() {
    let keyed = |key: &str| with(divider(), "key", json!(key));
    let first = with(
        column(alloc::vec![keyed("a"), keyed("b")]),
        "key",
        json!("first"),
    );
    let view = column(alloc::vec![
        first,
        list(alloc::vec![
            ("one", alloc::vec![keyed("c")]),
            ("two", Vec::new())
        ]),
        keyed("last"),
    ]);
    let read = tree(&with(view, "key", json!("root")));
    let keys: Vec<&str> = read
        .nodes()
        .map(|node| node.key().map_or("", NodeKey::as_str))
        .collect();
    assert_eq!(
        keys,
        ["root", "first", "a", "b", "rows", "one", "c", "two", "last"]
    );
}

#[test]
fn a_node_shows_only_when_nothing_from_the_root_hides_it() {
    let hidden = |node: Value| with(node, "visible", json!(false));
    let bound = |node: Value| with(node, "visible", json!({ "bind": "status.shown" }));
    let rows = |row: fn(Value) -> Value| {
        let mut rows = list(alloc::vec![("r1", alloc::vec![button("pin")])]);
        rows["children"][0] = row(rows["children"][0].take());
        rows
    };
    let go = Target::node(node_key("go"));
    let row = Target::row_of(node_key("rows"), node_key("r1"));
    let pin = Target::in_row(node_key("rows"), node_key("r1"), node_key("pin"));
    let shown = |view: &Value, target: &Target, set: bool| {
        let read = tree(view);
        let found = read.find_shown(target, |bind| set && bind.to_string() == "status.shown");
        // What it finds is what the tree has there, hidden or not.
        assert!(found.is_none() || found == read.find(target), "{view}");
        assert!(read.find(target).is_some(), "{view}");
        found.is_some()
    };
    for (view, target) in [
        (hidden(button("go")), &go),
        (hidden(column(alloc::vec![button("go")])), &go),
        (
            column(alloc::vec![hidden(column(alloc::vec![button("go")]))]),
            &go,
        ),
        (hidden(rows(|row| row)), &row),
        (hidden(rows(|row| row)), &pin),
        (rows(|row| with(row, "visible", json!(false))), &row),
        (rows(|row| with(row, "visible", json!(false))), &pin),
    ] {
        assert!(!shown(&view, target, true), "{view}");
    }
    // A value that is not set hides, as one set to false does.
    let view = bound(column(alloc::vec![button("go")]));
    assert!(shown(&view, &go, true) && !shown(&view, &go, false));
    // Which tab is open is the person's choice: what a closed one holds is not hidden.
    let tab = |key: &str, held: Vec<Value>| json!({ "kind": "tab", "key": key, "label": { "text": key }, "children": held });
    let tabs = [
        tab("first", Vec::new()),
        tab("two", alloc::vec![button("go")]),
    ];
    let tabs = json!({
        "kind": "tabs", "key": "tabs", "label": { "text": "tabs" }, "value": "first",
        "children": tabs,
    });
    assert!(shown(&tabs, &go, false));
}

#[test]
fn a_node_gives_the_revision_and_the_flag_its_kind_has() {
    for kind in Kind::ALL {
        let has = |name: &str| kind.spec().fields.iter().any(|field| field.name == name);
        let (view, place) = placed(*kind, full(*kind));
        let read = tree(&view);
        let node = match place {
            "" => read.root(),
            _ => &read.root().children()[0],
        };
        let revision = has("revision").then_some(limits::REVISION_MAX);
        assert_eq!((node.kind(), node.revision()), (*kind, revision));
        let disabled = node
            .disabled()
            .map(|flag| flag.is_on(|bind| bind.to_string() == "status.on"));
        assert_eq!(disabled, has("disabled").then_some(true), "{}", kind.word());
    }
}

#[test]
fn an_unknown_text_key_is_named_by_its_place() {
    let table = r#"{"kind":"geppio-plugin-texts","version":1,"texts":{"a.b":"A","two":"B"}}"#;
    let texts = Texts::parse(table.as_bytes(), None).unwrap();
    let unknown = |view: &Value| {
        let place = tree(view).unknown_text(&texts);
        place.map(|place| String::from(place.as_str()))
    };
    // Every text of every kind is looked up: the samples name only what the table has.
    for kind in Kind::ALL {
        let (view, start) = placed(*kind, full(*kind));
        assert_eq!(unknown(&view), None, "{}", kind.word());
        for field in kind.spec().fields {
            if !matches!(field.shape, Shape::Text(_)) {
                continue;
            }
            let lost = json!({ "text": "lost" });
            let (view, _) = placed(*kind, with(full(*kind), field.name, lost));
            let place = format!("{start}/{}/text", field.name);
            assert_eq!(unknown(&view), Some(place), "{}", kind.word());
        }
    }
    let option = json!({ "key": "one", "label": { "text": "lost" } });
    let view = column(alloc::vec![
        divider(),
        with(full(Kind::Segmented), "options", json!([option])),
    ]);
    assert_eq!(
        unknown(&view).as_deref(),
        Some("/children/1/options/0/label/text")
    );
    // Of several, the first: a node's own in the order of its fields, then those of its options
    // and of what it holds.
    let lost = || json!({ "text": "lost" });
    let named = |kind: Kind| with(full(kind), "label", lost());
    let row = || json!({ "kind": "listItem", "key": "one", "name": lost(), "children": [] });
    for (view, place) in [
        (
            with(named(Kind::TextField), "placeholder", lost()),
            "/label/text",
        ),
        (
            with(named(Kind::Select), "options", json!([option])),
            "/label/text",
        ),
        (
            with(named(Kind::List), "children", json!([row()])),
            "/label/text",
        ),
        (
            with(
                full(Kind::List),
                "children",
                json!([row(), with(row(), "key", json!("two"))]),
            ),
            "/children/0/name/text",
        ),
    ] {
        assert_eq!(unknown(&view).as_deref(), Some(place));
    }
    // The text shown until a value exists is one of the tables too; data is not.
    let bound = json!({ "kind": "badge", "text": { "bind": "a.b", "text": "lost" } });
    assert_eq!(unknown(&bound).as_deref(), Some("/text/text"));
    for known in [
        json!({ "bind": "lost.one" }),
        json!({ "data": "lost" }),
        json!({ "text": "a.b", "args": ["lost"] }),
    ] {
        assert_eq!(unknown(&json!({ "kind": "badge", "text": known })), None);
    }
}

#[test]
fn data_is_never_refused_and_kept_as_written() {
    let mut odd: String = INVISIBLE
        .iter()
        .flat_map(|(first, last)| [*first, *last])
        .filter_map(char::from_u32)
        .collect();
    odd.push_str("\"\\{0}\r\n\t");
    let view = json!({
        "kind": "column",
        "children": [
            { "kind": "text", "text": { "data": odd } },
            { "kind": "text", "text": { "text": "a", "args": [odd] } },
            { "kind": "textField", "key": "f", "label": { "data": odd }, "value": odd },
        ],
    });
    let read = tree(&view);
    let written: Value = serde_json::from_str(&read.canonical_json()).unwrap();
    assert_eq!(tree(&written), read);
    let mut data = Vec::new();
    for node in read.nodes() {
        for (_, text) in node.texts() {
            match text {
                Text::Data(text) => data.push(text),
                Text::Key { args, .. } => data.extend(args),
                Text::Bound { .. } => {}
            }
        }
        if let Content::TextField(field) = node.content() {
            data.push(&field.value);
        }
    }
    assert_eq!(data.len(), 4);
    for data in data {
        assert_eq!(data.raw(), odd);
        for lines in [Lines::One, Lines::Many] {
            assert_eq!(data.drawn(lines), drawable(&odd, lines));
        }
    }
}

#[test]
fn a_tree_is_shared_between_threads() {
    fn shared<T: Send + Sync + 'static>() {}
    shared::<Tree>();
}
