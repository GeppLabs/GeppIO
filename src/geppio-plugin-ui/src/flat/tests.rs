use geppio_plugin_api::view::kind::Kind;
use geppui::RichText;

use super::*;
use crate::kept::Text;
use crate::prepared::Same;
use crate::testkit::{
    Sets, a_flag, a_text, button, column, field, key, list, node, of_field, piece, prepared, rich,
    row, scroll, segmented, set, switch, tabs, text,
};
use crate::values::Values;

/// What `look` sees of `tree` with these values, and with the first tab of each `tabs` open.
fn now<R>(tree: &Prepared, values: &Values, look: impl FnOnce(Now<'_>) -> R) -> R {
    let first = |same: &Same| {
        let piece = tree.find(&same.1)?;
        piece.children().first()?.key().cloned()
    };
    let text = |own: &Piece| {
        let What::Written { text, .. } = own.what() else {
            return None;
        };
        let read = text.now(values)?.clone();
        let drawn = RichText::new(format!("{}-text", own.id()));
        drawn.set_from(0, read.from(0).map(|own| own.block.clone()));
        let rows = std::rc::Rc::default();
        let mut text = Text {
            drawn,
            read,
            is_whole: true,
            rows,
            nth: 1,
            others: 1,
        };
        text.rows = rows_of(&text, 0).into();
        Some(text)
    };
    look(Now {
        values,
        chosen: &first,
        text: &text,
        copies: &|_| true,
    })
}

/// The whole area, the same way.
fn laid(tree: &Arc<Prepared>, values: &Values) -> Laid {
    now(tree, values, |now| Laid::new(tree, None, now, 1))
}

/// The id of each part, without the area's, and the space above it, below it and at its sides, but
/// for what all of them have free around them.
fn parts(tree: &Arc<Prepared>, values: &Values) -> Vec<(String, [f32; 3])> {
    let laid = laid(tree, values);
    let last = laid.count() - 1;
    let each = (0..=last).map(|index| {
        let mut part = *laid.part(index);
        part.side -= RING;
        part.above -= if index == 0 { RING } else { 0.0 };
        part.below -= if index == last { RING } else { 0.0 };
        let node = laid.node(&part).expect("the tree is there");
        let id = node.id().trim_start_matches("area-").to_owned();
        (id, [part.above, part.below, part.side])
    });
    each.collect()
}

fn of(all: &[(&str, [f32; 3])]) -> Vec<(String, [f32; 3])> {
    let each = all.iter().map(|(id, space)| ((*id).to_owned(), *space));
    each.collect()
}

/// Columns in one another are one column: what they had between them, above and at the sides is what
/// each part has. A column that has nothing in it has its own space all the same.
#[test]
fn columns_in_one_another_are_one() {
    let (a, b, c) = (text("a", "x", ""), text("b", "x", ""), text("c", "x", ""));
    let inside = column(r#""gap":3,"padding":5"#, &[&a, &b]);
    let empty = column(r#""padding":7"#, &[]);
    let view = column(r#""gap":20,"padding":100"#, &[&inside, &empty, &c]);
    let tree = prepared(&view);
    assert_eq!(
        parts(&tree, &Values::default()),
        of(&[
            ("a", [100.0 + 5.0, 0.0, 105.0]),
            ("b", [3.0, 0.0, 105.0]),
            ("c", [5.0 + 20.0 + 14.0 + 20.0, 100.0, 100.0]),
        ])
    );
}

/// A node that is hidden is no part, and takes the space beside it with it. So does a badge without
/// anything to see. Of an open tab that is hidden there is nothing.
#[test]
fn what_is_hidden_is_no_part() {
    let when = r#""visible":{"bind":"status.on"}"#;
    let badge = r#"{"kind":"badge","key":"none","text":{"bind":"status.text"}}"#;
    let all = [text("a", "x", ""), text("b", "x", when), text("c", "x", "")];
    let open = tabs("t", "one", &[("one", &[&text("in", "x", "")])], "");
    let key = r#""kind":"tab","key":"one""#;
    let open = open.replacen(key, &format!("{key},{when}"), 1);
    let view = column(r#""gap":4"#, &[&all[0], &all[1], badge, &all[2], &open]);
    let tree = prepared(&view);
    let ids = |values: &Values| -> Vec<String> {
        parts(&tree, values).into_iter().map(|(id, _)| id).collect()
    };
    let hidden = Values::default();
    assert_eq!(ids(&hidden), ["a", "c", "t"]);
    assert_eq!(parts(&tree, &hidden)[1].1[0], 4.0);
    let on = set(&hidden, &[("on", a_flag(true))]);
    assert_eq!(ids(&on), ["a", "b", "c", "t", "in"]);
}

/// The titles of `tabs` are a part, and what is in the open one comes after them, as parts of a
/// group. A closed tab has none, and one that holds nothing goes with its titles.
#[test]
fn an_open_tab_is_a_group_of_parts() {
    let (a, b, c) = (text("a", "x", ""), text("b", "x", ""), text("c", "x", ""));
    let inner = tabs("in", "one", &[("one", &[&b])], "");
    let empty = tabs("no", "none", &[("none", &[])], "");
    let outer = tabs(
        "out",
        "first",
        &[("first", &[&a, &inner, &empty]), ("other", &[&c])],
        "",
    );
    let tree = prepared(&column("", &[&outer, &c.replace(r#""c""#, r#""d""#)]));
    let laid = laid(&tree, &Values::default());
    let ids: Vec<String> = parts(&tree, &Values::default())
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(ids, ["out", "a", "in", "b", "no", "d"]);
    let groups: Vec<Vec<String>> = (0..laid.count())
        .map(|index| {
            let around = laid.tabs_of(index).into_iter();
            around
                .map(|tab| laid.tab(tab).expect("it is open").id().to_string())
                .collect()
        })
        .collect();
    assert_eq!(
        groups,
        [
            vec![],
            vec!["area-first"],
            vec!["area-first"],
            vec!["area-first", "area-one"],
            vec!["area-first"],
            vec![]
        ]
    );
    let empty = (0..laid.count()).map(|index| laid.empty_tab(laid.part(index)));
    let empty = empty.map(|tab| tab.map(|tab| tab.id().to_string()));
    let empty: Vec<_> = empty.collect();
    let none = Some("area-none".to_owned());
    assert_eq!(empty, [None, None, None, None, none, None]);
}

/// Each block of a text with a format is a part by a number of its own, which it keeps while the text and
/// what is above it grow. The space above its node is that of the first, and the library's is between
/// them. Tab stops at those with a control.
#[test]
fn each_block_is_a_part() {
    let code = "```\nthree\n```";
    let all = [
        text("a", "x", ""),
        rich("t", &format!("one\n\ntwo\n\n{code}"), ""),
        rich("empty", "", ""),
        rich("u", "one", ""),
        rich("v", code, ""),
        button("go", ""),
    ];
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let tree = prepared(&column(r#""gap":5,"padding":3"#, &all));
    let laid = laid(&tree, &Values::default());
    let parts: Vec<_> = (0..laid.count())
        .map(|index| (laid.part(index).key(), laid.part(index).above))
        .collect();
    let of = |id: &str| piece(&tree, id).space();
    let t = of("area-t");
    assert_eq!(
        parts,
        [
            (of("area-a"), 3.0 + RING),
            (t, 5.0),
            (t + 1, 0.0),
            (t + 2, 0.0),
            (of("area-u"), 5.0),
            (of("area-v"), 5.0),
            (of("area-go"), 5.0),
        ]
    );
    let texts: Vec<_> = (0..laid.count()).map(|index| laid.block(index)).collect();
    let (first, second, third) = (Some(0), Some(1), Some(2));
    assert_eq!(texts, [None, first, second, third, first, first, None]);
    let same = piece(&tree, "area-t").same().expect("events name it");
    assert_eq!(laid.index_of(&tree.way_to(same)), Some(1));
    let (forward, backward) = (TabWay::Forward, TabWay::Backward);
    for (among, way, stop) in [
        (0..7, forward, Some(3)),
        (0..3, forward, None),
        (4..7, forward, Some(5)),
        (3..4, backward, Some(3)),
        (0..7, backward, Some(6)),
        (0..6, backward, Some(5)),
        (0..5, backward, Some(3)),
        (1..3, backward, None),
    ] {
        assert_eq!(laid.stop(among.clone(), way), stop, "{among:?}, {way:?}");
    }
}

/// What is not one below the other all over the width is one part: a row, a list, a `scroll`, and
/// what a column gives only the width that it needs.
#[test]
fn the_rest_is_one_part_each() {
    let in_it = [text("t1", "x", ""), text("t2", "x", "")];
    let two = [in_it[0].as_str(), in_it[1].as_str()];
    let narrow = column(r#""align":"center""#, &[&column(r#""key":"n""#, &two)]);
    let other = [
        text("u1", "x", "").replace("u1", "u"),
        row(r#""key":"r""#, &[&column("", &[&text("v", "x", "")])]),
        list("l", &[("one", "", &[])], ""),
        scroll("s", &[&text("w", "x", "")]),
    ];
    let mut all = vec![narrow.as_str()];
    all.extend(other.iter().map(String::as_str));
    let tree = prepared(&column("", &all));
    let kinds: Vec<Kind> = {
        let laid = laid(&tree, &Values::default());
        let each = (0..laid.count()).map(|index| laid.node(laid.part(index)).unwrap().kind());
        each.collect()
    };
    assert_eq!(
        kinds,
        [
            Kind::Column,
            Kind::Text,
            Kind::Row,
            Kind::List,
            Kind::Scroll
        ]
    );
}

/// The part that a node is in, by the way to it: a control in a row in an open tab, the titles, and
/// nothing for what is in a closed one.
#[test]
fn a_node_is_in_one_part() {
    let a = row("", &[&button("go", "")]);
    let all = tabs(
        "t",
        "one",
        &[("one", &[&a]), ("two", &[&button("no", "")])],
        "",
    );
    let tree = prepared(&column("", &[&text("x", "x", ""), &all]));
    let laid = laid(&tree, &Values::default());
    let index = |own: &str| {
        let same = piece(&tree, own).same().expect("events name it");
        laid.index_of(&tree.way_to(same))
    };
    assert_eq!(index("area-t"), Some(1));
    assert_eq!(index("area-go"), Some(2));
    assert_eq!(index("area-no"), None);
    assert_eq!(laid.index_of(&[]), None);
}

/// Tab stops where a control can be used now: not in one that is disabled or hidden, nor in a list
/// without rows, and in something that holds any that it stops in.
#[test]
fn tab_stops_where_a_control_can_be_used() {
    let off = r#""disabled":true"#;
    let when = r#""visible":{"bind":"status.on"}"#;
    let options = segmented("g", &["a", "b"], "").replacen(
        r#""key":"a","#,
        r#""key":"a","disabled":true,"#,
        1,
    );
    let nodes = [
        (text("a", "x", ""), false),
        (button("b", off), false),
        (button("c", ""), true),
        (field("d", off), false),
        (switch("toggle", "e", ""), true),
        (list("f", &[], ""), false),
        (options, true),
        (row("", &[&button("h", off)]), false),
        (row("", &[&text("i", "x", ""), &button("j", "")]), true),
        (row("", &[&button("k", when)]), false),
        (scroll("s", &[]), true),
    ];
    let all: Vec<&str> = nodes.iter().map(|(own, _)| own.as_str()).collect();
    let tree = prepared(&column("", &all));
    let laid = laid(&tree, &Values::default());
    let there: Vec<bool> = nodes.iter().map(|(_, stops)| *stops).collect();
    let stops: Vec<bool> = (0..laid.count())
        .map(|index| laid.stop(index..index + 1, TabWay::Forward) == Some(index))
        .collect();
    assert_eq!(stops, there);
    assert_eq!(laid.stop(0..11, TabWay::Forward), Some(2));
    assert_eq!(laid.stop(0..6, TabWay::Backward), Some(4));
    assert_eq!(laid.stop(0..2, TabWay::Backward), None);
    assert_eq!(laid.stop(3..4, TabWay::Forward), None);
    assert_eq!(laid.stop(11..11, TabWay::Forward), None);
}

/// The control in a part that a person comes to first, from above and from below: the tree says so,
/// before any of it is drawn. In `tabs` it is one of the open tab, and in a list the list.
#[test]
fn a_part_is_entered_at_one_of_its_ends() {
    let when = r#""visible":{"bind":"status.on"}"#;
    let (one, two, x) = (button("one", ""), button("two", ""), text("x", "x", ""));
    let in_tab = button("in", "");
    let of_tabs = |key: &str| {
        let open: [&str; 1] = [&in_tab.replace(r#""in""#, &format!(r#""in{key}""#))];
        let other = [button(&format!("no-{key}"), "")];
        let all: [(&str, &[&str]); 2] = [("a", &open), ("b", &[&other[0]])];
        tabs(key, "a", &all, "")
    };
    let row_of_a_list = button("of-a-row", "");
    let nodes = [
        (row("", &[&x, &one, &two]), Some(("one", "two"))),
        (row("", &[&of_tabs("t")]), Some(("t", "int"))),
        (of_tabs("u"), Some(("u", "u"))),
        (scroll("s", &[&button("ins", "")]), Some(("s", "ins"))),
        (
            list("l", &[("r", "", &[&row_of_a_list])], ""),
            Some(("l", "l")),
        ),
        (row("", &[&button("off", r#""disabled":true"#)]), None),
        (
            row("", &[&button("hidden", when), &button("k", "")]),
            Some(("k", "k")),
        ),
    ];
    for (view, ends) in &nodes {
        let tree = prepared(&column("", &[view]));
        let ends = ends.map(|(first, last)| [first, last].map(|own| Some(format!("area-{own}"))));
        let laid = laid(&tree, &Values::default());
        let found = [TabWay::Forward, TabWay::Backward].map(|way| {
            let stop = now(&tree, &Values::default(), |now| laid.stop_in(0, way, now));
            stop.map(|own| own.id().to_string())
        });
        assert_eq!(found, ends.unwrap_or_default(), "{view}");
    }
}

/// A text that goes on in other lines is as high as it has lines at a width, about; one that does
/// not has its lines whatever the width.
#[test]
fn a_height_goes_by_the_width() {
    let long = "word ".repeat(100);
    let all = [
        text("wraps", &long, r#""wrap":true"#),
        text("cut", &long, ""),
        text("lines", "a\\nb\\nc", ""),
        button("go", ""),
    ];
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let tree = prepared(&column(r#""gap":4"#, &all));
    let laid = laid(&tree, &Values::default());
    let free = |index: usize| if index % 3 == 0 { RING } else { 0.0 };
    let at = |index: usize, width: f32| laid.part(index).height(width + 2.0 * RING) - free(index);
    assert!(at(0, 200.0) > 10.0 * 18.0, "{}", at(0, 200.0));
    assert!(at(0, 200.0) >= 1.8 * at(0, 400.0));
    assert_eq!(at(1, 200.0), 4.0 + 18.0);
    assert_eq!(at(1, 50.0), at(1, 500.0));
    assert_eq!(at(2, 200.0), 4.0 + 3.0 * 18.0);
    assert_eq!(at(3, 200.0), 4.0 + 28.0);
}

/// Parts are like those before when all that changed is how far a text goes on in its last block, and then
/// nobody goes over them again. With one more, one that is higher or more blocks replaced they are others.
#[test]
fn parts_are_like_those_before_where_a_block_goes_on() {
    let own = r#"{"kind":"text","key":"a","text":{"bind":"status.a"},"wrap":true}"#;
    let tree = prepared(&column("", &[own, &of_field("richText", "t", "b", "")]));
    let (mut sets, said) = (Sets::default(), "One\n\nTwo");
    let mut laid = |above: &str, said: &str| {
        let values = sets.set(&tree, &[("a", a_text(above)), ("b", a_text(said))]);
        laid(&tree, &values)
    };
    let first = laid("x", said);
    assert!(laid("x", said).is_like(&first));
    let more = laid("x", "One\n\nTwo and many words more");
    assert!(more.is_like(&first));
    assert!(more.part(2).height(40.0) > first.part(2).height(40.0));
    for (above, said) in [("x\ny", said), ("x", "One\n\nTwo\n\nThree"), ("x", "One")] {
        assert!(!laid(above, said).is_like(&first), "{above}, {said}");
    }
    let mut another = laid("x", said);
    another.texts[0].others = 2;
    assert!(!another.is_like(&first));
}

/// Nothing of a tree is kept: once it is let go of there is nothing to draw. What was read of its texts is
/// not held here either.
#[test]
fn the_tree_is_not_kept() {
    let tree = prepared(&column("", &[&text("a", "x", ""), &rich("t", "x", "")]));
    let laid = now(&tree, &Values::default(), |now| {
        Laid::new(&tree, None, now, 7)
    });
    assert_eq!((Arc::strong_count(&tree), laid.contents), (1, 7));
    let What::Written { text, .. } = piece(&tree, "area-t").what() else {
        panic!("it is a written text");
    };
    assert_eq!(text.now(&Values::default()).map(Arc::strong_count), Some(1));
    assert!(laid.node(laid.part(0)).is_some());
    drop(tree);
    assert!(laid.node(laid.part(0)).is_none());
}

/// A `scroll` is laid flat by itself: what is in it, and nothing of what is around it.
#[test]
fn a_scroll_has_its_own_parts() {
    let inside = scroll("s", &[&text("a", "x", ""), &text("b", "x", "")]);
    let tree = prepared(&column(r#""padding":12"#, &[&text("t", "x", ""), &inside]));
    let own = tree.find(&node("s")).expect("it is there");
    let laid = now(&tree, &Values::default(), |now| {
        Laid::new(&tree, Some(own), now, 1)
    });
    assert_eq!(laid.count(), 2);
    let (first, last) = (laid.part(0), laid.part(1));
    assert_eq!((first.above, first.below, first.side), (RING, 0.0, RING));
    assert_eq!((last.above, last.below, last.side), (0.0, RING, RING));
    let first = laid.node(laid.part(0)).expect("the tree is there");
    assert_eq!(first.key(), Some(&key("a")));
}
