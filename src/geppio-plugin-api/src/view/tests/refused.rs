//! What a tree may not hold, each with its problem and its place.

use alloc::vec;

use super::*;
use crate::Icon;
use crate::view::at::At;
use crate::view::field::{Fields, color, icon, kind, word};
use crate::view::kind::{Align, ColorToken, OPTION, RESERVED_FIELDS, RESERVED_KINDS};

#[test]
fn a_reserved_kind_is_refused_as_reserved() {
    // At the level that kept them: a later minor may define one, for its own trees.
    let refused = |view: &Value| match Tree::read(view, ApiLevel::new(1, 1), &Pointer::root()) {
        Err(ApiError::View { path, problem }) => (String::from(path.as_str()), problem),
        other => panic!("expected a problem, got {other:?}: {view}"),
    };
    for name in RESERVED_KINDS {
        let node = json!({ "kind": name, "later": true });
        assert_eq!(refused(&node), at("/kind", ViewProblem::Reserved), "{name}");
        assert_eq!(
            refused(&column(alloc::vec![divider(), node])),
            at("/children/1/kind", ViewProblem::Reserved),
            "{name}"
        );
    }
    assert_eq!(
        problem(&json!({ "kind": "columns" })),
        at("/kind", ViewProblem::Unknown)
    );
}

#[test]
fn a_reserved_field_is_refused_as_reserved() {
    for kind in Kind::ALL {
        for name in RESERVED_FIELDS {
            // Whatever it holds and whatever else is wrong with the node's fields.
            let node = with(with(full(*kind), name, json!(null)), "later", json!(1));
            let (view, start) = placed(*kind, node);
            assert_eq!(
                problem(&view),
                at(&format!("{start}/{name}"), ViewProblem::Reserved),
                "{}",
                kind.word()
            );
        }
    }
    let text = |text: Value| json!({ "kind": "text", "text": text });
    assert_eq!(
        problem(&text(json!({ "time": 1, "text": "a" }))),
        at("/text/time", ViewProblem::Reserved)
    );
    let icon = json!({ "kind": "icon", "icon": "send" });
    assert_eq!(problem(&icon), at("/icon", ViewProblem::Reserved));
    // A source of the host's own.
    assert_eq!(
        problem(&text(json!({ "bind": "geppio.theme" }))),
        at("/text/bind", ViewProblem::Reserved)
    );
}

#[test]
fn a_kind_newer_than_the_level_is_not_in_it() {
    let view = divider();
    assert_eq!(
        Tree::read(&view, ApiLevel::new(1, 0), &Pointer::root()),
        Err(ApiError::View {
            path: Pointer::root().key("kind"),
            problem: ViewProblem::NotInApi { since: 1 }
        })
    );
}

#[test]
fn a_word_is_of_the_level_of_its_tree() {
    // Each reader alone: a tree of 1.0 is refused at its first kind.
    let root = Pointer::root();
    let at = At::Start(&root);
    let refused = |problem: ViewProblem| at.refuse(problem);
    let newer = || refused(ViewProblem::NotInApi { since: 1 });
    let (before, first) = (ApiLevel::new(1, 0), ApiLevel::new(1, 1));
    assert_eq!(kind(&json!("row"), &at, first), Ok(Kind::Row));
    assert_eq!(kind(&json!("row"), &at, before), Err(newer()));
    assert_eq!(icon(first)(&json!("git"), &at), Ok(Icon::Git));
    assert_eq!(icon(before)(&json!("git"), &at), Err(newer()));
    let end = |level| word(level, Align::parse, Align::since)(&json!("end"), &at);
    assert_eq!(end(first), Ok(Align::End));
    assert_eq!(end(before), Err(newer()));
    for token in ColorToken::ALL {
        let read = |level| color(level)(&json!(token.word()), &at);
        assert_eq!(read(first), Ok(Color::Token(*token)));
        assert_eq!(read(before), Err(newer()));
    }
    for level in [before, first] {
        // A literal is no word of a set, and a kept name is kept at every level.
        let literal = color(level)(&json!("#0a1b2c"), &at);
        assert_eq!(literal, Ok(Color::Literal([0x0a, 0x1b, 0x2c, 0xff])));
        for kept in [
            kind(&json!("canvas"), &at, level).map(drop),
            icon(level)(&json!("send"), &at).map(drop),
        ] {
            assert_eq!(kept, Err(refused(ViewProblem::Reserved)));
        }
        for unknown in ["", "red", "Accent", "0a1b2c"] {
            assert_eq!(
                color(level)(&json!(unknown), &at),
                Err(refused(ViewProblem::Unknown)),
                "{unknown:?}"
            );
        }
    }
}

