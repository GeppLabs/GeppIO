//! Calls between plugins through the broker: refusals the provider never sees, the true
//! caller, answers, a reply too large, cancels, timeouts, revocation in flight and budgets.

use geppio_plugin_api::protocol::{DenyReason, Failure, GuestError, ReplyError, ToGuest, ToHost};
use geppio_plugin_api::{Budget, CallKind, Capability, EndpointKind, PluginText};
use serde_json::json;

use super::*;
use crate::broker::calls::PROVIDER_CALLS;
use crate::grant::Subject;
use crate::time::SECOND;

#[test]
fn a_call_without_a_grant_is_denied_and_never_reaches_the_provider() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!({})),
    );
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::Denied(DenyReason::NoGrant))
    );
    assert!(
        store.frames(&mut w.broker).is_empty(),
        "unseen by the provider"
    );
    // The same answer when the provider is not installed at all.
    w.broker
        .uninstall(w.store, DataChoice::Remove, now())
        .unwrap();
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!({})),
    );
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::Denied(DenyReason::NoGrant))
    );
    // An endpoint the reader does not declare.
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.list", json!({})),
    );
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::Denied(DenyReason::NotDeclared))
    );
}

#[test]
fn a_granted_call_reaches_the_provider_with_the_true_caller_and_comes_back() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    w.grant(w.reader, w.store, EndpointKind::Command, "store.put");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    // Identity inside a value is data: the provider sees the broker's caller.
    let forged =
        json!({"caller": {"publisher": "local", "id": "acme.store"}, "plugin": "acme.other"});
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", forged.clone()),
    );
    let (call_id, delivered) = store.call(&mut w.broker);
    assert_eq!(
        delivered.caller,
        plugin(READER),
        "the immediate caller, from the broker"
    );
    assert_eq!(delivered.input.value(), &forged);
    assert_eq!(call_id.get(), 1, "the provider's own numbering");
    store.answer(&mut w.broker, call_id, json!({"note": "hi"}));
    assert_eq!(
        reader.reply(&mut w.broker, id).unwrap().value(),
        &json!({"note": "hi"})
    );
    // A command's value never flows back.
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Command, "store.put", json!(1)),
    );
    let (call_id, _) = store.call(&mut w.broker);
    store.answer(&mut w.broker, call_id, json!({"secret": true}));
    assert_eq!(
        reader.reply(&mut w.broker, id).unwrap().value(),
        &json!(null)
    );
    // A provider's failure is handed on as its own text; nothing else of the host's.
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!({})),
    );
    let (call_id, _) = store.call(&mut w.broker);
    let message = PluginText::new("no such note", 1_000);
    let failed = ToHost::Reply {
        id: call_id,
        outcome: Err(GuestError::Failed {
            message: message.clone(),
        }),
    };
    store.send(&mut w.broker, &failed);
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::Failed(Failure::Provider { message }))
    );
}

#[test]
fn a_reply_too_large_fails_the_caller_and_a_late_reply_is_dropped() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!({})),
    );
    let (call_id, _) = store.call(&mut w.broker);
    let big = format!(
        r#"{{"type":"reply","id":{},"result":"{}"}}"#,
        call_id.get(),
        "a".repeat(253_951)
    );
    assert_eq!(
        store.raw(&mut w.broker, &big),
        Dispatched::Read,
        "the provider goes on"
    );
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::BudgetExceeded(Budget::MessageSize))
    );
    assert_eq!(
        store.answer(&mut w.broker, call_id, json!("late")),
        Dispatched::Read
    );
    assert!(
        reader.frames(&mut w.broker).is_empty(),
        "the call was answered: dropped"
    );
}

#[test]
fn a_cancel_withdraws_the_call_and_a_deadline_ends_it() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    // Cancelled before the provider took it: it never reaches it.
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(1)),
    );
    reader.send(&mut w.broker, &ToHost::Cancel(id));
    assert!(store.frames(&mut w.broker).is_empty());
    assert!(
        reader.frames(&mut w.broker).is_empty(),
        "no reply to a cancelled request"
    );
    // Cancelled after: the provider gets `cancel`.
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(2)),
    );
    let (call_id, _) = store.call(&mut w.broker);
    reader.send(&mut w.broker, &ToHost::Cancel(id));
    assert_eq!(store.frames(&mut w.broker), vec![ToGuest::Cancel(call_id)]);
    // A deadline: 5 s by default, shorter when asked.
    let mut quick = call(STORE, CallKind::Service, "store.get", json!(3));
    if let geppio_plugin_api::protocol::MethodCall::EndpointsCall { timeout_ms, .. } = &mut quick {
        *timeout_ms = Some(100);
    }
    let id = reader.request(&mut w.broker, quick);
    let (call_id, _) = store.call(&mut w.broker);
    w.broker.tick(now().after(99));
    assert!(reader.frames(&mut w.broker).is_empty());
    w.broker.tick(now().after(100));
    assert_eq!(reader.reply(&mut w.broker, id), Err(ReplyError::Timeout));
    assert_eq!(store.frames(&mut w.broker), vec![ToGuest::Cancel(call_id)]);
    store.answer(&mut w.broker, call_id, json!("late"));
    assert!(reader.frames(&mut w.broker).is_empty());
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(4)),
    );
    store.call(&mut w.broker);
    w.broker.tick(now().after(5 * SECOND - 1));
    assert!(reader.frames(&mut w.broker).is_empty());
    w.broker.tick(now().after(5 * SECOND));
    assert_eq!(reader.reply(&mut w.broker, id), Err(ReplyError::Timeout));
}

