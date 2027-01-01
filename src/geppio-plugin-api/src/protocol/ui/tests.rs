//! The interface's frames: what each holds, and what is refused and where. The samples go by the
//! tables, so a new method, event or member needs one.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};

use serde_json::{Value, json};

use super::{
    EVERY_EVENT, RESERVED_EVENTS, RESERVED_MEMBERS, SourceValue, UI_EVENTS, UiEvent, UiEventKind,
    UiHappened, UiValue,
};
use crate::bind::FieldName;
use crate::error::{FrameProblem, Pointer, ViewProblem};
use crate::id::{Name, SurfaceName};
use crate::level::ApiLevel;
use crate::limits;
use crate::protocol::{
    Channel, Event, InvalidReason, METHODS, Method, MethodCall, MethodSpec, Opened,
    RESERVED_METHODS, Received, ReplyError, RequestId, ToGuest, ToHost,
};
use crate::view::{Data, LongText, NodeKey, Target, Tree};

/// A node of each kind that gives an event, and a list with a button in its row.
pub(super) const TREE: &str = r#"{"kind":"column","children":[
    {"kind":"button","key":"send","label":{"text":"send"}},
    {"kind":"textField","key":"draft","label":{"text":"draft"}},
    {"kind":"toggle","key":"wrap","label":{"text":"wrap"},"value":true},
    {"kind":"checkbox","key":"all","label":{"text":"all"},"value":false},
    {"kind":"select","key":"model","label":{"text":"model"},
     "options":[{"key":"small","label":{"text":"small"}}]},
    {"kind":"segmented","key":"mode","label":{"text":"mode"},
     "options":[{"key":"fast","label":{"text":"fast"}}]},
    {"kind":"list","key":"chats","label":{"text":"chats"},"children":[
        {"kind":"listItem","key":"c42","name":{"data":"A secret"},"children":[
            {"kind":"button","key":"pin","label":{"text":"pin"}}]}]},
    {"kind":"tabs","key":"pages","label":{"text":"pages"},"value":"first","children":[
        {"kind":"tab","key":"first","label":{"text":"first"}}]}]}"#;

fn tree() -> Tree {
    let value = serde_json::from_str(TREE).unwrap();
    Tree::read(&value, ApiLevel::CURRENT, &Pointer::root()).unwrap()
}

pub(super) fn key(text: &str) -> NodeKey {
    NodeKey::parse(text).unwrap()
}

pub(super) fn data(text: &str) -> Data {
    Data::new(text).unwrap()
}

fn field(text: &str) -> FieldName {
    FieldName::parse(text).unwrap()
}

fn agents() -> SurfaceName {
    SurfaceName::parse("agents").unwrap()
}

/// A node, a row and a node in a row.
pub(super) fn targets() -> [Target; 3] {
    [
        Target::node(key("send")),
        Target::row_of(key("chats"), key("c42")),
        Target::in_row(key("chats"), key("c42"), key("pin")),
    ]
}

/// The interface's rows of the methods.
fn methods() -> impl Iterator<Item = &'static MethodSpec> {
    METHODS.iter().filter(|spec| spec.name.starts_with("ui."))
}

fn append(at: usize, text: &str) -> MethodCall {
    MethodCall::UiAppend {
        source: Name::parse_endpoint("agents.state").unwrap(),
        field: field("answer"),
        at,
        text: LongText::new(text).unwrap(),
    }
}

/// Requests of an interface's method, with and without each member it may leave out.
fn calls(method: Method) -> Vec<MethodCall> {
    match method {
        Method::UiRender => vec![MethodCall::UiRender {
            surface: agents(),
            tree: Box::new(tree()),
        }],
        Method::UiValues => vec![MethodCall::UiValues {
            source: Name::parse_endpoint("agents.state").unwrap(),
            values: BTreeMap::from([
                (field("count"), SourceValue::text("3 running")),
                (field("busy"), Some(SourceValue::Flag(true))),
                (field("note"), None),
            ]),
        }],
        Method::UiAppend => vec![append(3, " and more")],
        Method::UiFocus => {
            let focus = |target| MethodCall::UiFocus {
                surface: agents(),
                target,
            };
            targets().into_iter().map(focus).collect()
        }
        Method::UiShow => vec![MethodCall::UiShow { surface: agents() }],
        _ => vec![],
    }
}