#[test]
fn a_field_newer_than_the_level_is_not_in_it() {
    // The vocabulary has none yet, so this one is of the test.
    let later = Field {
        name: "later",
        since: 2,
        required: false,
        shape: Shape::Bool,
    };
    let node = with(divider(), "later", json!(true));
    let check = |level: ApiLevel| {
        let (root, members) = (Pointer::root(), node.as_object().unwrap());
        let at = At::Start(&root);
        Fields { members, at: &at }.check(&["kind"], &[later], level)
    };
    assert_eq!(
        check(ApiLevel::CURRENT),
        Err(ApiError::View {
            path: Pointer::root().key("later"),
            problem: ViewProblem::NotInApi { since: 2 }
        })
    );
    assert_eq!(check(ApiLevel::new(1, 2)), Ok(()));
}

#[test]
fn the_first_problem_in_the_order_of_reading_wins() {
    let tab = json!({ "kind": "tab", "key": "a", "label": { "text": "a" } });
    let mut node = json!({
        "kind": "nothing", "style": 1, "later": 1, "key": "", "visible": 1, "value": 1,
        "revision": -1, "children": 1,
    });
    // Each problem of one node, and what puts it right; `null` takes the member out.
    for (path, expected, member, right) in [
        ("/kind", ViewProblem::Unknown, "kind", json!("tab")),
        ("", ViewProblem::Place, "kind", json!("tabs")),
        ("/style", ViewProblem::Reserved, "style", json!(null)),
        ("", ViewProblem::Unknown, "later", json!(null)),
        ("/key", ViewProblem::Grammar, "key", json!("t")),
        ("/visible", ViewProblem::Malformed, "visible", json!(true)),
        (
            "/label",
            ViewProblem::Malformed,
            "label",
            json!({ "text": "t" }),
        ),
        ("/value", ViewProblem::Malformed, "value", json!("b")),
        ("/revision", ViewProblem::Range, "revision", json!(0)),
        (
            "/children",
            ViewProblem::Malformed,
            "children",
            json!([tab]),
        ),
        ("/value", ViewProblem::Unknown, "value", json!("a")),
    ] {
        assert_eq!(problem(&node), at(path, expected), "{member}");
        node = if right.is_null() {
            without(node, member)
        } else {
            with(node, member, right)
        };
    }
    assert!(read(&node).is_ok());
    // The option that is chosen is looked up before the fields after it.
    let node = with(full(Kind::Select), "value", json!("none"));
    let node = with(node, "disabled", json!(1));
    assert_eq!(problem(&node), at("/value", ViewProblem::Unknown));
    // The fields of every kind go in the order of the vocabulary, and its children after them.
    for kind in Kind::ALL {
        let spec = kind.spec();
        let mut names: Vec<&str> = spec.fields.iter().map(|field| field.name).collect();
        names.extend(spec.children.map(|_| "children"));
        let mut node = names
            .iter()
            .fold(full(*kind), |node, name| with(node, name, json!(null)));
        for name in names {
            let (view, start) = placed(*kind, node.clone());
            let place = format!("{start}/{name}");
            assert_eq!(problem(&view), at(&place, ViewProblem::Malformed));
            node[name] = full(*kind)[name].clone();
        }
    }
}

#[test]
fn a_repeated_key_among_siblings_is_refused() {
    let keyed = |key: &str| with(divider(), "key", json!(key));
    let twice = column(alloc::vec![keyed("a"), keyed("a")]);
    assert_eq!(
        problem(&twice),
        at("/children/1/key", ViewProblem::Duplicate)
    );
    // The key of a node that no event names is only its siblings'.
    let nested = column(alloc::vec![keyed("a"), column(alloc::vec![keyed("a")])]);
    assert!(read(&nested).is_ok());
    let rows = list(alloc::vec![("r", Vec::new()), ("r", Vec::new())]);
    assert_eq!(
        problem(&rows),
        at("/children/1/key", ViewProblem::Duplicate)
    );
    let option = json!({ "key": "o", "label": { "text": "o" } });
    let select = with(full(Kind::Select), "options", json!([option, option]));
    assert_eq!(
        problem(&select),
        at("/options/1/key", ViewProblem::Duplicate)
    );
}