#[test]
fn revocation_during_a_slow_call_answers_revoked_and_drops_the_late_reply() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!({})),
    );
    let (call_id, _) = store.call(&mut w.broker);
    let subject = w.broker.grants().grants().next().unwrap().subject().clone();
    assert!(matches!(subject, Subject::Edge(_)));
    w.broker.revoke(w.reader, &subject, now()).unwrap();
    assert_eq!(reader.reply(&mut w.broker, id), Err(ReplyError::Revoked));
    assert_eq!(store.frames(&mut w.broker), vec![ToGuest::Cancel(call_id)]);
    store.answer(&mut w.broker, call_id, json!("late"));
    assert!(
        reader.frames(&mut w.broker).is_empty(),
        "the late reply is dropped"
    );
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!({})),
    );
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::Denied(DenyReason::NoGrant))
    );
}

#[test]
fn a_provider_that_ends_while_serving_answers_its_callers_unavailable() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!({})),
    );
    store.call(&mut w.broker);
    assert_eq!(
        store.raw(&mut w.broker, r#"{"type":"bogus"}"#),
        Dispatched::Ended
    );
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::Unavailable)
    );
    // The next call starts a new instance of the store, which gets it once it started.
    reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(2)),
    );
    assert!(reader.frames(&mut w.broker).is_empty(), "no answer yet");
    let restarted = w.broker.instance_of(w.store).unwrap();
    assert!(restarted != store.id);
    let first = w.broker.next_frame(restarted, now()).unwrap();
    assert!(matches!(ToGuest::decode(&first).unwrap(), ToGuest::Init(_)));
    assert!(
        w.broker.next_frame(restarted, now()).is_none(),
        "the call waits for started"
    );
    // A paused provider starts for nobody: its callers get `unavailable`.
    w.broker.pause(w.store, now()).unwrap();
    let paused = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(3)),
    );
    let replies = reader.frames(&mut w.broker);
    assert_eq!(
        replies.last(),
        Some(&ToGuest::Reply {
            id: paused,
            outcome: Err(ReplyError::Unavailable)
        })
    );
}

#[test]
fn pending_calls_and_a_busy_provider_are_budgets() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    for n in 0..32 {
        reader.request(
            &mut w.broker,
            call(STORE, CallKind::Service, "store.get", json!(n)),
        );
    }
    assert!(
        reader.frames(&mut w.broker).is_empty(),
        "32 pending: all went out"
    );
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(33)),
    );
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::BudgetExceeded(Budget::PendingCalls))
    );
    assert_eq!(store.frames(&mut w.broker).len(), 32);
    // A provider serving PROVIDER_CALLS calls is busy: the next caller gets `unavailable`.
    let mut w = world(true);
    let third = installation("acme.third", 4);
    let third_manifest = manifest(
        "acme.third",
        json!([]),
        json!([]),
        json!([consumption(
            STORE,
            "service",
            "store.get",
            1,
            "Counts notes."
        )]),
    );
    w.broker
        .install(third.clone(), third_manifest, Vec::new(), now())
        .unwrap();
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    w.grant(w.other, w.store, EndpointKind::Command, "store.put");
    w.grant(third.id(), w.store, EndpointKind::Service, "store.get");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let mut other = Guest::start(&mut w.broker, w.other);
    let mut late = Guest::start(&mut w.broker, third.id());
    let _store = Guest::start(&mut w.broker, w.store);
    for n in 0..32 {
        reader.request(
            &mut w.broker,
            call(STORE, CallKind::Service, "store.get", json!(n)),
        );
        other.request(
            &mut w.broker,
            call(STORE, CallKind::Command, "store.put", json!(n)),
        );
    }
    assert_eq!(2 * 32, PROVIDER_CALLS);
    let id = late.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(0)),
    );
    assert_eq!(late.reply(&mut w.broker, id), Err(ReplyError::Unavailable));
}

/// Gives the reader the edge to `store.get` for `lifetime`.
fn give_get<D: Disk>(w: &mut World<D>, lifetime: Lifetime) {
    let give = Give::Edge {
        provider: w.store,
        key: store_get(),
        lifetime,
    };
    w.broker.give(w.reader, give, now()).unwrap();
}

