//! Frames (`cases/frames.json`): one section per kind of frame and direction, and sequences.
//! A frame from an instance is read by a new channel, prepared by `calls` (call ids the host
//! issued) and `before` (frames it read first); its result is the frame as written back, the
//! refusal the host replies with (for a tree with its `problem`, which the reply leaves out), a
//! reply too large for its caller, or the problem that ends the instance. Every frame read is
//! read again from its own encoding as the same frame; every host frame decodes and encodes to
//! the same bytes.

use geppio_plugin_api::protocol::{Channel, ReplyError, RequestId, ToGuest};
use geppio_plugin_api::{ApiLevel, FrameProblem, Received};
use serde_json::json;

use crate::common::{Cases, Json, Results, bytes, expand};

const GUEST: [&str; 8] = [
    "request",
    "reply",
    "cancel",
    "held",
    "freed",
    "log",
    "started",
    "startFailed",
];
const HOST: [&str; 5] = ["init", "hostReply", "call", "event", "hostCancel"];

fn texts(case: &Json, key: &str) -> Vec<String> {
    case.get(key)
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .map(|frame| expand(frame.as_str().unwrap_or_else(|| panic!("{case}"))))
        .collect()
}

/// The channel a case is read by.
fn prepared(case: &Json) -> Channel {
    let mut channel = Channel::new(ApiLevel::CURRENT);
    for _ in 0..case.get("calls").and_then(Json::as_u64).unwrap_or(0) {
        assert!(channel.next_call_id().is_some());
    }
    for frame in texts(case, "before") {
        let read = channel.receive(frame.as_bytes());
        assert!(read.is_ok(), "{frame}: {read:?}");
    }
    channel
}

/// An error as the host writes it in its reply.
fn error_json(error: &ReplyError) -> Json {
    let reply = ToGuest::Reply {
        id: RequestId::new(1).unwrap_or_else(|| panic!("id 1")),
        outcome: Err(error.clone()),
    };
    let value: Json = serde_json::from_str(&reply.encode()).unwrap_or_else(|e| panic!("{e}"));
    value["error"].clone()
}

/// The longest frame recorded as it is; a longer one is recorded by its length and digest.
const RECORDED_BYTES: usize = 1_024;

/// The FNV-1a (32-bit) digest over UTF-16 code units the recorded results use for long texts.
fn fnv1a(text: &str) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for unit in text.encode_utf16() {
        hash ^= u32::from(unit);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("{hash:08x}")
}

/// A frame as written, or its length and digest when it is long.
fn written(encoded: String) -> Json {
    if encoded.len() <= RECORDED_BYTES {
        return json!({ "frame": encoded });
    }
    json!({ "frameBytes": encoded.len(), "frameFnv1a": fnv1a(&encoded) })
}

fn outcome(read: Result<Received, FrameProblem>) -> Json {
    match read {
        Ok(Received::Frame(frame)) => written(frame.frame().encode()),
        Ok(Received::Refused {
            id,
            held,
            error,
            problem,
        }) => {
            let mut refused = json!({ "id": id.get(), "error": error_json(&error) });
            if let Some(held) = held {
                refused["held"] = json!(held.get());
            }
            if let Some(problem) = problem {
                refused["problem"] = json!(problem.name());
            }
            json!({ "refused": refused })
        }
        Ok(Received::ReplyTooLarge { id }) => json!({ "replyTooLarge": { "id": id.get() } }),
        Err(problem) => json!({ "fatal": problem.name() }),
    }
}

#[test]
fn frame_cases_match() {
    let cases = Cases::load("frames");
    let mut results = Results::new("frames");
    let shared = |name: &str| expand(cases.shared(name).as_str().unwrap_or_default());
    for section in GUEST {
        for (id, case) in cases.section(section) {
            let frame = bytes(case, shared);
            let read = prepared(case).receive(&frame);
            if let Ok(Received::Frame(read)) = &read {
                let again = prepared(case).receive(read.frame().encode().as_bytes());
                match again {
                    Ok(Received::Frame(again)) => assert_eq!(again, *read, "{id}: round trip"),
                    other => panic!("{id}: round trip: {other:?}"),
                }
            }
            results.record(section, &id, outcome(read));
        }
    }
    for section in HOST {
        for (id, case) in cases.section(section) {
            let frame = bytes(case, shared);
            let result = match ToGuest::decode(&frame) {
                Ok(decoded) => {
                    let encoded = decoded.encode();
                    let again = ToGuest::decode(encoded.as_bytes())
                        .unwrap_or_else(|e| panic!("{id}: its encoding: {e:?}"));
                    assert_eq!(again.encode(), encoded, "{id}: round trip");
                    written(encoded)
                }
                Err(problem) => json!({ "fatal": problem.name() }),
            };
            results.record(section, &id, result);
        }
    }
    // Every frame of a sequence is given to the channel: after one that ends the instance, the
    // channel is dead and reads nothing more (`order`).
    for (id, case) in cases.section("sequence") {
        let mut channel = prepared(case);
        let mut outcomes = Vec::new();
        for frame in texts(case, "frames") {
            outcomes.push(outcome(channel.receive(frame.as_bytes())));
        }
        assert_eq!(channel.next_call_id().is_none(), channel.dead(), "{id}");
        results.record("sequence", &id, Json::Array(outcomes));
    }
    results.finish();
}
