//! `geppio.ui`, which a plugin of level 1.1 has: what it asks for in its surfaces, what it hears of
//! them, what never leaves the plugin because no host could read it, and what the failure of a
//! handler says.

use std::collections::BTreeSet;

use geppio_plugin_api::protocol::{Event, MethodCall, RequestId, ToHost, UiEvent, UiHappened};
use geppio_plugin_api::protocol::{METHODS, SourceValue, UI_EVENTS, UiValue, UiValues};
use geppio_plugin_api::view::{Data, LongText, NodeKey, Target};
use geppio_plugin_api::{ApiLevel, FieldName, Name, Received, SurfaceName, Tree, limits};
use geppio_plugin_host::broker::HELD_BUSY;

use super::desk::{ASKED, Desk, NOTHING, constant, timer};
use super::values::{MAKERS, number};
use super::*;

fn surface(name: &str) -> SurfaceName {
    SurfaceName::parse(name).expect("a surface")
}

fn key(key: &str) -> NodeKey {
    NodeKey::parse(key).expect("a key")
}

fn node(name: &str) -> Target {
    Target::node(key(name))
}

/// The event of `what` in `surface`, after so many were lost.
fn event(name: &str, what: UiHappened, dropped: u64) -> ToGuest {
    ToGuest::Event(Event::Ui(UiEvent {
        surface: surface(name),
        what,
        dropped,
    }))
}

/// The person wrote `text` in the field `draft` of the panel.
fn typed(text: &str) -> ToGuest {
    let value = UiValue::Text(Data::new(text).expect("it is short"));
    let target = node("draft");
    event("panel", UiHappened::Change { target, value }, 0)
}

/// The panel came into view.
fn shown() -> ToGuest {
    event("panel", UiHappened::Visible { shown: true }, 0)
}

/// What the plugin of `level` has under `geppio`, and whether each function of `geppio.ui` is
/// frozen.
fn global(level: &str) -> Vec<String> {
    let source = "geppio.log.info(Object.keys(geppio).sort().join(' '));
        if (geppio.ui !== undefined) {
          geppio.log.info(Object.keys(geppio.ui).sort().join(' '));
          const all = [geppio.ui, ...Object.values(geppio.ui)];
          geppio.log.info(String(all.every(Object.isFrozen)));
        }";
    logs(&start_of(level, source, DEFAULTS, Vec::new(), Vec::new()).frames)
}

/// A plugin asks for a level in its manifest, and finds what that level has and nothing more.
#[test]
fn a_plugin_of_the_first_level_has_no_ui_and_no_projects() {
    assert_eq!(
        global("1.0"),
        ["cancel endpoints instance log storage timer"]
    );
    assert_eq!(
        global("1.1"),
        [
            "cancel endpoints instance log projects storage timer ui",
            "append focus on render show values",
            "true",
        ]
    );
}

/// The prelude names by itself what the contract has in its tables. What comes to a table is to come
/// here too, or no plugin would have it.
#[test]
fn the_prelude_has_each_method_and_each_member_of_the_tables() {
    let methods = METHODS.iter();
    let methods = methods.filter_map(|spec| spec.name.strip_prefix("ui."));
    let functions: BTreeSet<&str> = methods.chain(["on"]).collect();
    let functions: Vec<&str> = functions.into_iter().collect();
    assert_eq!(global("1.1")[1], functions.join(" "));

    let members = UI_EVENTS.iter().flat_map(|event| event.members);
    let every = ["event", "surface", "dropped"];
    let members: BTreeSet<&str> = members.map(|member| member.name).chain(every).collect();
    let told = constant("HAPPENED").split('"').skip(1).step_by(2);
    assert_eq!(told.collect::<BTreeSet<_>>(), members);
}

