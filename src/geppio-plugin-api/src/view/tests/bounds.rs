//! The limits of a tree at their value and one past it, and what they leave of a frame.

use super::*;
use crate::error::FrameProblem;
use crate::protocol::{Channel, FRAME_LIMITS, MethodCall, Received, ReplyError, ToHost};

#[test]
fn the_node_and_depth_limits_are_exact() {
    let max = limits::TREE_NODES;
    let full = |n: usize| column(alloc::vec![divider(); n - 1]);
    assert_eq!(tree(&full(max)).nodes().count(), max);
    // Nothing of a node past a limit is looked at.
    let past = [divider(), json!(null), json!({ "style": {} })];
    for last in &past {
        let mut children = alloc::vec![divider(); max - 1];
        children.push(last.clone());
        assert_eq!(
            problem(&column(children)),
            at("/children/4095", ViewProblem::TooMany { max })
        );
    }
    // An option counts as a node.
    let options = |n: usize| -> Vec<Value> {
        (0..n)
            .map(|i| json!({ "key": format!("{i}"), "label": { "data": "" } }))
            .collect()
    };
    let select = |n: usize| {
        let node = json!({ "kind": "select", "key": "s", "label": { "text": "s" } });
        column(alloc::vec![with(node, "options", options(n).into())])
    };
    assert!(read(&select(max - 2)).is_ok());
    for last in [json!({}), json!(null)] {
        let mut view = select(max - 1);
        view["children"][0]["options"][max - 2] = last;
        assert_eq!(
            problem(&view),
            at("/children/0/options/4094", ViewProblem::TooMany { max })
        );
    }
    let deep = limits::TREE_DEPTH;
    assert!(read(&chain(deep, divider())).is_ok());
    for last in past {
        assert_eq!(
            problem(&chain(deep + 1, last)),
            at(
                &"/children/0".repeat(deep),
                ViewProblem::TooDeep { max: deep }
            )
        );
    }
    // A node past both: the depth is looked at first.
    let before = max - deep;
    let mut children = alloc::vec![divider(); before];
    children.push(chain(deep, json!(null)));
    let place = format!("/children/{before}{}", "/children/0".repeat(deep - 1));
    assert_eq!(
        problem(&column(children)),
        at(&place, ViewProblem::TooDeep { max: deep })
    );
}

/// What a node shows all at once has a limit of its own, and one past it is not looked at; what
/// shows a few at a time has the tree's alone.
#[test]
fn a_segmented_and_a_tabs_have_room_for_so_many() {
    let option = |i: usize| json!({ "key": format!("{i}"), "label": { "data": "" } });
    let choice = |kind: &str, n: usize| {
        let options: Vec<Value> = (0..n).map(option).collect();
        json!({ "kind": kind, "key": "n", "label": { "data": "" }, "options": options })
    };
    let tab = |i: usize| with(option(i), "kind", json!("tab"));
    let tabs = |n: usize| {
        let children: Vec<Value> = (0..n).map(tab).collect();
        json!({
            "kind": "tabs", "key": "n", "label": { "data": "" }, "value": "0",
            "children": children,
        })
    };
    let max = limits::SEGMENTS;
    assert_eq!(max, 32);
    assert!(read(&choice("segmented", max)).is_ok());
    let mut past = choice("segmented", max + 1);
    past["options"][max] = json!(null);
    assert_eq!(
        problem(&past),
        at("/options/32", ViewProblem::TooMany { max })
    );
    let max = limits::TABS;
    assert_eq!(max, 64);
    assert!(read(&tabs(max)).is_ok());
    let mut past = tabs(max + 1);
    past["children"][max] = json!(null);
    assert_eq!(
        problem(&past),
        at("/children/64", ViewProblem::TooMany { max })
    );
    assert!(read(&choice("select", 200)).is_ok());
    let limited = Kind::ALL.iter().filter(|kind| kind.most().is_some());
    assert_eq!(limited.count(), 2);
}

/// The deepest tree of this level: the arguments of an option's label, at the last level.
fn deepest() -> Value {
    let select = json!({
        "kind": "select", "key": "s", "label": { "text": "s" },
        "options": [{ "key": "o", "label": { "text": "o", "args": ["1"] } }],
    });
    chain(limits::TREE_DEPTH, select)
}

