use alloc::format;
use alloc::string::String;
use alloc::vec;

use serde_json::json;

use super::*;
use crate::error::{FrameProblem, Pointer};
use crate::id::{PluginId, Publisher};
use crate::text::PluginText;

fn channel() -> Channel {
    Channel::new(ApiLevel::CURRENT)
}

fn take(channel: &mut Channel, frame: &str) -> Result<Received, FrameProblem> {
    channel.receive(frame.as_bytes())
}

fn request(id: u64, method: &str, params: &str) -> String {
    format!(r#"{{"type":"request","id":{id},"method":"{method}","params":{params}}}"#)
}

/// A started channel that issued one call.
fn provider() -> Channel {
    let mut c = channel();
    let _ = c.next_call_id();
    assert!(take(&mut c, r#"{"type":"started"}"#).is_ok());
    c
}

/// The frame a channel accepted.
fn accepted(read: Result<Received, FrameProblem>) -> ToHost {
    match read {
        Ok(Received::Frame(frame)) => frame.into_frame(),
        other => panic!("expected a frame, got {other:?}"),
    }
}

#[test]
fn request_ids_follow_one_another_from_one() {
    let mut c = channel();
    let get = |id| request(id, "storage.get", r#"{"key":"a"}"#);
    assert!(matches!(take(&mut c, &get(1)), Ok(Received::Frame(_))));
    assert!(matches!(take(&mut c, &get(2)), Ok(Received::Frame(_))));
    assert_eq!(take(&mut c, &get(2)), Err(FrameProblem::Sequence));
    let mut c = channel();
    assert_eq!(take(&mut c, &get(2)), Err(FrameProblem::Sequence));
    let mut c = channel();
    assert_eq!(take(&mut c, &get(0)), Err(FrameProblem::Shape));
    // A refused request still takes its id.
    let mut c = channel();
    let refused = take(&mut c, &request(1, "Storage.get", "{}"));
    assert_eq!(
        refused,
        Ok(Received::Refused {
            id: RequestId::new(1).unwrap(),
            held: None,
            error: ReplyError::Invalid {
                reason: InvalidReason::Method,
                field: None
            },
            problem: None
        })
    );
    assert!(matches!(take(&mut c, &get(2)), Ok(Received::Frame(_))));
    // A cancel names a request sent.
    assert!(take(&mut c, r#"{"type":"cancel","id":2}"#).is_ok());
    assert!(take(&mut c, r#"{"type":"cancel","id":1}"#).is_ok());
    assert_eq!(
        take(&mut c, r#"{"type":"cancel","id":3}"#),
        Err(FrameProblem::Sequence)
    );
}

fn held(id: u64) -> String {
    format!(r#"{{"type":"held","id":{id}}}"#)
}

fn freed(id: u64) -> String {
    format!(r#"{{"type":"freed","id":{id}}}"#)
}

/// The request `id`, made in the delivery `held`.
fn made_in(id: u64, held: u64) -> String {
    format!(r#"{{"type":"request","id":{id},"held":{held},"method":"storage.keys","params":{{}}}}"#)
}

#[test]
fn a_request_that_waited_names_the_delivery_it_was_made_in() {
    let mut c = channel();
    let id = |n| HeldId::new(n).unwrap();
    assert_eq!(accepted(take(&mut c, &held(1))), ToHost::Held(id(1)));
    // It may be said again, and others opened beside it, in the order of their numbers.
    for frame in [held(1), held(2)] {
        assert!(take(&mut c, &frame).is_ok(), "{frame}");
    }
    for (request, of) in [(1, 1), (2, 2), (3, 1)] {
        let read = accepted(take(&mut c, &made_in(request, of)));
        let ToHost::Request { held, .. } = read else {
            panic!("{read:?}");
        };
        assert_eq!(held, Some(id(of)));
        assert_eq!(read.encode(), made_in(request, of));
    }
    assert_eq!(accepted(take(&mut c, &freed(1))), ToHost::Freed(id(1)));
    // One of them that is refused keeps its delivery.
    let unknown = made_in(4, 2).replace("storage.keys", "storage.list");
    let read = take(&mut c, &unknown);
    let Ok(Received::Refused { held, .. }) = read else {
        panic!("{read:?}");
    };
    assert_eq!(held, Some(id(2)));
    // And one that did not wait names none.
    assert!(take(&mut c, &request(5, "storage.keys", "{}")).is_ok());
}

/// Each is a frame the shipped prelude never sends.
#[test]
fn a_number_of_a_delivery_that_is_not_open_ends_the_instance() {
    let cases: [(&str, &[String], String); 9] = [
        ("not the next number", &[], held(2)),
        ("one left out", &[held(1)], held(3)),
        ("one that was freed", &[held(1), freed(1)], held(1)),
        ("a request of one never opened", &[], made_in(1, 1)),
        ("a request of the next one", &[held(1)], made_in(1, 2)),
        (
            "a request of one that was freed",
            &[held(1), freed(1)],
            made_in(1, 1),
        ),
        ("freed and never opened", &[], freed(1)),
        ("freed twice", &[held(1), freed(1)], freed(1)),
        (
            "freed twice, with another open",
            &[held(1), held(2), freed(1)],
            freed(1),
        ),
    ];
    for (what, before, frame) in cases {
        let mut c = channel();
        for frame in before {
            assert!(take(&mut c, frame).is_ok(), "{what}: {frame}");
        }
        assert_eq!(take(&mut c, &frame), Err(FrameProblem::Sequence), "{what}");
        assert!(c.dead(), "{what}");
    }
    for frame in [
        held(0),
        r#"{"type":"held","id":"1"}"#.to_owned(),
        r#"{"type":"held"}"#.to_owned(),
        r#"{"type":"held","id":1,"caller":"acme.notes"}"#.to_owned(),
        r#"{"type":"freed","id":1,"all":true}"#.to_owned(),
        made_in(1, 0),
        made_in(1, 1).replace(r#""held":1"#, r#""held":null"#),
    ] {
        let mut c = channel();
        assert_eq!(take(&mut c, &frame), Err(FrameProblem::Shape), "{frame}");
    }
}

#[test]
fn so_many_deliveries_may_be_open_and_not_one_more() {
    let most = u64::try_from(limits::HELD_OPEN).unwrap();
    let opened = || {
        let mut c = channel();
        for n in 1..=most {
            assert!(take(&mut c, &held(n)).is_ok(), "{n}");
        }
        c
    };
    assert_eq!(
        take(&mut opened(), &held(most + 1)),
        Err(FrameProblem::Sequence)
    );
    let mut c = opened();
    assert!(take(&mut c, &freed(7)).is_ok());
    assert!(take(&mut c, &held(most + 1)).is_ok(), "one left");
    assert_eq!(take(&mut c, &held(most + 2)), Err(FrameProblem::Sequence));
}

#[test]
fn replies_answer_issued_calls_after_the_start() {
    let mut c = channel();
    assert_eq!(c.next_call_id(), CallId::new(1));
    let reply = |id: u64| format!(r#"{{"type":"reply","id":{id},"result":null}}"#);
    // Before `started`: out of order, and the channel is dead.
    assert_eq!(take(&mut c, &reply(1)), Err(FrameProblem::Order));
    assert!(c.dead());
    let mut c = channel();
    assert_eq!(c.next_call_id(), CallId::new(1));
    assert_eq!(
        accepted(take(&mut c, r#"{"type":"started"}"#)),
        ToHost::Started
    );
    assert!(c.started());
    assert!(take(&mut c, &reply(1)).is_ok());
    // A reply to a finished call is the broker's to drop; to a call never issued, fatal.
    assert!(take(&mut c, &reply(1)).is_ok());
    assert_eq!(take(&mut c, &reply(2)), Err(FrameProblem::Sequence));
    for (start, problem) in [
        (r#"{"type":"started"}"#, FrameProblem::Order),
        (
            r#"{"type":"startFailed","message":"x"}"#,
            FrameProblem::Order,
        ),
    ] {
        let mut c = provider();
        assert_eq!(take(&mut c, start), Err(problem));
    }
}

#[test]
fn a_channel_is_dead_after_any_frame_that_ends_the_instance() {
    let fatal = [
        "{",
        r#"{"type":"nope"}"#,
        r#"{"type":"reply","id":1,"error":{"code":"denied","reason":"noGrant"}}"#,
        r#"{"type":"reply","id":2,"result":null}"#,
        r#"{"type":"log","level":"info","message":1}"#,
        r#"{"type":"cancel","id":5}"#,
    ];
    for frame in fatal {
        let mut c = provider();
        assert!(take(&mut c, frame).is_err(), "{frame}");
        assert!(c.dead());
        // Nothing more is read, a frame that was valid before included.
        assert_eq!(
            take(&mut c, r#"{"type":"reply","id":1,"result":null}"#),
            Err(FrameProblem::Order)
        );
        assert_eq!(
            take(&mut c, &request(1, "storage.keys", "{}")),
            Err(FrameProblem::Order)
        );
        assert_eq!(c.next_call_id(), None);
    }
    // A refusal and a reply too large do not end the instance.
    let mut c = provider();
    assert!(matches!(
        take(&mut c, &request(1, "storage.list", "{}")),
        Ok(Received::Refused { .. })
    ));
    let big = format!(
        r#"{{"type":"reply","id":1,"result":"{}"}}"#,
        "a".repeat(limits::VALUE_BYTES - 1)
    );
    assert_eq!(
        take(&mut c, &big),
        Ok(Received::ReplyTooLarge {
            id: CallId::new(1).unwrap()
        })
    );
    assert!(!c.dead());
    assert!(take(&mut c, &request(2, "storage.keys", "{}")).is_ok());
    assert_eq!(c.next_call_id(), CallId::new(2));
}

#[test]
fn free_texts_of_a_plugin_are_plugin_text() {
    let mut c = channel();
    let escape = format!("{}u001b", '\\');
    let frame = format!(
        r#"{{"type":"log","level":"warn","message":"a{escape}[2J{}u202eb"}}"#,
        '\\'
    );
    let ToHost::Log { level, message } = accepted(take(&mut c, &frame)) else {
        panic!("a log");
    };
    assert_eq!(level, LogLevel::Warn);
    assert_eq!(message.raw(), "a\u{1b}[2J\u{202e}b");
    assert_eq!(
        message.escaped(),
        format!("a{}u{{1b}}[2J{}u{{202e}}b", '\\', '\\')
    );
    let ToHost::StartFailed(message) = accepted(take(
        &mut c,
        r#"{"type":"startFailed","message":"SyntaxError"}"#,
    )) else {
        panic!("a failed start");
    };
    assert_eq!(message.raw(), "SyntaxError");
}

#[test]
fn nothing_is_read_after_a_failed_start() {
    let mut c = channel();
    assert!(take(&mut c, r#"{"type":"startFailed","message":"TypeError: x"}"#).is_ok());
    assert_eq!(
        take(&mut c, &request(1, "storage.keys", "{}")),
        Err(FrameProblem::Order)
    );
    assert_eq!(
        take(&mut c, r#"{"type":"started"}"#),
        Err(FrameProblem::Order)
    );
}

#[test]
fn a_provider_can_only_fail_be_unavailable_or_answer_too_much() {
    let mut c = provider();
    let error = |body: &str| format!(r#"{{"type":"reply","id":1,"error":{body}}}"#);
    for allowed in [
        r#"{"code":"failed"}"#,
        r#"{"code":"failed","message":"boom"}"#,
        r#"{"code":"unavailable"}"#,
    ] {
        assert!(take(&mut c, &error(allowed)).is_ok(), "{allowed}");
    }
    let id = c.next_call_id().unwrap();
    let too_large = r#"{"type":"reply","id":2,"error":{"code":"tooLarge"}}"#;
    assert_eq!(take(&mut c, too_large), Ok(Received::ReplyTooLarge { id }));
    for forged in [
        r#"{"code":"denied","reason":"noGrant"}"#,
        r#"{"code":"revoked"}"#,
        r#"{"code":"timeout"}"#,
        r#"{"code":"budgetExceeded","budget":"messageSize"}"#,
        r#"{"code":"invalid","reason":"params"}"#,
        r#"{"code":"unavailable","message":"x"}"#,
        r#"{"code":"tooLarge","message":"x"}"#,
        r#"{"code":"failed","message":1}"#,
        r#"{"code":"failed","failure":"storage"}"#,
        r#"{"code":"failed","caller":{"publisher":"local","id":"a.b"}}"#,
    ] {
        assert_eq!(
            take(&mut provider(), &error(forged)),
            Err(FrameProblem::Shape),
            "{forged}"
        );
    }
    let long = format!(r#"{{"code":"failed","message":"{}"}}"#, "x".repeat(1001));
    assert_eq!(
        take(&mut provider(), &error(&long)),
        Err(FrameProblem::Text)
    );
    assert_eq!(
        take(
            &mut c,
            r#"{"type":"reply","id":1,"result":1,"error":{"code":"failed"}}"#
        ),
        Err(FrameProblem::Shape)
    );
}

#[test]
fn a_failure_of_the_host_is_a_code_and_never_text() {
    let reply = |error: ReplyError| {
        ToGuest::Reply {
            id: RequestId::new(1).unwrap(),
            outcome: Err(error),
        }
        .encode()
    };
    assert_eq!(
        reply(ReplyError::Failed(Failure::Host(HostFailure::Storage))),
        r#"{"type":"reply","id":1,"error":{"code":"failed","failure":"storage"}}"#
    );
    let message = PluginText::new("disk full", limits::FAILED_UNITS);
    assert_eq!(
        reply(ReplyError::Failed(Failure::Provider { message })),
        r#"{"type":"reply","id":1,"error":{"code":"failed","message":"disk full"}}"#
    );
    // A provider's message is written only within its limit (a provider's always is).
    let long = PluginText::new(&"x".repeat(limits::FAILED_UNITS + 1), limits::LOG_UNITS);
    assert_eq!(
        reply(ReplyError::Failed(Failure::Provider { message: long })),
        r#"{"type":"reply","id":1,"error":{"code":"failed"}}"#
    );
    for failure in HostFailure::ALL {
        assert_eq!(HostFailure::parse(failure.name()), Some(*failure));
        assert!(crate::level::available(failure.since(), ApiLevel::CURRENT));
    }
}

#[test]
fn params_are_exactly_the_methods_record() {
    let mut c = channel();
    let mut next = 0;
    let mut outcome = |method: &str, params: &str| {
        next += 1;
        take(&mut c, &request(next, method, params))
    };
    let refused = |field: Option<&str>| ReplyError::Invalid {
        reason: InvalidReason::Params,
        field: field.map(|f| f.split('/').fold(Pointer::root(), |p, k| p.key(k))),
    };
    let refusal = |r: Result<Received, FrameProblem>| match r {
        Ok(Received::Refused { error, .. }) => error,
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert_eq!(refusal(outcome("storage.get", "{}")), refused(Some("key")));
    assert_eq!(
        refusal(outcome("storage.get", r#"{"key":""}"#)),
        refused(Some("key"))
    );
    assert_eq!(
        refusal(outcome("storage.get", r#"{"key":"a","x":1}"#)),
        refused(None)
    );
    assert_eq!(
        refusal(outcome("storage.set", r#"{"key":"a","value":null}"#)),
        refused(Some("value"))
    );
    assert_eq!(
        refusal(outcome("storage.keys", r#"{"key":"a"}"#)),
        refused(None)
    );
    assert_eq!(
        refusal(outcome("timer.set", r#"{"name":"t","afterMs":999}"#)),
        refused(Some("afterMs"))
    );
    assert_eq!(
        refusal(outcome(
            "timer.set",
            r#"{"name":"t","afterMs":1000,"everyMs":1000.0}"#
        )),
        refused(Some("everyMs"))
    );
    assert_eq!(
        refusal(outcome(
            "endpoints.emit",
            r#"{"name":"geppio.x","version":1,"payload":1}"#
        )),
        refused(Some("name"))
    );
    let call = |provider: &str| {
        format!(r#"{{"provider":{provider},"kind":"service","name":"a","version":1,"input":null}}"#)
    };
    assert_eq!(
        refusal(outcome(
            "endpoints.call",
            &call(r#"{"publisher":"official","id":"a.b"}"#)
        )),
        refused(Some("provider/publisher"))
    );
    assert_eq!(
        refusal(outcome(
            "endpoints.call",
            &call(r#"{"publisher":"local","id":"gepplabs.b"}"#)
        )),
        refused(Some("provider/id"))
    );
    assert_eq!(
        refusal(outcome(
            "endpoints.call",
            &call(r#"{"publisher":"local","id":"a.b","caller":"x"}"#)
        )),
        ReplyError::Invalid {
            reason: InvalidReason::Params,
            field: Some(Pointer::root().key("provider"))
        }
    );
    assert!(matches!(
        outcome(
            "endpoints.call",
            &call(r#"{"publisher":"local","id":"a.b"}"#)
        ),
        Ok(Received::Frame(_))
    ));
}

/// A plugin names a project by its key and by nothing else: no path, no name, no installation.
#[test]
fn a_project_is_asked_for_by_a_key_alone() {
    let key = "0f".repeat(16);
    let mut c = channel();
    let read = accepted(take(&mut c, &request(1, "projects.list", "{}")));
    assert_eq!(read.encode(), request(1, "projects.list", "{}"));
    let params = format!(r#"{{"project":"{key}"}}"#);
    let read = accepted(take(&mut c, &request(2, "projects.get", &params)));
    assert_eq!(read.encode(), request(2, "projects.get", &params));

    let invalid = |field: Option<&str>| ReplyError::Invalid {
        reason: InvalidReason::Params,
        field: field.map(|name| Pointer::root().key(name)),
    };
    let at = Some("project");
    for (id, (method, params, field)) in [
        ("projects.list", format!(r#"{{"project":"{key}"}}"#), None),
        ("projects.list", String::from(r#"{"all":true}"#), None),
        ("projects.get", String::from("{}"), at),
        ("projects.get", String::from(r#"{"project":7}"#), at),
        ("projects.get", String::from(r#"{"project":""}"#), at),
        ("projects.get", format!(r#"{{"project":"{key}0"}}"#), at),
        ("projects.get", String::from(r#"{"project":"C:/a"}"#), at),
        (
            "projects.get",
            format!(r#"{{"project":"{}"}}"#, key.to_uppercase()),
            at,
        ),
        (
            "projects.get",
            format!(r#"{{"project":"{key}","installation":"x"}}"#),
            None,
        ),
        (
            "projects.get",
            format!(r#"{{"project":"{key}","name":"Notes"}}"#),
            None,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        match take(&mut c, &request(id as u64 + 3, method, &params)) {
            Ok(Received::Refused { error, .. }) => {
                assert_eq!(error, invalid(field), "{method} {params}");
            }
            other => panic!("{method} {params}: {other:?}"),
        }
    }
    // A plugin of 1.0 has no such method.
    for method in ["projects.list", "projects.get"] {
        assert_eq!(Method::lookup(method, ApiLevel::new(1, 0)), None);
    }
}

/// The contract has no method that adds a project, shares one, trusts one or says where it is.
#[test]
fn a_plugin_has_no_way_to_change_who_can_see() {
    let of_projects: Vec<&str> = METHODS
        .iter()
        .map(|spec| spec.name)
        .filter(|name| name.contains("project"))
        .collect();
    assert_eq!(of_projects, ["projects.list", "projects.get"]);
    let of_a_project: Vec<(&str, &str)> = METHODS
        .iter()
        .flat_map(|spec| spec.params.iter().map(move |param| (spec.name, param.name)))
        .filter(|(_, param)| param.contains("project") || param.contains("path"))
        .collect();
    assert_eq!(of_a_project, [("projects.get", "project")]);
}

#[test]
fn a_value_is_bounded_in_depth_then_in_size() {
    let mut c = channel();
    let nested = |levels: usize| format!("{}1{}", "[".repeat(levels), "]".repeat(levels));
    let set = |id: u64, value: &str| {
        request(
            id,
            "storage.set",
            &format!(r#"{{"key":"k","value":{value}}}"#),
        )
    };
    assert!(matches!(
        take(&mut c, &set(1, &nested(32))),
        Ok(Received::Frame(_))
    ));
    assert_eq!(
        take(&mut c, &set(2, &nested(33))),
        Ok(Received::Refused {
            id: RequestId::new(2).unwrap(),
            held: None,
            error: ReplyError::invalid_params("value"),
            problem: None
        })
    );
    // 253,952 bytes as the host encodes it, then one more.
    let text = |len: usize| format!("\"{}\"", "a".repeat(len - 2));
    assert!(matches!(
        take(&mut c, &set(3, &text(limits::VALUE_BYTES))),
        Ok(Received::Frame(_))
    ));
    assert_eq!(
        take(&mut c, &set(4, &text(limits::VALUE_BYTES + 1))),
        Ok(Received::Refused {
            id: RequestId::new(4).unwrap(),
            held: None,
            error: ReplyError::BudgetExceeded(crate::Budget::MessageSize),
            problem: None
        })
    );
}

#[test]
fn a_frame_is_admitted_by_its_length() {
    let c = channel();
    assert_eq!(c.admit(limits::FRAME_BYTES), Admission::Accepted);
    assert_eq!(c.admit(limits::FRAME_BYTES + 1), Admission::TooLarge);
    let mut c = channel();
    let padded = format!(
        "{{\"type\":\"started\"}}{}",
        " ".repeat(limits::FRAME_BYTES - 18)
    );
    assert_eq!(padded.len(), limits::FRAME_BYTES);
    assert!(take(&mut c, &padded).is_ok());
    let mut c = channel();
    assert_eq!(
        take(&mut c, &format!("{padded} ")),
        Err(FrameProblem::TooLarge)
    );
}

#[test]
fn host_frames_round_trip() {
    let plugin = PluginRef {
        publisher: Publisher::Local,
        id: PluginId::parse("acme.notes").unwrap(),
    };
    let frames = vec![
        ToGuest::Init(Init {
            api: ApiLevel::CURRENT,
            plugin: plugin.clone(),
            reason: StartReason::Demand,
            locale: Locale::PtBr,
            persistent: false,
            budgets: crate::budget::DEFAULTS,
            exposes: vec![],
            consumes: vec![],
        }),
        ToGuest::Reply {
            id: RequestId::new(3).unwrap(),
            outcome: Ok(Json::from_host_value(json!({"b": 1, "a": [true, null]})).unwrap()),
        },
        ToGuest::Reply {
            id: RequestId::new(4).unwrap(),
            outcome: Err(ReplyError::Failed(Failure::Provider {
                message: PluginText::new(&"x".repeat(1000), limits::FAILED_UNITS),
            })),
        },
        ToGuest::Reply {
            id: RequestId::new(5).unwrap(),
            outcome: Err(ReplyError::Failed(Failure::Host(HostFailure::Storage))),
        },
        ToGuest::Reply {
            id: RequestId::new(7).unwrap(),
            outcome: Err(ReplyError::Denied(DenyReason::Project)),
        },
        ToGuest::Event(Event::Projects),
        ToGuest::Cancel(CallId::new(limits::ID_MAX).unwrap()),
    ];
    let budgets = crate::Budget::ALL.iter().map(|budget| ToGuest::Reply {
        id: RequestId::new(6).unwrap(),
        outcome: Err(ReplyError::BudgetExceeded(*budget)),
    });
    for frame in frames.into_iter().chain(budgets) {
        let bytes = frame.encode();
        let decoded = ToGuest::decode(bytes.as_bytes()).unwrap();
        assert_eq!(decoded, frame);
        assert_eq!(decoded.encode(), bytes);
    }
    // Objects of a value are written in the bytes' order of their keys.
    let reply = ToGuest::Reply {
        id: RequestId::new(1).unwrap(),
        outcome: Ok(Json::from_host_value(json!({"b": 1, "a": 2})).unwrap()),
    };
    assert_eq!(
        reply.encode(),
        r#"{"type":"reply","id":1,"result":{"a":2,"b":1}}"#
    );
}

#[test]
fn ids_and_json_have_their_ranges() {
    assert_eq!(RequestId::new(0), None);
    assert_eq!(
        RequestId::new(limits::ID_MAX).map(RequestId::get),
        Some(limits::ID_MAX)
    );
    assert_eq!(RequestId::new(limits::ID_MAX + 1), None);
    assert_eq!(Json::null().encode(), "null");
    assert_eq!(Json::null().encoded_len(), 4);
    let mut deep = json!(1);
    for _ in 0..32 {
        deep = json!([deep]);
    }
    assert!(Json::from_host_value(deep.clone()).is_ok());
    assert_eq!(
        Json::from_host_value(json!([deep])),
        Err(crate::GrammarProblem::TooDeep)
    );
    // The channel's call ids stop at 2^53 - 1.
    let mut c = channel();
    c.last_call = limits::ID_MAX - 1;
    assert_eq!(c.next_call_id(), CallId::new(limits::ID_MAX));
    assert_eq!(c.next_call_id(), None);
}

#[test]
fn every_method_has_its_row() {
    for method in Method::ALL.iter().copied() {
        assert_eq!(method.spec().method, method);
        assert_eq!(
            Method::lookup(method.name(), ApiLevel::CURRENT),
            Some(method)
        );
        assert!(crate::level::available(method.since(), ApiLevel::CURRENT));
    }
    assert_eq!(METHODS.len(), Method::ALL.len());
    assert_eq!(Method::lookup("Storage.get", ApiLevel::CURRENT), None);
    assert_eq!(Method::lookup("storage.get ", ApiLevel::CURRENT), None);
}