/// Each method goes out as the contract reads it. A move of the focus takes from its target only
/// what names a node, so what the plugin was just told of may be given as it came.
#[test]
fn what_a_plugin_asks_for_in_its_surfaces_is_as_the_contract_reads_it() {
    let source = r#"
        geppio.ui.render("panel", { kind: "text", text: { data: "Hello" } });
        geppio.ui.values("status", { count: "3", busy: true, gone: null, left: undefined });
        geppio.ui.append("status", "count", 1, " \u{1f600}\n");
        geppio.ui.show("panel");
        geppio.ui.focus("panel", { key: "draft" });
        geppio.ui.focus("panel", { event: "select", surface: "x", list: "rows", row: "r1",
          value: "r2", dropped: 4 });
        geppio.ui.focus("panel", { list: "rows", row: "r1", key: "open" });"#;
    let started = start_of("1.1", source, DEFAULTS, Vec::new(), Vec::new());
    let calls: Vec<&MethodCall> = started
        .frames
        .iter()
        .filter_map(|frame| match frame {
            ToHost::Request { call, .. } => Some(call),
            _ => None,
        })
        .collect();
    let file = br#"{"kind":"geppio-plugin-view","version":1,
        "view":{"kind":"text","text":{"data":"Hello"}}}"#;
    let tree = Tree::parse_file(file, ApiLevel::CURRENT).expect("a view");
    let field = |name: &str| FieldName::parse(name).expect("a field");
    let count = SourceValue::text("3").expect("it is short");
    let focus = |target| MethodCall::UiFocus {
        surface: surface("panel"),
        target,
    };
    let expected = [
        MethodCall::UiRender {
            surface: surface("panel"),
            tree: Box::new(tree),
        },
        MethodCall::UiValues {
            source: Name::parse("status").expect("a source"),
            values: UiValues::from([
                (field("count"), Some(count)),
                (field("busy"), Some(SourceValue::Flag(true))),
                (field("gone"), None),
            ]),
        },
        MethodCall::UiAppend {
            source: Name::parse("status").expect("a source"),
            field: field("count"),
            at: 1,
            text: LongText::new(" \u{1f600}\n").expect("it is short"),
        },
        MethodCall::UiShow {
            surface: surface("panel"),
        },
        focus(node("draft")),
        focus(Target::row_of(key("rows"), key("r1"))),
        focus(Target::in_row(key("rows"), key("r1"), key("open"))),
    ];
    assert_eq!(calls, expected.iter().collect::<Vec<_>>());
}

/// What the plugin gives that names no surface or no node is refused in it, and nothing goes out.
#[test]
fn what_names_nothing_is_refused_in_the_plugin() {
    let mut desk = Desk::drawing(
        r#"const why = (error) => geppio.log.info(error.code + " " + error.reason);
        geppio.timer.on("ask", () => {
          for (const [surface, target] of [[1, { key: "a" }], ["panel", null], ["panel", "a"],
            ["panel", { key: 1 }], ["panel", { get key() { throw new Error("no"); } }]]) {
            geppio.ui.focus(surface, target).catch(why);
          }
          geppio.ui.render("\ud83d", { kind: "divider" }).catch(why);
          geppio.ui.values(undefined, {}).catch(why);
          for (const [at, piece] of [["1", "a"], [0.5, "a"], [undefined, "a"], [0, 1], [0],
            [0, "\ud83d"]]) {
            geppio.ui.append("status", "count", at, piece).catch(why);
          }
          geppio.ui.append("status", null, 0, "a").catch(why);
          geppio.ui.append(1, "count", 0, "a").catch(why);
          geppio.ui.show().catch(why);
          for (const [surface, handler] of [[1, () => {}], ["panel", null], [undefined, undefined]]) {
            try { geppio.ui.on(surface, handler); } catch (error) { why(error); }
          }
        });"#,
    );
    let said = desk.deliver(&timer("ask"));
    let invalid = said.iter().filter(|line| *line == "log invalid params");
    assert_eq!((invalid.count(), said.len()), (18, 19), "{said:?}");
    assert!(
        said.contains(&"log undefined undefined".to_owned()),
        "its own error"
    );
}