/// The frame of a request that holds `tree`.
fn frame(tree: &Value) -> String {
    format!(
        r#"{{"type":"request","id":1,"method":"ui.render","params":{{"surface":"chat","tree":{tree}}}}}"#
    )
}

#[test]
fn the_deepest_tree_fits_a_frame() {
    let frame = frame(&deepest());
    let request = match Channel::new(ApiLevel::CURRENT).receive(frame.as_bytes()) {
        Ok(Received::Frame(request)) => request.into_frame(),
        other => panic!("{other:?}"),
    };
    let ToHost::Request {
        call: MethodCall::UiRender { tree: read, .. },
        ..
    } = request
    else {
        panic!("a request to draw");
    };
    assert_eq!(*read, tree(&deepest()));
    // How deep it is: three levels of a frame stay free for what a later minor puts in a node.
    let within = |depth: usize| {
        let limits = geppio_format::ShapeLimits {
            depth,
            ..FRAME_LIMITS
        };
        geppio_format::check_shape_with(&frame, limits).is_ok()
    };
    assert_eq!(limits::FRAME_DEPTH, 40);
    assert!(within(37) && !within(36));
}

/// A tree past its depth is refused at the first node past it and the plugin goes on, until its
/// frame passes the depth of any frame: that one the channel cannot read, so it ends the plugin.
#[test]
fn a_tree_too_deep_is_refused_until_its_frame_is_too_deep() {
    let max = limits::TREE_DEPTH;
    let mut channel = Channel::new(ApiLevel::CURRENT);
    for (id, levels) in [(1, max + 1), (2, 19)] {
        let text = frame(&chain(levels, divider())).replace("\"id\":1", &format!("\"id\":{id}"));
        let read = channel.receive(text.as_bytes());
        let Ok(Received::Refused { error, problem, .. }) = read else {
            panic!("{levels}: {read:?}");
        };
        let place = format!("/tree{}", "/children/0".repeat(max));
        let ReplyError::Invalid {
            field: Some(field), ..
        } = error
        else {
            panic!("{levels}: {error:?}");
        };
        assert_eq!(field.as_str(), place, "{levels}");
        assert_eq!(problem, Some(ViewProblem::TooDeep { max }), "{levels}");
    }
    let good = frame(&divider()).replace("\"id\":1", "\"id\":3");
    assert!(matches!(
        channel.receive(good.as_bytes()),
        Ok(Received::Frame(_))
    ));
    let past = frame(&chain(20, divider())).replace("\"id\":1", "\"id\":4");
    assert_eq!(channel.receive(past.as_bytes()), Err(FrameProblem::TooDeep));
}

#[test]
fn the_longest_pointer_fits_the_error_field() {
    // The deepest value is wrong, after many nodes at each level.
    let mut args = alloc::vec![json!("1"); limits::TEXT_ARGS - 1];
    args.push(json!("a".repeat(limits::TEXT_DATA_UNITS + 1)));
    let mut options: Vec<Value> = (0..2_000)
        .map(|i| json!({ "key": format!("{i}"), "label": { "data": "" } }))
        .collect();
    options.push(json!({ "key": "last", "label": { "text": "o", "args": args } }));
    let select = json!({
        "kind": "select", "key": "s", "label": { "text": "s" }, "options": options,
    });
    let tree = (1..limits::TREE_DEPTH).fold(select, |node, _| {
        let mut children = alloc::vec![divider(); 100];
        children.push(node);
        column(children)
    });
    let start = Pointer::root().key("tree");
    let Err(ApiError::View { path, problem }) = Tree::read(&tree, ApiLevel::CURRENT, &start) else {
        panic!("the argument is too long");
    };
    let max = limits::TEXT_DATA_UNITS;
    assert_eq!(problem, ViewProblem::TooLong { max });
    assert!(path.as_str().ends_with("/options/2000/label/args/7"));
    assert!(path.as_str().len() <= limits::FIELD_BYTES);
    // No index has more than four digits, so no pointer is longer than this one.
    let deepest = "/children/4095".repeat(limits::TREE_DEPTH - 1);
    let longest = format!("/tree{deepest}/options/4095/disabled/bind");
    assert_eq!(longest.len(), 242);
    assert!(longest.len() <= limits::FIELD_BYTES);
}
