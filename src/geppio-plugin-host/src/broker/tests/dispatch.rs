//! One instance's frames through the broker: identity, the start, the rate budget before any
//! other answer, its own data, timers and log, and what the activity log records.

use geppio_plugin_api::protocol::{
    DenyReason, InvalidReason, LogLevel, Method, MethodCall, ReplyError, RequestId, ToGuest, ToHost,
};
use geppio_plugin_api::{Budget, Capability, Name, PluginText, Pointer};
use serde_json::json;

use super::only::sample;
use super::*;
use crate::activity::{About, Verdict};
use crate::broker::EndCause;

fn set(text: &str, value: serde_json::Value) -> MethodCall {
    MethodCall::StorageSet {
        key: skey(text),
        value: json(value),
    }
}

fn get(text: &str) -> MethodCall {
    MethodCall::StorageGet { key: skey(text) }
}

#[test]
fn an_identity_field_in_a_frame_ends_the_instance_with_no_effect() {
    let mut w = world(false);
    let reader = Guest::start(&mut w.broker, w.reader);
    let forged = r#"{"type":"request","id":1,"method":"storage.set","params":{"key":"a","value":1},"caller":{"publisher":"local","id":"acme.store"}}"#;
    assert_eq!(reader.raw(&mut w.broker, forged), Dispatched::Ended);
    let end = w.broker.ends(w.reader).last().unwrap().clone();
    assert_eq!((end.instance, end.installation), (reader.id, w.reader));
    assert!(matches!(end.cause, EndCause::Frame(_)));
    assert_eq!(
        w.broker.dispatch(reader.id, b"{}", now()),
        Err(crate::error::HostError::Unknown)
    );
    let mut again = Guest::start(&mut w.broker, w.reader);
    let id = again.request(&mut w.broker, get("a"));
    assert_eq!(
        again.reply(&mut w.broker, id).unwrap().value(),
        &json!(null),
        "nothing was set"
    );
}

#[test]
fn a_failed_start_ends_the_instance_and_keeps_its_text_as_the_plugins() {
    let mut w = world(false);
    let id = w
        .broker
        .activate(
            w.reader,
            geppio_plugin_api::protocol::StartReason::Startup,
            now(),
        )
        .unwrap();
    let _init = w.broker.next_frame(id, now()).unwrap();
    let text = PluginText::new("boom\u{202e}", 2_000).unwrap();
    let frame = ToHost::StartFailed(text.clone()).encode();
    assert_eq!(
        w.broker.dispatch(id, frame.as_bytes(), now()),
        Ok(Dispatched::Ended)
    );
    let end = w.broker.ends(w.reader).last().unwrap().clone();
    let EndCause::StartFailed(kept) = end.cause else {
        panic!("{end:?}");
    };
    assert_eq!(kept.raw(), "boom\u{202e}");
    assert_eq!(kept.escaped(), "boom\\u{202e}");
}

#[test]
fn every_request_counts_toward_the_rate_and_the_rate_is_answered_first() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    for n in 0..60 {
        reader.request(&mut w.broker, get(&format!("k{n}")));
    }
    // A request the channel refuses (an unknown method) still takes its share.
    for n in 61..=120 {
        let unknown =
            format!(r#"{{"type":"request","id":{n},"method":"storage.list","params":{{}}}}"#);
        reader.raw(&mut w.broker, &unknown);
    }
    let replies = reader.frames(&mut w.broker);
    assert_eq!(replies.len(), 120);
    let refused = r#"{"type":"request","id":121,"method":"storage.list","params":{}}"#;
    reader.raw(&mut w.broker, refused);
    // Requests 61 to 120 used ids the guest did not count; continue from 122.
    let frame = ToHost::Request {
        id: geppio_plugin_api::protocol::RequestId::new(122).unwrap(),
        call: get("x"),
    };
    reader.send(&mut w.broker, &frame);
    let over: Vec<_> = reader.frames(&mut w.broker);
    assert_eq!(over.len(), 2);
    for frame in over {
        let geppio_plugin_api::protocol::ToGuest::Reply { outcome, .. } = frame else {
            panic!("{frame:?}");
        };
        assert_eq!(
            outcome,
            Err(ReplyError::BudgetExceeded(Budget::Rate)),
            "before invalid"
        );
    }
    let log = w.broker.grants().activity(w.reader).unwrap();
    let last = log.decisions().last().unwrap();
    assert_eq!(
        (last.about.clone(), last.verdict, last.count),
        (About::Request, Verdict::Refused(Budget::Rate), 2)
    );
    // A second later the bucket holds 60 more.
    let later = now().after(crate::time::SECOND);
    let frame = ToHost::Request {
        id: geppio_plugin_api::protocol::RequestId::new(123).unwrap(),
        call: get("x"),
    };
    w.broker
        .dispatch(reader.id, frame.encode().as_bytes(), later)
        .unwrap();
    assert!(
        reader
            .reply(
                &mut w.broker,
                geppio_plugin_api::protocol::RequestId::new(123).unwrap()
            )
            .is_ok()
    );
}