#[test]
fn an_interactive_key_repeats_only_across_rows() {
    let go = |label: &str| with(button("go"), "label", json!({ "data": label }));
    let rows = |first: Value, second: Vec<Value>| {
        list(alloc::vec![("r1", alloc::vec![first]), ("r2", second)])
    };
    let nested = |label: &str| column(alloc::vec![go(label)]);
    let across = column(alloc::vec![
        go("outside"),
        rows(go("first"), alloc::vec![nested("second"), button("stop")]),
        with(rows(go("other"), Vec::new()), "key", json!("more")),
        with(full(Kind::Tabs), "key", json!("tabs")),
    ]);
    let read = tree(&across);
    let list_key = || node_key("rows");
    // Each is the one its place says.
    let in_row =
        |list: &str, row: &str| Target::in_row(node_key(list), node_key(row), node_key("go"));
    for (target, label) in [
        (Target::node(node_key("go")), "outside"),
        (in_row("rows", "r1"), "first"),
        (in_row("rows", "r2"), "second"),
        (in_row("more", "r1"), "other"),
    ] {
        let found = read.find(&target).unwrap();
        let label = Text::Data(Data::new(label).unwrap());
        assert_eq!(found.kind(), Kind::Button, "{target:?}");
        assert!(found.texts().eq([("label", &label)]), "{target:?}");
    }
    for (list, held) in [("rows", 2), ("more", 0)] {
        let row = read.find(&Target::row_of(node_key(list), node_key("r2")));
        let found = row.map(|row| (row.kind(), row.children().len()));
        assert_eq!(found, Some((Kind::ListItem, held)), "{list}");
    }
    for absent in [
        // No event names a tab by its own key, nor a row.
        Target::node(node_key("one")),
        Target::node(node_key("r1")),
        // Only inside a row, so only its row says which one it is.
        Target::node(node_key("stop")),
        // Only a list has rows.
        Target::row_of(node_key("tabs"), node_key("one")),
        Target::row_of(list_key(), node_key("go")),
        Target::row_of(node_key("go"), node_key("r1")),
        Target::in_row(list_key(), node_key("r3"), node_key("go")),
    ] {
        assert_eq!(read.find(&absent), None, "{absent:?}");
    }
    // Twice in one row, or twice outside rows, wherever each one is.
    let twice = rows(go("first"), alloc::vec![nested("one"), go("another")]);
    assert_eq!(
        problem(&twice),
        at("/children/1/children/1/key", ViewProblem::Duplicate)
    );
    assert_eq!(
        problem(&column(alloc::vec![nested("one"), nested("another")])),
        at("/children/1/children/0/key", ViewProblem::Duplicate)
    );
    // Closed tabs count too: the key says which one, open or not.
    let tab = |key: &str| json!({ "kind": "tab", "key": key, "label": { "text": key }, "children": [nested(key)] });
    let tabs = with(
        full(Kind::Tabs),
        "children",
        json!([tab("one"), tab("two")]),
    );
    assert_eq!(
        problem(&tabs),
        at(
            "/children/1/children/0/children/0/key",
            ViewProblem::Duplicate
        )
    );
}