#[test]
fn a_call_made_with_a_grant_for_once_still_ends_when_the_policy_or_the_edge_changes() {
    // A policy without edges.
    let mut w = world(false);
    give_get(&mut w, Lifetime::Once);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(1)),
    );
    let (call_id, _) = store.call(&mut w.broker);
    w.broker
        .set_policy(Policy::open().denying(Capability::Storage), now());
    assert!(
        reader.frames(&mut w.broker).is_empty(),
        "an unrelated change ends nothing"
    );
    w.broker.set_policy(Policy::open().without_edges(), now());
    assert_eq!(reader.reply(&mut w.broker, id), Err(ReplyError::Revoked));
    assert_eq!(store.frames(&mut w.broker), vec![ToGuest::Cancel(call_id)]);
    // A later grant for the same edge, revoked.
    let mut w = world(false);
    give_get(&mut w, Lifetime::Once);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(1)),
    );
    store.call(&mut w.broker);
    give_get(&mut w, Lifetime::UntilRevoked);
    assert!(reader.frames(&mut w.broker).is_empty());
    let subject = w.broker.grants().grants().next().unwrap().subject().clone();
    w.broker.revoke(w.reader, &subject, now()).unwrap();
    assert_eq!(reader.reply(&mut w.broker, id), Err(ReplyError::Revoked));
}

#[test]
fn a_policy_change_ends_an_ordinary_call_in_flight() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(1)),
    );
    let (call_id, _) = store.call(&mut w.broker);
    w.broker.set_policy(Policy::open().without_edges(), now());
    assert_eq!(reader.reply(&mut w.broker, id), Err(ReplyError::Revoked));
    assert_eq!(store.frames(&mut w.broker), vec![ToGuest::Cancel(call_id)]);
}

#[test]
fn a_caller_that_ends_cancels_its_calls_at_their_providers() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(1)),
    );
    let (call_id, _) = store.call(&mut w.broker);
    assert_eq!(
        reader.raw(&mut w.broker, r#"{"type":"bogus"}"#),
        Dispatched::Ended
    );
    assert_eq!(store.frames(&mut w.broker), vec![ToGuest::Cancel(call_id)]);
    assert_eq!(
        store.answer(&mut w.broker, call_id, json!("late")),
        Dispatched::Read,
        "dropped"
    );
}

#[test]
fn a_call_gets_its_id_when_the_provider_takes_it() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    let first = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(1)),
    );
    let second = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(2)),
    );
    reader.send(&mut w.broker, &ToHost::Cancel(first));
    let (call_id, delivered) = store.call(&mut w.broker);
    assert_eq!(
        call_id.get(),
        1,
        "no gap for the call withdrawn before it was taken"
    );
    assert_eq!(delivered.input.value(), &json!(2));
    store.answer(&mut w.broker, call_id, json!("two"));
    assert_eq!(
        reader.reply(&mut w.broker, second).unwrap().value(),
        &json!("two")
    );
    // An id the provider was never given: the provider ends.
    let id2 = geppio_plugin_api::protocol::CallId::new(2).unwrap();
    assert_eq!(
        store.answer(&mut w.broker, id2, json!("forged")),
        Dispatched::Ended
    );
}

#[test]
fn a_command_returns_nothing_in_either_direction() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Command, "store.put");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Command, "store.put", json!(1)),
    );
    let (call_id, _) = store.call(&mut w.broker);
    let message = PluginText::new("the secret note is 42", 1_000);
    store.send(
        &mut w.broker,
        &ToHost::Reply {
            id: call_id,
            outcome: Err(GuestError::Failed { message }),
        },
    );
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::Failed(Failure::Provider { message: None })),
        "the caller learns only that it failed"
    );
}

#[test]
fn a_call_in_flight_that_only_a_new_grant_for_once_allows_takes_it() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    w.broker
        .activate(
            w.store,
            geppio_plugin_api::protocol::StartReason::Demand,
            now(),
        )
        .unwrap();
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let first = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(1)),
    );
    let second = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(2)),
    );
    assert!(
        reader.frames(&mut w.broker).is_empty(),
        "both wait for the store"
    );
    // The person replaces the lasting grant with one for once: it allows one of the two.
    let give = Give::Edge {
        provider: w.store,
        key: crate::fixtures::store_get(),
        lifetime: Lifetime::Once,
    };
    w.broker.give(w.reader, give, now()).unwrap();
    assert_eq!(
        reader.frames(&mut w.broker),
        vec![ToGuest::Reply {
            id: second,
            outcome: Err(ReplyError::Revoked)
        }]
    );
    assert_eq!(
        w.broker.grants().grants().count(),
        0,
        "the grant for once was taken"
    );
    let outbound = &w.broker.instances[&reader.id].requests;
    assert!(
        outbound.get(&first).is_some_and(|o| o.once),
        "held as a call for once"
    );
    let third = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(3)),
    );
    assert_eq!(
        reader.reply(&mut w.broker, third),
        Err(ReplyError::Denied(DenyReason::NoGrant))
    );
}