#[test]
fn own_data_is_its_own_and_within_its_budget() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let mut store = Guest::start(&mut w.broker, w.store);
    let id = reader.request(&mut w.broker, set("note", json!({"a": 1})));
    assert!(reader.reply(&mut w.broker, id).is_ok());
    let id = store.request(&mut w.broker, get("note"));
    assert_eq!(
        store.reply(&mut w.broker, id).unwrap().value(),
        &json!(null),
        "another plugin's data"
    );
    let id = reader.request(&mut w.broker, get("note"));
    assert_eq!(
        reader.reply(&mut w.broker, id).unwrap().value(),
        &json!({"a": 1})
    );
    // One value at its limit, and one byte past it.
    let at_limit = "a".repeat(65_536 - 2);
    let id = reader.request(&mut w.broker, set("big", json!(at_limit)));
    assert!(reader.reply(&mut w.broker, id).is_ok());
    let id = reader.request(&mut w.broker, set("big", json!(format!("{at_limit}a"))));
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::BudgetExceeded(Budget::Storage))
    );
    let id = reader.request(&mut w.broker, MethodCall::StorageKeys);
    assert_eq!(
        reader.reply(&mut w.broker, id).unwrap().value(),
        &json!(["big", "note"])
    );
    let id = reader.request(
        &mut w.broker,
        MethodCall::StorageDelete { key: skey("big") },
    );
    assert!(reader.reply(&mut w.broker, id).is_ok());
    let id = reader.request(&mut w.broker, MethodCall::StorageKeys);
    assert_eq!(
        reader.reply(&mut w.broker, id).unwrap().value(),
        &json!(["note"])
    );
}

#[test]
fn the_storage_quota_counts_keys_and_bytes() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    for n in 0..1_023 {
        let at = now().after(n * 20);
        reader.request_at(&mut w.broker, set(&format!("k{n:04}"), json!(1)), at);
    }
    let replies = reader.frames(&mut w.broker);
    assert_eq!(replies.len(), 1_023);
    let last = now().after(1_100 * 20);
    reader.request_at(&mut w.broker, set("k1023", json!(1)), last);
    let id = reader.request_at(&mut w.broker, set("k1024", json!(1)), last.after(20));
    let frames = reader.frames(&mut w.broker);
    let geppio_plugin_api::protocol::ToGuest::Reply { id: got, outcome } = &frames[1] else {
        panic!("{frames:?}");
    };
    assert_eq!(
        (*got, outcome.clone()),
        (id, Err(ReplyError::BudgetExceeded(Budget::Storage))),
        "1,025 keys"
    );
}