#[test]
fn a_copy_button_names_a_text_of_its_own_row_or_of_none() {
    let unknown = |view: &Value, place: &str| {
        assert_eq!(problem(view), at(place, ViewProblem::Unknown), "{view}");
    };
    let rows = |first: Vec<Value>, second: Vec<Value>| list(vec![("r1", first), ("r2", second)]);
    let copy = || copy_button("copy", "said");
    let hidden = with(said(), "visible", json!(false));
    let tab = json!({ "kind": "tab", "key": "a", "label": { "text": "a" }, "children": [said()] });
    let tabs = with(full(Kind::Tabs), "children", json!([tab]));
    for good in [
        column(vec![copy(), said()]),
        column(vec![said(), copy(), copy_button("again", "said")]),
        // Wherever it is, shown or not: whether there is something to copy is not of the tree.
        column(vec![copy(), column(vec![hidden])]),
        column(vec![copy(), with(tabs, "value", json!("a"))]),
        rows(vec![copy(), said()], vec![column(vec![said()]), copy()]),
    ] {
        assert!(read(&good).is_ok(), "{good}");
    }
    let code = with(full(Kind::CodeBlock), "key", json!("said"));
    let keyed = with(divider(), "key", json!("said"));
    for (view, place) in [
        (copy(), "/of"),
        (
            column(vec![said(), copy_button("said it", "Said")]),
            "/children/1/of",
        ),
        (column(vec![code, copy()]), "/children/1/of"),
        (column(vec![keyed, copy()]), "/children/1/of"),
        // A row holds its own, and a text outside rows is of none.
        (
            column(vec![said(), rows(vec![copy()], Vec::new())]),
            "/children/1/children/0/children/0/of",
        ),
        (
            rows(vec![said()], vec![copy()]),
            "/children/1/children/0/of",
        ),
        (
            column(vec![copy(), rows(vec![said()], Vec::new())]),
            "/children/0/of",
        ),
        // The first of two.
        (
            column(vec![copy_button("a", "x"), copy_button("b", "y")]),
            "/children/0/of",
        ),
    ] {
        unknown(&view, place);
    }
    // What is wrong in the rest of its row comes first, and then what it names.
    let row = rows(vec![copy(), button("go"), button("go")], Vec::new());
    let twice = at("/children/0/children/2/key", ViewProblem::Duplicate);
    assert_eq!(problem(&row), twice);
}

#[test]
fn a_node_is_found_wherever_it_may_be() {
    // At the root; and in a tab, hidden, below a node of the same key that no event names.
    let hidden = with(button("inside"), "visible", json!(false));
    let holder = with(column(alloc::vec![hidden]), "key", json!("inside"));
    let tab = with(full(Kind::Tab), "children", json!([holder]));
    let tabs = with(full(Kind::Tabs), "children", json!([tab]));
    let read = tree(&json!({ "kind": "scroll", "key": "page", "children": [tabs] }));
    for (key, kind) in [("page", Kind::Scroll), ("inside", Kind::Button)] {
        let found = read.find(&Target::node(node_key(key)));
        assert_eq!(found.map(Node::kind), Some(kind), "{key}");
    }
}

#[test]
fn a_list_inside_a_row_is_refused() {
    let inner = || {
        [
            list(Vec::new()),
            with(full(Kind::Tabs), "key", json!("inner")),
        ]
    };
    for node in inner() {
        let view = list(alloc::vec![("r", alloc::vec![column(alloc::vec![node])])]);
        assert_eq!(
            problem(&view),
            at("/children/0/children/0/children/0", ViewProblem::Place)
        );
    }
    // After a row, and inside a tab, there may be one.
    let [second, _] = inner();
    let first = with(list(alloc::vec![("r", Vec::new())]), "key", json!("first"));
    let tab = with(full(Kind::Tab), "children", json!([first, second]));
    assert!(read(&with(full(Kind::Tabs), "children", json!([tab]))).is_ok());
}

#[test]
fn a_node_is_only_where_its_kind_may_be() {
    for kind in [Kind::ListItem, Kind::Tab] {
        assert_eq!(problem(&full(kind)), at("", ViewProblem::Place));
        // The place comes before what the node holds.
        let node = with(full(kind), "style", json!({}));
        let inside = column(alloc::vec![node]);
        assert_eq!(problem(&inside), at("/children/0", ViewProblem::Place));
    }
    for (parent, child) in [
        (Kind::List, Kind::Divider),
        (Kind::List, Kind::Tab),
        (Kind::Tabs, Kind::ListItem),
        (Kind::Tabs, Kind::Column),
        (Kind::Empty, Kind::Text),
    ] {
        let view = with(full(parent), "children", json!([full(child)]));
        assert_eq!(
            problem(&view),
            at("/children/0", ViewProblem::Place),
            "{} in {}",
            child.word(),
            parent.word()
        );
    }
}

