use geppio_plugin_api::limits::TEXT_DATA_UNITS;

use super::*;

use crate::testkit::{
    AREA, LONG, RUN, a_flag, a_text, bind, button, column, field, key, list, node, of_field, piece,
    prepared, rich, row, scroll, segmented, select, set, switch, tabs, text, texts, tree,
};
use crate::words::LINE_SIZE;
use crate::written::{As, MOST};

/// The ids of the nodes, each parent before its children.
fn ids(prepared: &Prepared) -> Vec<String> {
    prepared.pieces().map(|own| own.id().to_string()).collect()
}

/// What the text of the node `id` says now.
fn says(prepared: &Prepared, id: &str, values: &Values) -> Option<String> {
    let What::Text { text, .. } = piece(prepared, id).what() else {
        panic!("{id} is a text");
    };
    text.now(values).map(|words| words.text().to_string())
}

fn fixed(prepared: &Prepared, id: &str) -> Words {
    match piece(prepared, id).what() {
        What::Text {
            text: Worded::Fixed(words),
            ..
        } => words.clone(),
        other => panic!("{id} is a fixed text, not {other:?}"),
    }
}

/// How a node is known from one tree to the next.
fn same(kind: Kind, target: Target) -> Same {
    Arc::new((kind, target))
}

#[test]
fn a_text_is_worked_out_in_the_person_s_language() {
    let view = r#"{"kind":"text","key":"a","text":{"text":"pt"}}"#;
    let in_ = |locale| {
        let prepared = Prepared::new(&tree(view), &texts(), locale, AREA, RUN);
        says(&prepared, "area-a", &Values::default())
    };
    assert_eq!(in_(Locale::En).as_deref(), Some("English"));
    assert_eq!(in_(Locale::PtBr).as_deref(), Some("Brasil"));
}

#[test]
fn each_form_of_a_text_is_drawn_as_the_contract_says() {
    let shown = prepared(&column(
        "",
        &[
            r#"{"kind":"text","key":"key","text":{"text":"lines"}}"#,
            r#"{"kind":"text","key":"args","text":{"text":"count","args":["1","2"]}}"#,
            r#"{"kind":"text","key":"data","text":{"data":"a\nb"}}"#,
            r#"{"kind":"text","key":"bound","text":{"bind":"status.a","text":"go"}}"#,
            r#"{"kind":"text","key":"bare","text":{"bind":"status.a"}}"#,
        ],
    ));
    let none = Values::default();
    let of = |id: &str, values: &Values| says(&shown, id, values);
    assert_eq!(of("area-key", &none).as_deref(), Some("One\nTwo"));
    let filled = "\u{2068}1\u{2069}\u{200e} of \u{2068}2\u{2069}\u{200e}";
    assert_eq!(of("area-args", &none).as_deref(), Some(filled));
    assert_eq!(of("area-data", &none).as_deref(), Some("a\nb"));
    assert_eq!(of("area-bound", &none).as_deref(), Some("Go"));
    assert_eq!(of("area-bare", &none), None);
    let values = set(&none, &[("a", a_text("now"))]);
    assert_eq!(of("area-bound", &values).as_deref(), Some("now"));
    assert_eq!(of("area-bare", &values).as_deref(), Some("now"));
    // A value of the other type is none.
    let values = set(&none, &[("a", a_flag(true))]);
    assert_eq!(of("area-bound", &values).as_deref(), Some("Go"));
    assert_eq!(of("area-bare", &values), None);
}