#[test]
fn timers_are_a_budget() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let timer = |n: usize| MethodCall::TimerSet {
        name: Name::parse(&format!("tick.t{n}")).unwrap(),
        after_ms: 1_000,
        every_ms: None,
    };
    for n in 0..16 {
        reader.request(&mut w.broker, timer(n));
    }
    let replies = reader.frames(&mut w.broker);
    assert!(replies.iter().all(|f| matches!(
        f,
        geppio_plugin_api::protocol::ToGuest::Reply { outcome: Ok(_), .. }
    )));
    let id = reader.request(&mut w.broker, timer(16));
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::BudgetExceeded(Budget::Timers))
    );
    let id = reader.request(&mut w.broker, timer(3));
    assert!(
        reader.reply(&mut w.broker, id).is_ok(),
        "the same name replaces"
    );
    let id = reader.request(
        &mut w.broker,
        MethodCall::TimerClear {
            name: Name::parse("tick.t3").unwrap(),
        },
    );
    assert!(reader.reply(&mut w.broker, id).is_ok());
    let id = reader.request(&mut w.broker, timer(16));
    assert!(reader.reply(&mut w.broker, id).is_ok());
    assert_eq!(w.broker.timers.of(&installation(READER, 1)).count(), 16);
}

#[test]
fn a_log_line_is_kept_as_the_plugin_wrote_it_and_shown_escaped() {
    let mut w = world(false);
    let reader = Guest::start(&mut w.broker, w.reader);
    let text = PluginText::new("saved \u{1b}[31mred\\", 2_000).unwrap();
    reader.send(
        &mut w.broker,
        &ToHost::Log {
            level: LogLevel::Warn,
            message: text,
        },
    );
    let line = w.broker.log(w.reader).next().unwrap().clone();
    assert_eq!(line.raw(), "saved \u{1b}[31mred\\");
    assert_eq!(line.escaped(), "saved \\u{1b}[31mred\\\\");
    assert_eq!(line.level(), LogLevel::Warn);
    assert!(reader.frames(&mut w.broker).is_empty(), "one way");
    // Under a policy that refuses logging, the line is dropped and the refusal recorded.
    w.broker
        .set_policy(Policy::open().denying(Capability::Log), now());
    let text = PluginText::new("dropped", 2_000).unwrap();
    reader.send(
        &mut w.broker,
        &ToHost::Log {
            level: LogLevel::Info,
            message: text,
        },
    );
    assert_eq!(w.broker.log(w.reader).count(), 1);
    let last = w
        .broker
        .grants()
        .activity(w.reader)
        .unwrap()
        .decisions()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last.verdict, Verdict::Denied(DenyReason::Policy));
}

#[test]
fn every_decision_is_recorded_and_identical_ones_are_counted() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    for n in 0..5 {
        reader.request(&mut w.broker, get(&format!("k{n}")));
    }
    reader.request(
        &mut w.broker,
        call(
            STORE,
            geppio_plugin_api::CallKind::Service,
            "store.get",
            json!(1),
        ),
    );
    let log = w.broker.grants().activity(w.reader).unwrap();
    let decisions: Vec<_> = log
        .decisions()
        .map(|d| (d.about.clone(), d.verdict, d.count))
        .collect();
    assert_eq!(
        decisions,
        vec![
            (About::Capability(Capability::Storage), Verdict::Allowed, 5),
            (
                About::Edge {
                    provider: plugin(STORE),
                    key: store_get()
                },
                Verdict::Denied(DenyReason::NoGrant),
                1
            ),
        ]
    );
    assert_eq!(log.changes().count(), 0, "no change of a grant here");
}

/// A broker with one plugin, of this build's level, that declares nothing.
fn with_agents() -> (Broker<MemoryDisk>, InstallationId) {
    let mut broker = Broker::new(setup::<MemoryDisk>(Policy::open()));
    let agents = installation("acme.agents", 7);
    let id = agents.id();
    let nothing_declared = interface("acme.agents", json!([]));
    broker
        .install(agents, nothing_declared, Vec::new(), now())
        .unwrap();
    (broker, id)
}