/// The handler of a surface is given each thing that happened there, whole and frozen, and no more
/// than the contract says of it.
#[test]
fn what_happened_in_a_surface_comes_to_its_handler() {
    let mut desk = Desk::drawing(
        r#"geppio.ui.on("panel", (event) => {
          geppio.log.info(JSON.stringify(event) + (Object.isFrozen(event) ? "" : " not frozen"));
        });"#,
    );
    let row = Target::row_of(key("rows"), key("r1"));
    let text = |text: &str| Data::new(text).expect("it is short");
    for (what, dropped, told) in [
        (
            UiHappened::Activate { target: None },
            0,
            r#""event":"activate","surface":"panel","dropped":0"#,
        ),
        (
            UiHappened::Activate { target: Some(row) },
            3,
            r#""event":"activate","surface":"panel","list":"rows","row":"r1","dropped":3"#,
        ),
        (
            UiHappened::Select {
                target: node("tabs"),
                value: key("open"),
            },
            0,
            r#""event":"select","surface":"panel","key":"tabs","value":"open","dropped":0"#,
        ),
        (
            UiHappened::Change {
                target: node("loud"),
                value: UiValue::Flag(false),
            },
            0,
            r#""event":"change","surface":"panel","key":"loud","value":false,"dropped":0"#,
        ),
        (
            UiHappened::Submit {
                target: node("draft"),
                value: text("two\nlines"),
            },
            0,
            r#""event":"submit","surface":"panel","key":"draft","value":"two\nlines","dropped":0"#,
        ),
        (
            UiHappened::Visible { shown: false },
            0,
            r#""event":"visible","surface":"panel","shown":false,"dropped":0"#,
        ),
    ] {
        let said = desk.deliver(&event("panel", what, dropped));
        assert_eq!(said, [format!("log {{{told}}}")]);
    }
}

/// Nobody has to listen: what happens in a surface without a handler is dropped, and the run goes
/// on, as it does when a handler ended.
#[test]
fn an_event_without_a_handler_ends_nothing() {
    let mut desk = Desk::drawing(r#"geppio.ui.on("panel", () => geppio.log.info("heard"));"#);
    let elsewhere = event("status", UiHappened::Activate { target: None }, 0);
    assert_eq!(desk.deliver(&elsewhere), NOTHING);
    assert_eq!(desk.deliver(&shown()), ["log heard"]);
}

/// One handler for each surface, the last that was given.
#[test]
fn a_later_handler_takes_the_place_of_the_first() {
    let mut desk = Desk::drawing(
        r#"geppio.ui.on("panel", () => {
          geppio.log.info("first");
          geppio.ui.on("panel", () => geppio.log.info("second"));
        });
        geppio.ui.on("status", () => geppio.log.info("status"));"#,
    );
    assert_eq!(desk.deliver(&shown()), ["log first"]);
    assert_eq!(desk.deliver(&shown()), ["log second"]);
    let status = event("status", UiHappened::Activate { target: None }, 0);
    assert_eq!(desk.deliver(&status), ["log status"]);
}

/// Whether the host reads each frame of the delivery of `ask`: a tree is read after its frame.
fn asked(desk: &mut Desk) -> (usize, Vec<String>) {
    let turn = desk.turn(&timer("ask"));
    let (mut read, mut said) = (0, Vec::new());
    for bytes in turn.frames().iter() {
        match desk.plugin.channel.receive(bytes) {
            Ok(Received::Frame(frame)) => match frame.into_frame() {
                ToHost::Log { message, .. } => said.push(message.raw().to_owned()),
                _ => read += 1,
            },
            // It is no tree, and the host could say so.
            Ok(Received::Refused { .. }) => read += 1,
            other => panic!("{other:?} for {} bytes", bytes.len()),
        }
    }
    (read, said)
}