#[test]
fn every_interactive_kind_requires_its_name() {
    let mut named = 0;
    for kind in Kind::ALL {
        let spec = kind.spec();
        // These are named by their key alone: what they hold is announced by itself.
        // What a button that copies is called is the host's.
        let named_by_key = matches!(
            kind,
            Kind::Scroll | Kind::RichText | Kind::CodeBlock | Kind::CopyButton
        );
        if spec.key == KeyRule::Optional || named_by_key {
            continue;
        }
        let name = if *kind == Kind::ListItem {
            "name"
        } else {
            "label"
        };
        let (view, start) = placed(*kind, without(full(*kind), name));
        assert_eq!(
            problem(&view),
            at(&format!("{start}/{name}"), ViewProblem::Malformed),
            "{}",
            kind.word()
        );
        named += 1;
    }
    assert_eq!(named, 10);
}

#[test]
fn each_member_is_required_or_not_as_the_vocabulary_says() {
    for kind in Kind::ALL {
        let spec = kind.spec();
        let mut members: Vec<(&str, bool)> = alloc::vec![
            ("kind", true),
            ("key", spec.key != KeyRule::Optional),
            ("visible", false),
        ];
        members.extend(spec.fields.iter().map(|field| (field.name, field.required)));
        members.extend(
            spec.children
                .map(|children| ("children", children.required)),
        );
        for (name, required) in members {
            // `null` is never a missing member.
            let (view, start) = placed(*kind, with(full(*kind), name, json!(null)));
            let malformed = at(&format!("{start}/{name}"), ViewProblem::Malformed);
            assert_eq!(problem(&view), malformed, "{} null", kind.word());
            let (view, _) = placed(*kind, without(full(*kind), name));
            // A button that shows only its icon needs one.
            if required || (*kind == Kind::Button && name == "icon") {
                assert_eq!(problem(&view), malformed, "{} without", kind.word());
            } else {
                assert!(read(&view).is_ok(), "{} without {name}", kind.word());
            }
        }
    }
    for field in OPTION {
        let option = json!({ "key": "one", "label": { "text": "o" } });
        let select = |option: Value| with(full(Kind::Select), "options", json!([option]));
        let place = format!("/options/0/{}", field.name);
        let malformed = at(&place, ViewProblem::Malformed);
        let null = with(option.clone(), field.name, json!(null));
        assert_eq!(problem(&select(null)), malformed);
        if field.required {
            assert_eq!(problem(&select(without(option, field.name))), malformed);
        }
    }
}

/// The place, the problem and the tree of each line; `.` is the root.
const PROBLEMS: &str = r##"
. Malformed []
/kind Malformed {}
/kind Malformed {"kind":1}
. Unknown {"kind":"divider","gap":1}
. Unknown {"kind":"divider","children":[]}
. Unknown {"kind":"column","children":[],"wrap":true}
/key Grammar {"kind":"divider","key":"a\nb"}
/visible Malformed {"kind":"divider","visible":"yes"}
/visible/bind Malformed {"kind":"divider","visible":{}}
/visible/bind Grammar {"kind":"divider","visible":{"bind":"ab"}}
/visible Unknown {"kind":"divider","visible":{"bind":"a.b","text":"c"}}
/gap Range {"kind":"column","children":[],"gap":-1}
/gap Range {"kind":"column","children":[],"gap":4096.5}
/gap Malformed {"kind":"column","children":[],"gap":"8px"}
/align Unknown {"kind":"column","children":[],"align":"left"}
/children Malformed {"kind":"column","children":{}}
/text Malformed {"kind":"text","text":"Hello"}
/text/text Malformed {"kind":"text","text":{}}
/text/text Grammar {"kind":"text","text":{"text":"Hello"}}
/text/text Reserved {"kind":"text","text":{"text":"geppio.close"}}
/text Unknown {"kind":"text","text":{"text":"a","data":"b"}}
/text Unknown {"kind":"text","text":{"text":"a","later":1}}
/text Unknown {"kind":"text","text":{"text":"a","bind":"a.b","args":[]}}
/text/args Malformed {"kind":"text","text":{"text":"a","args":"b"}}
/text/args/1 Malformed {"kind":"text","text":{"text":"a","args":["b",1]}}
/text/args TooMany {"kind":"text","text":{"text":"a","args":[1,"","","","","","","",""]}}
/color Unknown {"kind":"text","text":{"data":""},"color":"red"}
/color Grammar {"kind":"text","text":{"data":""},"color":"#FFFFFF"}
/icon Unknown {"kind":"icon","icon":"rocket"}
/icon Malformed {"kind":"button","key":"b","label":{"text":"b"},"iconOnly":true}
/value Malformed {"kind":"toggle","key":"t","label":{"text":"t"},"value":{"bind":"a.b"}}
/value Malformed {"kind":"textField","key":"f","label":{"text":"f"},"value":{"data":"x"}}
/revision Range {"kind":"textField","key":"f","label":{"text":"f"},"revision":-1}
/revision Range {"kind":"textField","key":"f","label":{"text":"f"},"revision":1.5}
/revision Range {"kind":"textField","key":"f","label":{"text":"f"},"revision":9007199254740992}
/options Malformed {"kind":"select","key":"s","label":{"text":"s"},"options":{}}
/options/0 Malformed {"kind":"select","key":"s","label":{"text":"s"},"options":["a"]}
/options/0 Unknown {"kind":"select","key":"s","label":{"text":"s"},"options":[{"icon":"git"}]}
/value Unknown {"kind":"select","key":"s","label":{"text":"s"},"options":[],"value":"a"}
/selected Unknown {"kind":"list","key":"l","label":{"text":"l"},"children":[],"selected":"a"}
/value Unknown {"kind":"tabs","key":"t","label":{"text":"t"},"children":[],"value":"a"}
"##;