/// Events of a kind, with and without each member it may leave out.
pub(super) fn happened(kind: UiEventKind) -> Vec<UiHappened> {
    // A row gives `activate` alone: the others are of a control, in a row or outside.
    let [send, _, pin] = targets();
    let about = |what: fn(Target) -> UiHappened| [&send, &pin].map(|t| what(t.clone())).to_vec();
    match kind {
        UiEventKind::Activate => {
            let done = |target| UiHappened::Activate { target };
            let none = [done(None)];
            none.into_iter()
                .chain(targets().map(|target| done(Some(target))))
                .collect()
        }
        UiEventKind::Select => about(|target| UiHappened::Select {
            target,
            value: key("c42"),
        }),
        UiEventKind::Change => {
            let mut all = about(|target| UiHappened::Change {
                target,
                value: UiValue::Text(data("a \"b\"\nc")),
            });
            all.extend(about(|target| UiHappened::Change {
                target,
                value: UiValue::Flag(false),
            }));
            all
        }
        UiEventKind::Submit => about(|target| UiHappened::Submit {
            target,
            value: data(""),
        }),
        UiEventKind::Visible => vec![
            UiHappened::Visible { shown: true },
            UiHappened::Visible { shown: false },
        ],
    }
}

/// The frame of an event of the surface `agents`.
fn frame(what: UiHappened) -> ToGuest {
    ToGuest::Event(Event::Ui(UiEvent {
        surface: agents(),
        what,
        dropped: 2,
    }))
}