/// A request that is not valid is answered at the member at fault, recorded so, and ends nothing:
/// the next one is answered as ever.
#[test]
fn a_request_that_is_not_valid_is_answered_at_its_place_and_ends_nothing() {
    let (mut broker, agents) = with_agents();
    let guest = Guest::start(&mut broker, agents);
    let request = |id: u64, method: &str, params: &str| {
        format!(r#"{{"type":"request","id":{id},"method":"{method}","params":{params}}}"#)
    };
    let no_key = request(1, "ui.focus", r#"{"surface":"agents"}"#);
    assert_eq!(guest.raw(&mut broker, &no_key), Dispatched::Read);
    let id = |id: u64| RequestId::new(id).unwrap();
    let answer = guest.reply(&mut broker, id(1));
    let Err(ReplyError::Invalid { reason, field }) = answer else {
        panic!("{answer:?}");
    };
    let place = field.map(|field| field.as_str().to_owned());
    assert_eq!(
        (reason, place),
        (InvalidReason::Params, Some("/key".to_owned()))
    );
    assert!(broker.ends(agents).next().is_none());
    let next = request(2, "storage.keys", "{}");
    assert_eq!(guest.raw(&mut broker, &next), Dispatched::Read);
    assert!(guest.reply(&mut broker, id(2)).is_ok());
    let log = broker.grants().activity(agents).unwrap();
    let first = log.decisions().next().unwrap();
    assert_eq!(
        (first.about.clone(), first.verdict),
        (About::Request, Verdict::Invalid)
    );
}

/// A plugin of 1.0 has every capability that needs no declaration, and none of what came later:
/// its level refuses each request of the interface before its authority is asked.
#[test]
fn a_plugin_of_1_0_has_no_request_of_the_interface() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let later = Method::ALL.iter().filter(|method| method.since() > 0);
    let (reason, field) = (InvalidReason::Method, None);
    let unknown = ReplyError::Invalid { reason, field };
    for method in later {
        let request = reader.request(&mut w.broker, sample(*method));
        let answer = reader.reply(&mut w.broker, request);
        assert_eq!(answer, Err(unknown.clone()), "{}", method.name());
    }
    let log = w.broker.grants().activity(w.reader).unwrap();
    let decided: Vec<_> = log
        .decisions()
        .map(|d| (d.about.clone(), d.verdict, d.count))
        .collect();
    assert_eq!(decided, [(About::Request, Verdict::Invalid, 4)]);
}

/// The requests of the interface share the rate of all the others, and it is answered first.
#[test]
fn an_interface_request_takes_its_share_of_the_rate() {
    let (mut broker, agents) = with_agents();
    let mut guest = Guest::start(&mut broker, agents);
    for _ in 0..121 {
        guest.request(&mut broker, sample(Method::UiShow));
    }
    let answers = guest
        .frames(&mut broker)
        .into_iter()
        .map(|frame| match frame {
            ToGuest::Reply {
                outcome: Err(error),
                ..
            } => error,
            other => panic!("{other:?}"),
        });
    let mut expected = vec![not_its_own(); 120];
    expected.push(ReplyError::BudgetExceeded(Budget::Rate));
    assert_eq!(answers.collect::<Vec<_>>(), expected);
}

/// The answer to a request about a surface that the plugin's manifest does not have.
fn not_its_own() -> ReplyError {
    ReplyError::Invalid {
        reason: InvalidReason::Params,
        field: Some(Pointer::root().key("surface")),
    }
}

/// Each request of the interface is decided and recorded like any other. This plugin declares no
/// surface, so the three that name one are answered that it has none; the values, which are of
/// no surface, are taken. The instance goes on.
#[test]
fn an_interface_request_is_decided_first_and_names_its_own_surfaces() {
    let (mut broker, agents) = with_agents();
    let mut guest = Guest::start(&mut broker, agents);
    let mut answers = |broker: &mut Broker<MemoryDisk>, refused: Option<ReplyError>| {
        let of_interface = Method::ALL.iter().filter(|m| m.name().starts_with("ui."));
        for method in of_interface {
            let request = guest.request(broker, sample(*method));
            let answer = guest.reply(broker, request);
            let expected = match (&refused, method) {
                (Some(refused), _) => Err(refused.clone()),
                (None, Method::UiValues) => Ok(json(json!(null))),
                (None, _) => Err(not_its_own()),
            };
            assert_eq!(answer, expected, "{}", method.name());
        }
        let request = guest.request(broker, get("a"));
        assert!(guest.reply(broker, request).is_ok(), "it goes on");
    };
    answers(&mut broker, None);
    // Where the policy refuses surfaces the answer says so, whichever surface it names.
    broker.set_policy(Policy::open().denying(Capability::Surface), now());
    let refused = ReplyError::Denied(DenyReason::Policy);
    answers(&mut broker, Some(refused));
    let log = broker.grants().activity(agents).unwrap();
    let mut decided: Vec<_> = log
        .decisions()
        .filter(|d| d.about == About::Capability(Capability::Surface))
        .map(|d| (format!("{:?}", d.verdict), d.count))
        .collect();
    decided.sort();
    let count = |verdict: Verdict, count| (format!("{verdict:?}"), count);
    // Equal ones in a row are one entry, and the values were asked for between the others.
    let mut expected = vec![
        count(Verdict::Allowed, 1),
        count(Verdict::Invalid, 1),
        count(Verdict::Invalid, 2),
        count(Verdict::Denied(DenyReason::Policy), 4),
    ];
    expected.sort();
    assert_eq!(decided, expected);
}

/// What a request holds is read before its authority is asked, but for the inside of a tree: a
/// fault is answered at its place where the policy refuses surfaces too.
#[test]
fn a_fault_in_an_interface_request_is_told_before_the_permission() {
    let (mut broker, agents) = with_agents();
    let guest = Guest::start(&mut broker, agents);
    broker.set_policy(Policy::open().denying(Capability::Surface), now());
    let mut show = |id: u64, surface: &str| {
        let request = format!(
            r#"{{"type":"request","id":{id},"method":"ui.show","params":{{"surface":"{surface}"}}}}"#
        );
        assert_eq!(guest.raw(&mut broker, &request), Dispatched::Read);
        guest.reply(&mut broker, RequestId::new(id).unwrap())
    };
    let answer = show(1, "geppio");
    let Err(ReplyError::Invalid {
        field: Some(at), ..
    }) = answer
    else {
        panic!("{answer:?}");
    };
    assert_eq!(at.as_str(), "/surface");
    let denied = Err(ReplyError::Denied(DenyReason::Policy));
    assert_eq!(show(2, "agents"), denied);
}

/// The bytes of the store: sixteen keys `k00` to `k15`, each with a string value whose
/// encoded length is 65,533 (`"` and 65,531 characters and `"`), make 16 × 3 + 16 × 65,533 =
/// 1,048,576 bytes: the quota exactly.
#[test]
fn the_storage_quota_counts_bytes_at_the_limit_and_one_past() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let value = |extra: usize| json!("v".repeat(65_531 + extra));
    for n in 0..16 {
        let id = reader.request(&mut w.broker, set(&format!("k{n:02}"), value(0)));
        assert!(reader.reply(&mut w.broker, id).is_ok(), "k{n:02}");
    }
    let id = reader.request(&mut w.broker, set("x", json!(1)));
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::BudgetExceeded(Budget::Storage)),
        "one key past the bytes"
    );
    let id = reader.request(&mut w.broker, set("k03", value(0)));
    assert!(
        reader.reply(&mut w.broker, id).is_ok(),
        "replacing a value at the limit"
    );
    let id = reader.request(&mut w.broker, set("k03", value(1)));
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::BudgetExceeded(Budget::Storage)),
        "one byte past"
    );
    let id = reader.request(
        &mut w.broker,
        MethodCall::StorageDelete { key: skey("k03") },
    );
    assert!(reader.reply(&mut w.broker, id).is_ok());
    let id = reader.request(&mut w.broker, set("x", json!(1)));
    assert!(
        reader.reply(&mut w.broker, id).is_ok(),
        "the room the deleted value left"
    );
}

#[test]
fn own_data_outlives_its_instance() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let id = reader.request(&mut w.broker, set("kept", json!([1, 2])));
    assert!(reader.reply(&mut w.broker, id).is_ok());
    w.broker.stop(w.reader, now()).unwrap();
    let mut again = Guest::start(&mut w.broker, w.reader);
    assert!(again.id != reader.id, "a new instance");
    let id = again.request(&mut w.broker, get("kept"));
    assert_eq!(
        again.reply(&mut w.broker, id).unwrap().value(),
        &json!([1, 2])
    );
}