/// A frame that the host cannot read ends the run, so what would make one is refused before it
/// leaves, for that request alone: a tree of more levels than a frame has besides the request
/// around it, one of more parts, and one that is too long.
#[test]
fn a_request_too_deep_or_too_large_is_refused_before_it_leaves() {
    let levels = limits::FRAME_DEPTH - 2;
    assert_eq!(number("TREE_LEVELS"), levels);
    let parts = limits::VALUE_PARTS;
    let long = limits::FRAME_BYTES;
    for (at, past, why) in [
        (
            format!("nested({levels})"),
            format!("nested({levels} + 1)"),
            "invalid params",
        ),
        (
            format!("full({parts})"),
            format!("full({parts} + 1)"),
            "budgetExceeded messageSize",
        ),
        (
            format!("'x'.repeat({long} - 200)"),
            format!("'x'.repeat({long})"),
            "budgetExceeded messageSize",
        ),
    ] {
        let mut desk = Desk::drawing(&format!(
            "{MAKERS}
            geppio.timer.on('ask', () => {{
              for (const tree of [{at}, {past}]) {{
                geppio.ui.render('panel', tree).catch((error) =>
                  geppio.log.info(error.code + ' ' + (error.reason ?? error.budget)));
              }}
            }});"
        ));
        assert_eq!(asked(&mut desk), (1, vec![why.to_owned()]), "{past}");
        assert_eq!(asked(&mut desk), (1, vec![why.to_owned()]), "it goes on");
    }
}

/// A long answer is one value of some 250,000 units, and reaches the host whole. A request that would be
/// longer than a frame is refused in the plugin, as is a text cut between the two halves of a character,
/// and the plugin goes on.
#[test]
fn a_long_value_arrives_whole() {
    const LINE: &str = "a line of an answer that goes on";
    const LINES: usize = 7_600;
    let mut desk = Desk::drawing(&format!(
        r#"const long = "{LINE}\n".repeat({LINES});
        geppio.timer.on("ask", () => {{
          for (const answer of [long, "x".repeat({}), "half of one \ud83d", "after"]) {{
            geppio.ui.values("talk", {{ answer }}).catch((error) =>
              geppio.log.info(error.code + " " + (error.reason ?? error.budget)));
          }}
        }});"#,
        limits::FRAME_BYTES
    ));
    for _ in 0..2 {
        let turn = desk.turn(&timer("ask"));
        let (mut came, mut said) = (Vec::new(), Vec::new());
        for bytes in turn.frames().iter() {
            let Ok(Received::Frame(frame)) = desk.plugin.channel.receive(bytes) else {
                panic!("the host reads each frame");
            };
            match frame.into_frame() {
                ToHost::Log { message, .. } => said.push(message.raw().to_owned()),
                ToHost::Request {
                    call: MethodCall::UiValues { values, .. },
                    ..
                } => came.extend(values.into_values()),
                other => panic!("{other:?}"),
            }
        }
        let long = format!("{LINE}\n").repeat(LINES);
        assert!(long.len() > 250_000);
        let whole = [long.as_str(), "after"].map(SourceValue::text);
        assert!(came == whole, "{} values", came.len());
        assert_eq!(said, ["budgetExceeded messageSize", "invalid params"]);
    }
}

/// The deepest tree within the limits has fewer levels than that: none that the host would take is
/// refused in the plugin.
#[test]
fn the_deepest_tree_the_host_takes_goes_out() {
    let source = format!(
        "let tree = {{ kind: 'segmented', key: 'k', label: {{ text: 'a.b', args: ['x'] }},
          options: [{{ key: 'o', label: {{ text: 'a.b', args: ['x'] }} }}] }};
        for (let level = 1; level < {}; level++) tree = {{ kind: 'column', children: [tree] }};
        geppio.ui.render('panel', tree);",
        limits::TREE_DEPTH
    );
    let started = start_of("1.1", &source, DEFAULTS, Vec::new(), Vec::new());
    let first = started.frames.first();
    let render = |frame: &ToHost| {
        matches!(
            frame,
            ToHost::Request {
                call: MethodCall::UiRender { .. },
                ..
            }
        )
    };
    assert!(first.is_some_and(render), "{first:?}");
}