/// Every text of every kind goes in a place of so many lines as the vocabulary gives it.
#[test]
fn a_text_has_the_lines_that_the_vocabulary_gives_it() {
    use geppio_plugin_api::view::kind::Shape;

    const BOUND: &str = r#"{"bind":"status.a"}"#;
    let nodes = [
        format!(r#"{{"kind":"text","key":"n","text":{BOUND}}}"#),
        format!(r#"{{"kind":"icon","key":"n","icon":"add","label":{BOUND}}}"#),
        format!(r#"{{"kind":"badge","key":"n","text":{BOUND}}}"#),
        format!(r#"{{"kind":"empty","key":"n","title":{BOUND},"body":{BOUND}}}"#),
        format!(r#"{{"kind":"button","key":"n","label":{BOUND}}}"#),
        format!(r#"{{"kind":"textField","key":"n","label":{BOUND},"placeholder":{BOUND}}}"#),
        format!(r#"{{"kind":"toggle","key":"n","label":{BOUND},"value":true}}"#),
        format!(r#"{{"kind":"checkbox","key":"n","label":{BOUND},"value":true}}"#),
        format!(r#"{{"kind":"select","key":"n","label":{BOUND},"options":[]}}"#),
        format!(r#"{{"kind":"segmented","key":"n","label":{BOUND},"options":[]}}"#),
        format!(
            r#"{{"kind":"list","key":"n","label":{BOUND},"children":[{{"kind":"listItem","key":"r","name":{BOUND},"children":[]}}]}}"#
        ),
        format!(
            r#"{{"kind":"tabs","key":"n","label":{BOUND},"value":"t","children":[{{"kind":"tab","key":"t","label":{BOUND}}}]}}"#
        ),
    ];
    let mut kinds = std::collections::BTreeSet::new();
    for view in nodes {
        let shown = prepared(&view);
        for own in shown.pieces() {
            let texts: Vec<&Worded> = match own.what() {
                What::Text { text, .. } | What::Badge { text, .. } => vec![text],
                What::Icon { label, .. } => label.iter().collect(),
                What::Empty { title, body, .. } => std::iter::once(title).chain(body).collect(),
                What::TextField {
                    label, placeholder, ..
                } => std::iter::once(label).chain(placeholder).collect(),
                What::Button { label, .. }
                | What::List { label, .. }
                | What::ListItem { name: label }
                | What::Tabs { label, .. }
                | What::Tab { label } => vec![label],
                What::Toggle(own) | What::Checkbox(own) => vec![&own.label],
                What::Select(own) | What::Segmented(own) => vec![&own.label],
                What::Column(_)
                | What::Row(_)
                | What::Scroll
                | What::Divider
                | What::Written { .. }
                | What::Copy { .. } => vec![],
            };
            let given: Vec<Lines> = texts
                .into_iter()
                .map(|text| match text {
                    Worded::Bound { lines, .. } => *lines,
                    Worded::Fixed(words) => panic!("every text is bound, not {words:?}"),
                })
                .collect();
            let fields = own.kind().spec().fields.iter();
            let said: Vec<Lines> = fields
                .filter_map(|field| match field.shape {
                    Shape::Text(lines) => Some(lines),
                    _ => None,
                })
                .collect();
            assert_eq!(given, said, "{:?}", own.kind());
            kinds.insert(own.kind().word());
        }
    }
    let without = [
        Kind::Column,
        Kind::Row,
        Kind::Scroll,
        Kind::Divider,
        Kind::RichText,
        Kind::CodeBlock,
        Kind::CopyButton,
    ];
    assert_eq!(kinds.len() + without.len(), Kind::ALL.len(), "{kinds:?}");
}

#[test]
fn an_option_is_worked_out_with_its_node() {
    let shown = prepared(
        r#"{"kind":"select","key":"n","label":{"text":"name"},"value":"b","options":[{"key":"a","label":{"text":"go"},"disabled":{"bind":"status.no"}},{"key":"b","label":{"data":"x\ny"}}]}"#,
    );
    let What::Select(choice) = shown.root().what() else {
        panic!("it is a select");
    };
    let values = Values::default();
    let labels: Vec<_> = choice
        .options
        .iter()
        .map(|own| own.label.now(&values).unwrap().text().to_string())
        .collect();
    assert_eq!(labels, ["Go", "x y"]);
    assert_eq!(choice.value, Some(key("b")));
    assert_eq!(shown.reads(), [bind("status.no")]);
}

#[test]
fn an_id_says_the_key_or_the_place() {
    let shown = prepared(&column(
        "",
        &[
            &row("", &[&text("a B", "x", ""), r#"{"kind":"divider"}"#]),
            &list(
                "rows",
                &[
                    ("r.1", "", &[r#"{"kind":"divider"}"#, &button("go", "")]),
                    ("r2", "", &[]),
                ],
                "",
            ),
            &column(r#""key":"box""#, &[r#"{"kind":"divider"}"#]),
        ],
    ));
    assert_eq!(
        ids(&shown),
        [
            "area-at",
            "area-at-0",
            "area-2-a-b",
            "area-at-0-1",
            "area-rows",
            "area-rows-2-r-1",
            "area-rows-2-r-1-at-0",
            "area-rows-2-r-1-go",
            "area-rows-r2",
            "area-box",
            "area-at-2-0",
        ]
    );
}

#[test]
fn no_two_nodes_have_one_id() {
    let texts: Vec<String> = ["a.b", "a b", "a-b-2", "a/b", "a_b"]
        .iter()
        .map(|key| text(key, "x", ""))
        .collect();
    let children: Vec<&str> = texts.iter().map(String::as_str).collect();
    let shown = prepared(&column("", &children));
    assert_eq!(
        ids(&shown)[1..],
        [
            "area-2-a-b",
            "area-2-a-b-2",
            "area-3-a-b-2",
            "area-2-a-b-3",
            "area-2-a-b-4"
        ]
    );
    for id in ids(&shown) {
        assert!(geppui::automation::well_formed(&id), "{id}");
    }
    // The number after a name is one that no node has: here the divider is `area-at-2` by its
    // place.
    let (a, b, at) = (text("a", "x", ""), text("b", "x", ""), text("at", "x", ""));
    let divider = r#"{"kind":"divider"}"#;
    let shown = prepared(&column("", &[&a, &b, divider, &at]));
    assert_eq!(
        ids(&shown),
        ["area-at", "area-a", "area-b", "area-at-2", "area-at-3"]
    );
}

/// What the drawing adds to the id of a node is never the id of another: a label, a row of a list,
/// a tab, the bar of a scroll and what stands for the rest. The person's keys are many words or a
/// number by themselves, and an id says how many.
#[test]
fn an_id_says_where_a_key_ends() {
    let keys = [
        "on",
        "on-label",
        "2",
        "row-1",
        "tab-1",
        "not-shown",
        "s-scrollbar-y",
    ];
    let texts = keys.map(|key| text(key, "x", ""));
    let shown = prepared(&column("", &texts.each_ref().map(String::as_str)));
    assert_eq!(
        ids(&shown)[1..],
        [
            "area-on",
            "area-2-on-label",
            "area-1-2",
            "area-2-row-1",
            "area-2-tab-1",
            "area-2-not-shown",
            "area-3-s-scrollbar-y",
        ]
    );
}

/// Whether anything in it scrolls, hidden or not: only then does a draw go by heights.
#[test]
fn a_tree_says_whether_it_scrolls() {
    let hidden = r#"{"kind":"scroll","key":"s","visible":false,"children":[]}"#;
    assert!(!prepared(&text("t", "x", "")).scrolls());
    assert!(prepared(&column("", &[&row("", &[hidden])])).scrolls());
    assert!(prepared(&list("rows", &[], "")).scrolls());
}

#[test]
fn events_name_a_node_by_its_place_in_a_row() {
    let shown = prepared(&column(
        "",
        &[
            &button("go", ""),
            &list(
                "rows",
                &[("r", "", &[&button("go", ""), &text("t", "x", "")])],
                "",
            ),
        ],
    ));
    let of = |id: &str| piece(&shown, id).same().map(|same| same.1.clone());
    assert_eq!(of("area-go"), Some(node("go")));
    assert_eq!(of("area-rows"), Some(node("rows")));
    assert_eq!(
        of("area-rows-r"),
        Some(Target::row_of(key("rows"), key("r")))
    );
    let inside = Target::in_row(key("rows"), key("r"), key("go"));
    assert_eq!(of("area-rows-r-go"), Some(inside));
    assert_eq!(of("area-rows-r-t"), None, "a text is no place of an event");
    assert_eq!(of("area-at"), None);
}

#[test]
fn a_tree_says_each_value_it_shows_once() {
    let shown = prepared(&column(
        "",
        &[
            r#"{"kind":"text","text":{"bind":"status.b"},"visible":{"bind":"status.c"}}"#,
            r#"{"kind":"text","text":{"bind":"status.b","text":"go"}}"#,
            &button("go", r#""disabled":{"bind":"status.a"}"#),
        ],
    ));
    assert_eq!(
        shown.reads(),
        ["status.a", "status.b", "status.c"].map(bind)
    );
}

/// The texts with a format are said apart, each once for each way in which it is read: only for those
/// is something to be read off the interface's thread.
#[test]
fn a_tree_says_which_texts_are_read_for_it() {
    let shown = prepared(&column(
        "",
        &[
            &of_field("richText", "a", "one", ""),
            &of_field("richText", "b", "one", r#""growing":{"bind":"status.on"}"#),
            &of_field("codeBlock", "c", "one", ""),
            &of_field("codeBlock", "d", "two", r#""language":"rust""#),
            &rich("e", "x", ""),
            r#"{"kind":"text","text":{"bind":"status.three"}}"#,
        ],
    ));
    let written = shown.written().iter().map(|(bind, how)| {
        let how = match how {
            As::Formatted => "with a format",
            As::Code => "as a code",
        };
        (bind.clone(), how)
    });
    let written: Vec<_> = written.collect();
    let all = [
        ("status.one", "with a format"),
        ("status.one", "as a code"),
        ("status.two", "as a code"),
    ];
    assert_eq!(written, all.map(|(own, how)| (bind(own), how)));
    assert_eq!(shown.reads(), ["status.on", "status.three"].map(bind));
}

/// The blocks of a text are told apart from those of every other node by a number, so each node has as
/// many as a text may have blocks, and one for the line that says that it goes on.
#[test]
fn a_node_has_numbers_of_its_own() {
    let texts: Vec<String> = (0..500).map(|n| rich(&format!("t{n}"), "x", "")).collect();
    let children: Vec<&str> = texts.iter().map(String::as_str).collect();
    let shown = prepared(&column("", &children));
    let mut spaces: Vec<u64> = shown.pieces().map(|own| own.space()).collect();
    assert!(spaces.iter().all(|own| own.is_multiple_of(SPACES)));
    spaces.sort_unstable();
    spaces.dedup();
    assert_eq!(spaces.len(), 501);
}

/// A text of the tables is held once, however many nodes show it, or a tree of one frame could
/// take fifty megabytes.
#[test]
fn a_text_of_the_tables_is_held_once() {
    let shown = prepared(&column(
        "",
        &[
            r#"{"kind":"text","key":"a","text":{"text":"long"}}"#,
            r#"{"kind":"text","key":"b","text":{"text":"long"}}"#,
        ],
    ));
    let (a, b) = (fixed(&shown, "area-a"), fixed(&shown, "area-b"));
    assert!(Arc::ptr_eq(a.text(), b.text()));
}

/// With an argument, each is another text: what is past the limit of a tree is cut.
#[test]
fn the_texts_of_a_tree_have_a_limit() {
    let one = r#"{"kind":"text","text":{"text":"longer","args":["abc"]}}"#;
    // The argument is held apart by two marks of direction.
    let whole = LINE_SIZE + LONG + 2;
    let fits = TREE_SIZE / whole;
    let children = vec![one; fits + 2];
    let shown = prepared(&column("", &children));
    let sizes: Vec<usize> = shown
        .root()
        .children()
        .iter()
        .map(|own| {
            let What::Text {
                text: Worded::Fixed(words),
                ..
            } = own.what()
            else {
                panic!("it is a fixed text");
            };
            words.size()
        })
        .collect();
    assert!(
        sizes[..fits].iter().all(|size| *size >= whole),
        "{:?}",
        &sizes[..2]
    );
    assert!(sizes[fits] < whole, "{}", sizes[fits]);
    assert_eq!(sizes[fits + 1], LINE_SIZE + 1, "the ellipsis alone");
}

/// The texts with a format that are written in a tree have one room together: the last of thirty, which
/// would fit by itself, is cut.
#[test]
fn the_written_texts_of_a_tree_share_their_room() {
    let blocks = TEXT_DATA_UNITS / 3;
    let long = "a\n\n".repeat(blocks);
    let own: Vec<String> = (0..30).map(|n| rich(&format!("t{n}"), &long, "")).collect();
    let own: Vec<&str> = own.iter().map(String::as_str).collect();
    let shown = prepared(&column("", &own));
    let values = Values::default();
    let read = |n: usize| {
        let What::Written { text, .. } = piece(&shown, &format!("area-t{n}")).what() else {
            panic!("it is a written text");
        };
        text.now(&values).expect("it says something").clone()
    };
    let all: Vec<_> = (0..30).map(read).collect();
    assert_eq!((all[0].count(), all[0].is_cut()), (blocks, false));
    assert!(all[29].is_cut() && !all[29].goes_on() && all[29].count() < blocks);
    let held: usize = all.iter().map(|own| own.weight()).sum();
    assert!(held <= MOST && held > MOST / 4 * 3, "{held}");
}

#[test]
fn a_node_is_known_by_its_kind_and_its_place() {
    let shown = prepared(&column("", &[&button("go", ""), &scroll("s", &[])]));
    assert!(shown.holds(&same(Kind::Button, node("go"))));
    assert!(shown.holds(&same(Kind::Scroll, node("s"))));
    assert!(!shown.holds(&same(Kind::TextField, node("go"))));
    assert!(!shown.holds(&same(Kind::Button, node("s"))));
    let found = |key: &str| shown.find(&node(key)).map(|own| own.id().to_string());
    assert_eq!(found("go").as_deref(), Some("area-go"));
    assert_eq!(found("gone"), None);
}

/// What a control holds goes on while it is hidden or in a closed tab, so those are here too; what
/// holds nothing that a person changes is not.
#[test]
fn a_tree_says_which_nodes_hold_something() {
    let shown = prepared(&column(
        "",
        &[
            &row(r#""visible":false"#, &[&field("text", "")]),
            &tabs(
                "tabs",
                "one",
                &[
                    ("one", &[&switch("toggle", "on", "")]),
                    ("two", &[&switch("checkbox", "box", "")]),
                ],
                "",
            ),
            &select("menu", &["a"], ""),
            &segmented("beside", &["a"], ""),
            &list("rows", &[("r", "", &[&switch("toggle", "on", "")])], ""),
            &scroll("s", &[&button("go", ""), &text("t", "x", "")]),
        ],
    ));
    let ids: Vec<&str> = shown.holders().iter().map(|own| &**own.id()).collect();
    assert_eq!(
        ids,
        [
            "area-text",
            "area-on",
            "area-box",
            "area-tabs",
            "area-menu",
            "area-beside",
            "area-rows-r-on",
            "area-rows",
        ]
    );
}

/// The id of an option is of the option alone, whatever the keys of the nodes and of the other
/// options.
#[test]
fn an_option_has_an_id_of_its_own() {
    let shown = prepared(&column(
        "",
        &[
            &segmented("a", &["b", "c.d", "c d"], ""),
            &button("a-b", ""),
        ],
    ));
    let What::Segmented(choice) = piece(&shown, "area-a").what() else {
        panic!("it is a segmented");
    };
    let ids: Vec<&str> = choice.options.iter().map(|own| &*own.id).collect();
    assert_eq!(ids, ["area-a-b", "area-a-2-c-d", "area-a-2-c-d-2"]);
    let button = shown.find(&node("a-b")).unwrap();
    assert_eq!(&**button.id(), "area-2-a-b");
}

#[test]
fn a_node_answers_while_nothing_hides_or_disables_it() {
    let shown = prepared(&column(
        r#""visible":{"bind":"status.all"}"#,
        &[
            &row(
                r#""visible":{"bind":"status.part"}"#,
                &[&button("deep", ""), &button("off", r#""disabled":true"#)],
            ),
            &button("bound", r#""disabled":{"bind":"status.no"}"#),
            &button("hidden", r#""visible":false"#),
        ],
    ));
    let answers = |fields: &[(&str, bool)]| {
        let fields: Vec<_> = fields
            .iter()
            .map(|(field, on)| (*field, a_flag(*on)))
            .collect();
        let values = set(&Values::default(), &fields);
        ["deep", "off", "bound", "hidden", "gone"]
            .map(|key| shown.answers(&same(Kind::Button, node(key)), &values))
    };
    let (no, yes) = (false, true);
    assert_eq!(answers(&[]), [no, no, no, no, no]);
    assert_eq!(answers(&[("all", yes)]), [no, no, yes, no, no]);
    assert_eq!(
        answers(&[("all", yes), ("part", yes)]),
        [yes, no, yes, no, no]
    );
    assert_eq!(answers(&[("all", yes), ("no", yes)]), [no, no, no, no, no]);
}