fn request(id: u64, method: &str, params: &Value) -> String {
    format!(r#"{{"type":"request","id":{id},"method":"{method}","params":{params}}}"#)
}

/// What a new channel of a plugin of `level` reads.
fn read(level: ApiLevel, frame: &str) -> Received {
    Channel::new(level).receive(frame.as_bytes()).unwrap()
}

fn refused(read: Received) -> (ReplyError, Option<ViewProblem>) {
    match read {
        Received::Refused { error, problem, .. } => (error, problem),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// The place `params` of `method` are refused at.
fn refused_at(method: &str, params: &Value) -> String {
    match refused(read(ApiLevel::CURRENT, &request(1, method, params))) {
        (
            ReplyError::Invalid {
                reason: InvalidReason::Params,
                field: Some(field),
            },
            None,
        ) => field.as_str().into(),
        other => panic!("{method} {params}: {other:?}"),
    }
}

fn unknown_method() -> (ReplyError, Option<ViewProblem>) {
    let error = ReplyError::Invalid {
        reason: InvalidReason::Method,
        field: None,
    };
    (error, None)
}

/// The samples together hold exactly the members of a row: one that is required in each, one
/// that may be missing in some and not in others.
fn hold(name: &str, samples: &[Value], members: &[(&str, bool)]) {
    for sample in samples {
        for key in sample.as_object().unwrap().keys() {
            let known = members.iter().any(|(member, _)| member == key);
            assert!(known, "{name}: {key} is in no row");
        }
    }
    for (member, required) in members {
        let with = samples.iter().filter(|s| s.get(*member).is_some()).count();
        let expected = with > 0 && (with == samples.len()) == *required;
        assert!(expected, "{name}: {member} in {with} of {}", samples.len());
    }
}

#[test]
fn every_interface_frame_reads_back() {
    for spec in methods() {
        let mut samples = vec![];
        for call in calls(spec.method) {
            assert_eq!(call.method(), spec.method);
            let id = RequestId::new(1).unwrap();
            let sent = ToHost::Request {
                id,
                held: None,
                call,
            };
            let text = sent.encode();
            match read(ApiLevel::CURRENT, &text) {
                Received::Frame(frame) => assert_eq!(frame.into_frame(), sent, "{text}"),
                other => panic!("{text}: {other:?}"),
            }
            let written: Value = serde_json::from_str(&text).unwrap();
            samples.push(written["params"].clone());
        }
        let members: Vec<_> = spec.params.iter().map(|p| (p.name, p.required)).collect();
        hold(spec.name, &samples, &members);
    }
    for spec in UI_EVENTS {
        let mut samples: Vec<Value> = vec![];
        for what in happened(spec.kind) {
            assert_eq!(what.kind(), spec.kind);
            let sent = frame(what);
            let text = sent.encode();
            assert_eq!(ToGuest::decode(text.as_bytes()), Ok(sent), "{text}");
            samples.push(serde_json::from_str(&text).unwrap());
        }
        let every = EVERY_EVENT.iter().map(|name| (*name, true));
        let own = spec.members.iter().map(|m| (m.name, m.required));
        hold(spec.name, &samples, &every.chain(own).collect::<Vec<_>>());
    }
}

#[test]
fn every_event_has_its_row() {
    for spec in UI_EVENTS {
        assert_eq!(UiEventKind::parse(spec.name), Some(spec.kind));
        assert_eq!(spec.kind.spec().name, spec.name);
        let since = |minor: u16| crate::level::available(minor, ApiLevel::CURRENT);
        assert!(since(spec.since), "{}", spec.name);
        for member in spec.members {
            let later = since(member.since) && member.since >= spec.since;
            assert!(later, "{}: {}", spec.name, member.name);
        }
    }
    assert_eq!(UiEventKind::parse("Activate"), None);
    let by_person: Vec<&str> = UI_EVENTS
        .iter()
        .filter(|spec| spec.by_person)
        .map(|spec| spec.name)
        .collect();
    assert_eq!(by_person, ["activate", "select", "change", "submit"]);
}

#[test]
fn an_interface_method_above_the_level_is_refused() {
    let earlier = ApiLevel::parse("1.0").unwrap();
    assert_eq!(
        refused(read(earlier, &request(1, "ui.draw", &json!({})))),
        unknown_method()
    );
    for spec in methods() {
        for call in calls(spec.method) {
            let id = RequestId::new(1).unwrap();
            let text = ToHost::Request {
                id,
                held: None,
                call,
            }
            .encode();
            assert_eq!(refused(read(earlier, &text)), unknown_method(), "{text}");
        }
        // Nor does what is wrong in one say that a later level has it.
        for params in [json!({}), json!({"x": 1}), json!({"surface": 1})] {
            let text = request(1, spec.name, &params);
            assert_eq!(refused(read(earlier, &text)), unknown_method(), "{text}");
        }
    }
}

/// What a tree may hold goes by the level of its plugin, however the request came to be read.
#[test]
fn a_tree_is_read_at_the_level_of_its_plugin() {
    let tree = json!({"kind": "divider"});
    assert!(super::tree(&tree, ApiLevel::CURRENT).is_ok());
    let (error, problem) = super::tree(&tree, ApiLevel::parse("1.0").unwrap()).unwrap_err();
    let at = ReplyError::invalid_at(Pointer::root().key("tree").key("kind"));
    assert_eq!(error, at);
    assert_eq!(problem, Some(ViewProblem::NotInApi { since: 1 }));
}

/// The member a method does not have, then those it requires, then each in its order.
#[test]
fn a_request_with_several_faults_answers_the_first() {
    let unnamed = |method: &str, params: Value| {
        let (error, problem) = refused(read(ApiLevel::CURRENT, &request(1, method, &params)));
        let reason = InvalidReason::Params;
        let field = None;
        let expected = (ReplyError::Invalid { reason, field }, None);
        assert_eq!((error, problem), expected, "{method} {params}");
    };
    unnamed("ui.show", json!({"project": "notes"}));
    unnamed(
        "ui.render",
        json!({"surface": "geppio", "tree": null, "x": 1}),
    );
    let mut many = serde_json::Map::new();
    for i in 0..=*limits::UI_VALUES.end() {
        many.insert(format!("f{i}"), json!(i == 0));
    }
    many["f1"] = json!(1);
    for (method, params, place) in [
        ("ui.render", json!({"surface": 1}), "/tree"),
        (
            "ui.render",
            json!({"surface": "geppio", "tree": {"kind": "canvas"}}),
            "/surface",
        ),
        ("ui.values", json!({"source": 1}), "/values"),
        (
            "ui.values",
            json!({"source": "geppio", "values": {}}),
            "/source",
        ),
        (
            "ui.values",
            json!({"source": "agents", "values": many}),
            "/values",
        ),
        (
            "ui.values",
            json!({"source": "agents", "values": {"busy": 1, "c.d": true}}),
            "/values",
        ),
    ] {
        assert_eq!(refused_at(method, &params), place, "{params}");
    }
    // What a member holds, before what is missing beside it.
    let mut params = json!({"surface": "agents", "row": "c42", "key": 1});
    assert_eq!(refused_at("ui.focus", &params), "/key");
    params["key"] = json!("pin");
    assert_eq!(refused_at("ui.focus", &params), "/list");
    // Every member of a focus is wrong, and is put right in turn.
    let mut params = json!({"surface": 1, "list": 1, "row": 1, "key": 1});
    for (name, right) in [
        ("surface", "agents"),
        ("list", "chats"),
        ("row", "c42"),
        ("key", "pin"),
    ] {
        assert_eq!(refused_at("ui.focus", &params), format!("/{name}"));
        params[name] = json!(right);
    }
    let focus = read(ApiLevel::CURRENT, &request(1, "ui.focus", &params));
    assert!(matches!(focus, Received::Frame(_)), "{focus:?}");
    // And every one of a piece of a text.
    let mut params = json!({"source": 1, "field": 1, "at": "1", "text": 1});
    for (name, right) in [
        ("source", json!("agents")),
        ("field", json!("answer")),
        ("at", json!(1)),
        ("text", json!("more")),
    ] {
        assert_eq!(refused_at("ui.append", &params), format!("/{name}"));
        params[name] = right;
    }
    let read = read(ApiLevel::CURRENT, &request(1, "ui.append", &params));
    assert!(matches!(read, Received::Frame(_)), "{read:?}");
}

#[test]
fn a_reserved_method_answers_as_an_unknown_one() {
    for name in RESERVED_METHODS {
        for params in [json!({}), json!({"surface": "agents", "key": "send"})] {
            let answer = refused(read(ApiLevel::CURRENT, &request(1, name, &params)));
            assert_eq!(answer, unknown_method(), "{name}");
        }
    }
}

#[test]
fn no_reserved_name_is_implemented() {
    let sorted = |names: &[&str]| names.windows(2).all(|pair| pair[0] < pair[1]);
    assert!(sorted(RESERVED_METHODS) && sorted(RESERVED_EVENTS) && sorted(RESERVED_MEMBERS));
    for name in RESERVED_METHODS {
        assert!(METHODS.iter().all(|spec| spec.name != *name), "{name}");
    }
    for name in RESERVED_EVENTS {
        assert_eq!(UiEventKind::parse(name), None, "{name}");
    }
    let params = methods().flat_map(|spec| spec.params.iter().map(|param| param.name));
    let members = UI_EVENTS
        .iter()
        .flat_map(|spec| spec.members.iter().map(|member| member.name));
    for name in params.chain(members).chain(EVERY_EVENT) {
        assert!(!RESERVED_MEMBERS.contains(&name), "{name}");
    }
}

#[test]
fn a_bad_tree_answers_invalid_and_names_its_node() {
    let mut channel = Channel::new(ApiLevel::CURRENT);
    let button = |label: Value| json!({"kind": "button", "key": "send", "label": label});
    let column = |node: Value| json!({"kind": "column", "children": [{"kind": "divider"}, node]});
    let cases = [
        (json!(null), "/tree", ViewProblem::Malformed),
        (
            column(button(json!("Send"))),
            "/tree/children/1/label",
            ViewProblem::Malformed,
        ),
        (
            column(json!({"kind": "canvas"})),
            "/tree/children/1/kind",
            ViewProblem::Reserved,
        ),
        // A field nobody knows is refused at its node, and its name is not given back.
        (
            column(json!({"kind": "divider", "\u{202e}x": 1})),
            "/tree/children/1",
            ViewProblem::Unknown,
        ),
    ];
    let mut id = 0;
    let mut render = |tree: &Value| {
        id += 1;
        let params = json!({"surface": "agents", "tree": tree});
        channel
            .receive(request(id, "ui.render", &params).as_bytes())
            .unwrap()
    };
    for (tree, place, problem) in cases {
        let (error, found) = refused(render(&tree));
        let ReplyError::Invalid {
            reason: InvalidReason::Params,
            field: Some(field),
        } = &error
        else {
            panic!("{tree}: {error:?}");
        };
        assert_eq!((field.as_str(), found), (place, Some(problem)), "{tree}");
    }
    // The instance goes on: the next tree is read by the same channel.
    let good = render(&column(button(json!({"text": "send"}))));
    assert!(matches!(good, Received::Frame(_)), "{good:?}");
}

/// A `ui.render` opens with its tree unread: what is wrong in the tree is found as it is read, and
/// what is wrong beside it at once.
#[test]
fn a_tree_is_left_unread_until_it_is_asked_for() {
    let open = |params: &Value| {
        let frame = request(1, "ui.render", params);
        let opened = Channel::new(ApiLevel::CURRENT).open(frame.as_bytes());
        (opened.unwrap(), read(ApiLevel::CURRENT, &frame))
    };
    let drawn: Value = serde_json::from_str(TREE).unwrap();
    let (opened, whole) = open(&json!({"surface": "agents", "tree": drawn}));
    let Opened::Render(render) = opened else {
        panic!("{opened:?}");
    };
    let id = RequestId::new(1).unwrap();
    assert_eq!((render.id(), render.surface()), (id, &agents()));
    assert_eq!(render.tree(), Ok(tree()));
    let shown = format!("{render:?}");
    assert!(
        shown.contains("agents") && !shown.contains("secret"),
        "{shown}"
    );
    let call = MethodCall::UiRender {
        surface: agents(),
        tree: Box::new(tree()),
    };
    let Received::Frame(frame) = whole else {
        panic!("{whole:?}");
    };
    assert_eq!(
        frame.into_frame(),
        ToHost::Request {
            id,
            held: None,
            call
        }
    );

    let (opened, whole) = open(&json!({"surface": "agents", "tree": {"kind": "canvas"}}));
    let Opened::Render(render) = opened else {
        panic!("{opened:?}");
    };
    let place = Pointer::root().key("tree").key("kind");
    let fault = (ReplyError::invalid_at(place), Some(ViewProblem::Reserved));
    assert_eq!(render.tree(), Err(fault.clone()));
    assert_eq!(refused(whole), fault);

    for params in [
        json!({"tree": drawn}),
        json!({"surface": "agents"}),
        json!({"surface": "Agents", "tree": null}),
        json!({"surface": "agents", "tree": drawn, "more": 1}),
    ] {
        let (opened, whole) = open(&params);
        assert!(matches!(whole, Received::Refused { .. }), "{params}");
        assert_eq!(opened, Opened::Read(whole), "{params}");
    }
}

#[test]
fn a_surface_is_named_by_its_grammar() {
    for spec in methods().filter(|spec| spec.params.iter().any(|p| p.name == "surface")) {
        let mut params = json!({"surface": "agents", "tree": {"kind": "divider"}, "key": "send"});
        let members = params.as_object_mut().unwrap();
        members.retain(|name, _| spec.params.iter().any(|param| param.name == name));
        let good = read(ApiLevel::CURRENT, &request(1, spec.name, &params));
        assert!(matches!(good, Received::Frame(_)), "{good:?}");
        for wrong in [json!("geppio"), json!("Agents"), json!("a.b"), json!(1)] {
            params["surface"] = wrong;
            assert_eq!(refused_at(spec.name, &params), "/surface", "{params}");
        }
    }
}

#[test]
fn values_are_refused_at_the_field() {
    let values = |values: Value| json!({"source": "agents", "values": values});
    let many = |n: usize| -> Value {
        let fields = (0..n).map(|i| (format!("f{i}"), Value::Null));
        Value::Object(fields.collect())
    };
    let text = |units: usize| json!({"count": "\u{e9}".repeat(units)});
    let max = *limits::UI_VALUES.end();
    for good in [
        many(1),
        many(max),
        text(limits::TEXT_DATA_UNITS + 1),
        json!({"busy": false}),
    ] {
        let read = read(ApiLevel::CURRENT, &request(1, "ui.values", &values(good)));
        assert!(matches!(read, Received::Frame(_)), "{read:?}");
    }
    for (wrong, place) in [
        (many(0), "/values"),
        (many(max + 1), "/values"),
        (json!([true]), "/values"),
        (json!(null), "/values"),
        // A name outside the grammar is not given back.
        (json!({"Count": true}), "/values"),
        (json!({"a.b": true}), "/values"),
        (json!({"a/b": true, "busy": 1}), "/values"),
        (json!({"count": 3}), "/values/count"),
        (json!({"count": ["3"]}), "/values/count"),
        // The first in the bytes' order of the names, however they were written.
        (json!({"b": 1, "a": 1}), "/values/a"),
    ] {
        assert_eq!(refused_at("ui.values", &values(wrong)), place);
    }
    for source in ["geppio", "geppio.state", "Agents", ""] {
        let params = json!({"source": source, "values": {"busy": true}});
        assert_eq!(refused_at("ui.values", &params), "/source", "{source}");
    }
}

#[test]
fn a_piece_is_refused_at_its_member() {
    let max = limits::UI_TEXT_UNITS;
    let good = json!({"source": "agents", "field": "answer", "at": 0, "text": ""});
    let piece = |name: &str, value: Value| {
        let mut params = good.clone();
        params[name] = value;
        params
    };
    // Whether the text of the field ends there is not of the frame.
    for good in [
        good.clone(),
        piece("at", json!(max)),
        piece("text", json!("\u{e9}\u{0}\n")),
        piece("text", json!("\u{4e00}".repeat(80_000))),
    ] {
        let read = read(ApiLevel::CURRENT, &request(1, "ui.append", &good));
        assert!(matches!(read, Received::Frame(_)), "{read:?}");
    }
    for (name, wrong) in [
        ("source", json!("geppio")),
        ("source", json!("Agents")),
        ("field", json!("agents.answer")),
        ("field", json!("Answer")),
        ("field", json!("")),
        ("at", json!(max + 1)),
        ("at", json!(-1)),
        ("at", json!(1.5)),
        ("at", json!("0")),
        ("at", json!(null)),
        ("text", json!(null)),
        ("text", json!(true)),
        ("text", json!(["more"])),
    ] {
        let params = piece(name, wrong);
        let place = format!("/{name}");
        assert_eq!(refused_at("ui.append", &params), place, "{params}");
    }
}

/// `key` never names a row: with a list it needs its row, and the answer names what is missing.
#[test]
fn a_row_is_always_named_by_row() {
    let focus = |params: Value| refused_at("ui.focus", &params);
    let row = json!({"surface": "agents", "list": "chats", "row": "c42"});
    let named = read(ApiLevel::CURRENT, &request(1, "ui.focus", &row));
    let Received::Frame(frame) = named else {
        panic!("{named:?}");
    };
    let ToHost::Request { call, .. } = frame.into_frame() else {
        panic!("a request");
    };
    let (surface, target) = (agents(), Target::row_of(key("chats"), key("c42")));
    assert_eq!(call, MethodCall::UiFocus { surface, target });
    for (params, missing) in [
        (json!({"surface": "agents"}), "/key"),
        (json!({"surface": "agents", "list": "chats"}), "/row"),
        (
            json!({"surface": "agents", "list": "chats", "key": "c42"}),
            "/row",
        ),
        (json!({"surface": "agents", "row": "c42"}), "/list"),
        (
            json!({"surface": "agents", "row": "c42", "key": "pin"}),
            "/list",
        ),
    ] {
        assert_eq!(focus(params.clone()), missing, "{params}");
    }
    for name in ["list", "row", "key"] {
        let mut params = json!({"surface": "agents", "list": "chats", "row": "c42", "key": "pin"});
        for wrong in [json!(""), json!(null), json!("a\u{1}")] {
            params[name] = wrong;
            assert_eq!(focus(params.clone()), format!("/{name}"));
        }
    }
}

#[test]
fn an_event_has_exactly_its_members() {
    let event = |members: &str| {
        let text =
            format!(r#"{{"type":"event","source":"ui","surface":"agents","dropped":0,{members}}}"#);
        ToGuest::decode(text.as_bytes()).map(|frame| frame.encode())
    };
    for good in [
        r#""event":"activate""#,
        r#""event":"activate","key":"send""#,
        r#""event":"activate","list":"chats","row":"c42""#,
        r#""event":"activate","list":"chats","row":"c42","key":"pin""#,
        r#""event":"select","key":"model","value":"small""#,
        r#""event":"change","key":"wrap","value":true"#,
        r#""event":"visible","shown":true"#,
    ] {
        assert!(event(good).is_ok(), "{good}");
    }
    for wrong in [
        r#""event":"Activate""#,
        r#""event":"pointer","key":"area""#,
        r#""event":"activate","value":"x""#,
        r#""event":"activate","key":null"#,
        r#""event":"activate","key":"""#,
        // A row of no list, a list of which nothing is named, and a row named by its key.
        r#""event":"activate","row":"c42""#,
        r#""event":"activate","row":"c42","key":"pin""#,
        r#""event":"activate","list":"chats""#,
        r#""event":"activate","list":"chats","key":"c42""#,
        // A row chooses, holds and sends nothing: a control in it does.
        r#""event":"select","list":"chats","row":"c42","value":"small""#,
        r#""event":"change","list":"chats","row":"c42","value":"x""#,
        r#""event":"submit","list":"chats","row":"c42","value":"x""#,
        r#""event":"select","value":"small""#,
        r#""event":"select","key":"model""#,
        r#""event":"select","key":"model","value":true"#,
        r#""event":"change","key":"wrap","value":1"#,
        r#""event":"submit","key":"draft","value":true"#,
        r#""event":"visible","shown":1"#,
        r#""event":"visible","shown":true,"key":"send""#,
        r#""event":"visible","shown":true,"project":"x""#,
    ] {
        assert_eq!(event(wrong), Err(FrameProblem::Shape), "{wrong}");
    }
    let sent = frame(UiHappened::Activate { target: None }).encode();
    let uncounted = sent.replace(r#","dropped":2"#, "");
    assert_ne!(uncounted, sent);
    let read = ToGuest::decode(uncounted.as_bytes());
    assert_eq!(read, Err(FrameProblem::Shape), "{uncounted}");
    for surface in ["Agents", "geppio", "acme.notes/agents", ""] {
        let wrong = sent.replace("agents", surface);
        let read = ToGuest::decode(wrong.as_bytes());
        assert_eq!(read, Err(FrameProblem::Shape), "{wrong}");
    }
}

#[test]
fn the_events_lost_are_counted_up_to_a_number_a_guest_reads_exactly() {
    let sent = |dropped: u64| {
        ToGuest::Event(Event::Ui(UiEvent {
            surface: agents(),
            what: UiHappened::Activate { target: None },
            dropped,
        }))
    };
    let last = sent(limits::DROPPED_MAX);
    let text = last.encode();
    assert_eq!(ToGuest::decode(text.as_bytes()), Ok(last));
    assert_eq!(sent(u64::MAX).encode(), text);
    let past = text.replace("9007199254740991", "9007199254740992");
    assert_ne!(past, text);
    assert_eq!(ToGuest::decode(past.as_bytes()), Err(FrameProblem::Shape));
}

#[test]
fn the_person_did_all_but_being_shown() {
    for spec in UI_EVENTS {
        for what in happened(spec.kind) {
            assert_eq!(what.by_person(), spec.kind != UiEventKind::Visible);
        }
    }
}

/// A frame is read on one thread and what it says is used on another, and what the person or
/// the plugin wrote is in no text made for a log.
#[test]
fn messages_cross_threads_and_show_no_content() {
    fn crosses<T: Send + Sync + 'static>() {}
    crosses::<UiEvent>();
    crosses::<ToGuest>();
    crosses::<ToHost>();
    crosses::<Received>();
    let secret = || data("A secret");
    let target = || Target::node(key("A secret key"));
    let events = [
        UiHappened::Change {
            target: target(),
            value: UiValue::Text(secret()),
        },
        UiHappened::Submit {
            target: target(),
            value: secret(),
        },
    ];
    for sent in events.map(frame) {
        assert!(sent.encode().contains("A secret"));
        assert!(!format!("{sent:?}").contains("secret"), "{sent:?}");
    }
    let values = MethodCall::UiValues {
        source: Name::parse_endpoint("agents").unwrap(),
        values: BTreeMap::from([(field("count"), SourceValue::text("A secret"))]),
    };
    let texts = [values, append(0, "A secret")];
    for call in calls(Method::UiRender).into_iter().chain(texts) {
        let id = RequestId::new(1).unwrap();
        let sent = ToHost::Request {
            id,
            held: None,
            call,
        };
        assert!(sent.encode().contains("A secret"));
        assert!(!format!("{sent:?}").contains("secret"), "{sent:?}");
    }
}