/// What the panel's handler throws when it is given `thrown`, code of a plugin, and what the log
/// says of it.
fn failing(thrown: &str) -> Vec<String> {
    let mut desk = Desk::drawing(&format!(
        r#"let read = 0;
        geppio.ui.on("panel", (event) => {{ throw {thrown}; }});
        geppio.timer.on("read", () => geppio.log.info(String(read)));"#
    ));
    let mut said = desk.deliver(&typed("secret"));
    said.extend(desk.deliver(&timer("read")));
    said
}

/// What the line says of a handler that threw an error of the name `name`.
fn line(name: &str) -> String {
    format!("log The handler of change in panel failed: {name}")
}

/// The author sees which handler failed and with what error, and nothing of what the person wrote:
/// an error's message may quote it, and so may anything else that is thrown, its `name` included.
#[test]
fn the_failure_of_a_handler_puts_nothing_typed_in_the_log() {
    for (thrown, name) in [
        ("new RangeError(event.value)", "RangeError"),
        ("event.value", "Error"),
        ("event", "Error"),
        ("undefined", "Error"),
        ("{ name: event.value, reason: 'taken' }", "Error"),
        (
            "Object.create(new Error('x'), { name: { value: event.value } })",
            "Error",
        ),
        (
            "Object.assign(new Error('x'), { name: '$my_Error2' })",
            "$my_Error2",
        ),
    ] {
        assert_eq!(
            failing(thrown),
            [line(name), "log 0".to_owned()],
            "{thrown}"
        );
    }
    // One that fails later says the same, and the error of a request that it awaited has its name.
    for (fails, name) in [
        (
            r#"await geppio.ui.show(event.value + "\ud83d")"#,
            "GeppioError",
        ),
        ("throw { name: event.value }", "Error"),
    ] {
        let mut desk = Desk::drawing(&format!(
            r#"geppio.ui.on("panel", async (event) => {{
              await geppio.storage.get("k");
              geppio.ui.show(1).catch(() => {{}});
              {fails};
            }});"#
        ));
        assert_eq!(desk.deliver(&typed("secret")), ["k"]);
        assert_eq!(desk.answer_last(), [line(name)], "{fails}");
    }
}

/// The plugin chooses the name of an error, and could write there what the person wrote, or what
/// looks like another line: a name that is no plain word is not said.
#[test]
fn a_name_that_is_no_plain_word_is_not_said() {
    for name in [
        "'two words'",
        "'line\\nfeed'",
        "'\\u001b[31m'",
        "'caf\\u00e9'",
        "'\\ud83d'",
        "''",
        "{ toString: () => event.value }",
        "new String('Boxed')",
        "7",
    ] {
        let thrown = format!("Object.assign(new Error('x'), {{ name: {name} }})");
        assert_eq!(
            failing(&thrown),
            [line("Error"), "log 0".to_owned()],
            "{name}"
        );
    }
}

/// A long name is cut, and looked at only as far as it is said.
#[test]
fn a_long_name_is_cut() {
    let named = |name: &str| format!("Object.assign(new Error('x'), {{ name: {name} }})");
    let x = |times: usize| "x".repeat(times);
    for (name, said) in [
        ("'x'.repeat(64)", x(64)),
        ("'x'.repeat(65)", x(64)),
        ("'x'.repeat(64) + ' and more'", x(64)),
        ("'x'.repeat(63) + ' and more'", "Error".to_owned()),
    ] {
        assert_eq!(
            failing(&named(name)),
            [line(&said), "log 0".to_owned()],
            "{name}"
        );
    }
}

/// Reading a name may run the plugin's code: it is read once, whatever that code does, and what it
/// throws ends nothing. Of what is no error it is not read.
#[test]
fn a_name_is_read_once_and_what_that_throws_is_dropped() {
    let error = |get: &str| {
        format!("Object.defineProperty(new Error('x'), 'name', {{ get() {{ read++; {get} }} }})")
    };
    for (thrown, name, read) in [
        (error("throw event.value;"), "Error", 1),
        (
            error("return read === 1 ? 'Once' : event.value;"),
            "Once",
            1,
        ),
        (
            "{ get name() { read++; return 'Record'; } }".to_owned(),
            "Error",
            0,
        ),
        (
            "new Proxy(new Error('x'), { get() { read++; return 'Proxy'; } })".to_owned(),
            "Error",
            0,
        ),
    ] {
        assert_eq!(
            failing(&thrown),
            [line(name), format!("log {read}")],
            "{thrown}"
        );
    }
}