#[test]
fn each_problem_names_its_node() {
    let named = |view: &Value| {
        let (path, problem) = problem(view);
        (path, problem.name())
    };
    for line in PROBLEMS.trim().lines() {
        let mut parts = line.splitn(3, ' ');
        let mut next = || parts.next().unwrap();
        let (path, expected, view) = (next(), next(), next());
        let path = path.trim_start_matches('.');
        let view: Value = serde_json::from_str(view).unwrap();
        assert_eq!(named(&view), (path.into(), expected), "{line}");
        // Deeper, the same place under its node.
        let deeper = column(alloc::vec![divider(), view]);
        let path = format!("/children/1{path}");
        assert_eq!(named(&deeper), (path, expected), "{line}");
    }
    // The numbers of a problem are the contract's limits.
    let max = limits::TEXT_DATA_UNITS;
    let long = json!("a".repeat(max + 1));
    assert_eq!(
        problem(&with(full(Kind::TextField), "value", long)),
        at("/value", ViewProblem::TooLong { max })
    );
    let max = limits::TEXT_ARGS;
    let text = json!({ "text": "a", "args": alloc::vec![""; max + 1] });
    assert_eq!(
        problem(&with(full(Kind::Badge), "text", text)),
        at("/text/args", ViewProblem::TooMany { max })
    );
}

#[test]
fn no_error_quotes_the_tree() {
    let secret = "Secret\u{202e}";
    let long = secret.repeat(limits::TEXT_DATA_UNITS);
    let views = [
        json!({ "kind": secret }),
        with(divider(), secret, json!(1)),
        with(divider(), "key", json!(long)),
        with(divider(), "visible", json!({ "bind": secret })),
        with(divider(), "visible", json!({ "bind": "a.b", secret: 1 })),
        column(alloc::vec![
            with(divider(), "key", json!("Secret")),
            with(divider(), "key", json!("Secret")),
        ]),
        json!({ "kind": "text", "text": { "text": secret } }),
        json!({ "kind": "text", "text": { "data": long } }),
        json!({ "kind": "text", "text": { "text": "a" }, "color": secret }),
        json!({ "kind": "icon", "icon": secret }),
        with(full(Kind::Select), "value", json!("Secret")),
        with(full(Kind::Select), "options", json!([{ secret: 1 }])),
    ];
    for view in views {
        let error = read(&view).unwrap_err();
        for shown in [format!("{error}"), format!("{error:?}")] {
            assert!(!shown.contains("Secret"), "{shown}");
            assert!(shown.is_ascii(), "{shown}");
        }
    }
    let read = tree(&with(
        button("Secret"),
        "label",
        json!({ "data": "Secret" }),
    ));
    let shown = format!("{read:?}");
    assert!(!shown.contains("Secret"), "{shown}");
}