/// A handler of anything else that fails is its plugin's to notice, and nothing is said of it.
#[test]
fn only_the_handler_of_a_surface_has_its_failure_said() {
    let mut desk = Desk::drawing(r#"geppio.timer.on("bad", () => { throw new Error("no"); });"#);
    assert_eq!(desk.deliver(&timer("bad")), NOTHING);
}

/// The lines of failed handlers count among those of a delivery, however many end in one.
#[test]
fn the_lines_of_failures_keep_to_those_of_a_delivery() {
    let mut desk = Desk::drawing(
        r#"let fail;
        const gate = new Promise((_, reject) => { fail = reject; });
        geppio.ui.on("panel", () => gate);
        geppio.timer.on("fail", () => fail(new TypeError("no")));"#,
    );
    for _ in 0..150 {
        assert_eq!(desk.deliver(&typed("a")), NOTHING);
    }
    let said = desk.deliver(&timer("fail"));
    assert_eq!(said, vec![line("TypeError"); 100]);
    assert_eq!(desk.deliver(&typed("a")), [line("TypeError")]);
}

/// What the person did keeps to the pace as all else does: each event is a thing of its own, so
/// however many handlers wait and however much each asks for, few requests await their answer, few
/// numbers are open, and all of it goes out in the end. The host hands a plugin nothing that begins
/// while [`HELD_BUSY`] are open and an answer is to come, and so does this one.
#[test]
fn what_many_handlers_ask_for_keeps_to_the_pace() {
    const EVENTS: usize = 200;
    const EACH: usize = 6;
    let mut desk = Desk::drawing(&format!(
        r#"geppio.ui.on("panel", async () => {{
          for (let i = 0; i < {EACH} / 2; i++) {{
            await Promise.all([geppio.ui.values("a", {{ b: "c" }}), geppio.storage.get("k")]);
          }}
        }});"#
    ));
    let (mut events, mut most) = (0, 0);
    let mut open = BTreeSet::new();
    loop {
        let said = if events < EVENTS && open.len() < HELD_BUSY {
            events += 1;
            desk.deliver(&typed("a"))
        } else if let Some(said) = desk.answer_next() {
            said
        } else {
            break;
        };
        for line in &said {
            if let Some(number) = line.strip_prefix("held ") {
                open.insert(number.to_owned());
            } else if let Some(number) = line.strip_prefix("freed ") {
                open.remove(number);
            }
        }
        most = most.max(open.len());
        assert!(desk.open.len() <= ASKED);
    }
    let last = usize::try_from(desk.last).expect("a small number");
    assert_eq!((events, last, open.len()), (EVENTS, EVENTS * EACH, 0));
    assert!((HELD_BUSY..=limits::HELD_OPEN).contains(&most), "{most}");
}

/// Plugin code that replaces what the prelude uses changes neither what it is told nor the line of
/// a failure.
#[test]
fn tampering_with_built_ins_leaves_the_surfaces_as_they_are() {
    let mut desk = Desk::drawing(
        r#"geppio.ui.on("panel", (event) => {
          if (event.list === undefined) geppio.ui.show(event.surface);
          throw new RangeError(event.value);
        });
        Map.prototype.get = () => () => geppio.log.info("replaced");
        String.prototype.slice = () => "replaced";
        String.prototype.charCodeAt = () => 32;
        Error.isError = () => false;
        Object.prototype.list = "replaced";
        Object.prototype.shown = "replaced";
        Array.prototype[Symbol.iterator] = function* () {};
        JSON.stringify = () => "replaced";"#,
    );
    assert_eq!(
        desk.deliver(&typed("secret")),
        ["UiShow", line("RangeError").as_str()]
    );
    let id = RequestId::new(1).expect("an id").get();
    assert!(desk.open.contains_key(&id));
}
