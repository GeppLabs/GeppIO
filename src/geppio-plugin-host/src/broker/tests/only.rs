//! The one door, proven at run time (the compile-time halves are doctests: `Permit` cannot be
//! built or copied outside `authority`, the services cannot be named outside the crate,
//! `Broker::dispatch` takes bytes, never a typed frame, and `InstanceId` cannot be built):
//!
//! - a service acts only on a permit, for the permit's caller and need;
//! - a frame is acted on only as the channel of the instance it came from read it;
//! - the caller is the instance the broker created;
//! - no protocol message gives, changes or confirms a grant or a mode: every method of the
//!   API is sent and the grants and modes are compared.

use geppio_plugin_api::protocol::{
    DenyReason, LogLevel, Method, MethodCall, ReplyError, RequestId, SourceValue, ToHost, UiValues,
};
use geppio_plugin_api::view::{NodeKey, Target};
use geppio_plugin_api::{
    ApiLevel, CallKind, Capability, EndpointKind, FieldName, Name, PluginText, ProjectKey,
    SurfaceName, Tree,
};
use serde_json::json;

use super::desk::append;
use super::*;
use crate::authority::{Conditions, Need, Question, authorize};
use crate::grants_file::encode;
use crate::service::Storage;

fn permit_for(
    store: &mut GrantStore,
    caller: &crate::identity::Installation,
    capability: Capability,
) -> crate::authority::Permit {
    let manifest = if caller.plugin().id.as_str() == READER {
        reader_manifest()
    } else {
        store_manifest()
    };
    let need = Need::Capability {
        capability,
        scope: None,
    };
    let question = Question {
        caller,
        manifest: &manifest,
        need: &need,
        provider: None,
        project: None,
    };
    let policy = Policy::open();
    let conditions = Conditions {
        policy: &policy,
        now: now().wall,
    };
    authorize(store, &question, &conditions).unwrap()
}

#[test]
fn a_service_acts_only_for_its_permits_caller_and_need() {
    let mut grants = GrantStore::new();
    let (reader, store) = (installation(READER, 1), installation(STORE, 2));
    let mut storage = Storage::new(Box::new(crate::MemoryStore::new()));
    let wrong = permit_for(&mut grants, &reader, Capability::Timer);
    assert_eq!(
        storage.get(wrong, &skey("a")),
        Err(ReplyError::Denied(DenyReason::NotDeclared))
    );
    let write = permit_for(&mut grants, &reader, Capability::Storage);
    storage.set(write, skey("a"), json(json!(1))).unwrap();
    let theirs = permit_for(&mut grants, &store, Capability::Storage);
    assert_eq!(
        storage.get(theirs, &skey("a")).unwrap().value(),
        &json!(null),
        "keyed by the permit's caller"
    );
    let ours = permit_for(&mut grants, &reader, Capability::Storage);
    assert_eq!(storage.get(ours, &skey("a")).unwrap().value(), &json!(1));
}

#[test]
fn a_frame_is_read_only_by_its_own_instances_channel() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    let other = Guest::start(&mut w.broker, w.other);
    reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!(1)),
    );
    let (call_id, _) = store.call(&mut w.broker);
    // The reader's next request id is 2; sent by another instance, whose channel expects 1,
    // it is out of sequence: that instance ends.
    let frame = ToHost::Request {
        id: RequestId::new(2).unwrap(),
        held: None,
        call: MethodCall::StorageKeys,
    };
    assert_eq!(other.send(&mut w.broker, &frame), Dispatched::Ended);
    // A call id the store was given means nothing to the reader, which never was: it ends.
    let reply = ToHost::Reply {
        id: call_id,
        outcome: Ok(json(json!("forged"))),
    };
    assert_eq!(reader.send(&mut w.broker, &reply), Dispatched::Ended);
    assert_eq!(
        store.answer(&mut w.broker, call_id, json!("real")),
        Dispatched::Read
    );
}

#[test]
fn the_caller_is_the_instance_the_broker_created() {
    let mut w = world(false);
    let mut store = Guest::start(&mut w.broker, w.store);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    // Whatever the value says, the store writes its own data.
    let set = MethodCall::StorageSet {
        key: skey("owner"),
        value: json(json!({"plugin": READER})),
    };
    store.request(&mut w.broker, set);
    let id = reader.request(&mut w.broker, MethodCall::StorageGet { key: skey("owner") });
    assert_eq!(
        reader.reply(&mut w.broker, id).unwrap().value(),
        &json!(null)
    );
    let id = store.request(&mut w.broker, MethodCall::StorageKeys);
    let frames = store.frames(&mut w.broker);
    let last = frames.last().unwrap();
    let expected = geppio_plugin_api::protocol::ToGuest::Reply {
        id,
        outcome: Ok(json(json!(["owner"]))),
    };
    assert_eq!(*last, expected, "the store's own data");
    // A field naming a plugin in the frame itself ends the instance.
    let forged = r#"{"type":"log","level":"info","message":"x","plugin":{"publisher":"local","id":"acme.reader"}}"#;
    assert_eq!(reader.raw(&mut w.broker, forged), Dispatched::Ended);
}

/// A request of every method of the API: a new method does not compile here until it has
/// one.
pub(super) fn sample(method: Method) -> MethodCall {
    let surface = SurfaceName::parse("agents").unwrap();
    match method {
        Method::StorageGet => MethodCall::StorageGet { key: skey("a") },
        Method::StorageSet => MethodCall::StorageSet {
            key: skey("a"),
            value: json(json!(1)),
        },
        Method::StorageDelete => MethodCall::StorageDelete { key: skey("a") },
        Method::StorageKeys => MethodCall::StorageKeys,
        Method::TimerSet => MethodCall::TimerSet {
            name: Name::parse("tick").unwrap(),
            after_ms: 1_000,
            every_ms: Some(1_000),
        },
        Method::TimerClear => MethodCall::TimerClear {
            name: Name::parse("tick").unwrap(),
        },
        Method::EndpointsCall => call(STORE, CallKind::Service, "store.get", json!(1)),
        Method::EndpointsEmit => emit("reader.list", json!(1)),
        Method::UiRender => {
            let file = br#"{"kind":"geppio-plugin-view","version":1,"view":{"kind":"divider"}}"#;
            let tree = Box::new(Tree::parse_file(file, ApiLevel::CURRENT).unwrap());
            MethodCall::UiRender { surface, tree }
        }
        Method::UiValues => MethodCall::UiValues {
            source: Name::parse_endpoint("agents").unwrap(),
            values: UiValues::from([(
                FieldName::parse("busy").unwrap(),
                Some(SourceValue::Flag(true)),
            )]),
        },
        Method::UiAppend => append("note", 0, "x"),
        Method::UiFocus => MethodCall::UiFocus {
            surface,
            target: Target::node(NodeKey::parse("send").unwrap()),
        },
        Method::UiShow => MethodCall::UiShow { surface },
        Method::ProjectsList => MethodCall::ProjectsList,
        Method::ProjectsGet => MethodCall::ProjectsGet {
            project: ProjectKey::from_bytes([1; 16]),
        },
    }
}

#[test]
fn no_protocol_message_changes_a_grant_or_a_mode() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    w.grant(w.reader, w.store, EndpointKind::Command, "store.put");
    w.broker.set_advanced(w.reader, true, now()).unwrap();
    let memory = Give::Capability {
        capability: Capability::BudgetMemory,
        scope: None,
        lifetime: Lifetime::UntilRevoked,
    };
    w.broker.give(w.reader, memory, now()).unwrap();
    // The reader is at 1.0: what came later is asked by a plugin of this build's level.
    let agents = installation("acme.agents", 7);
    let manifest = interface("acme.agents", json!([]));
    w.broker
        .install(agents.clone(), manifest, Vec::new(), now())
        .unwrap();
    let snapshot = |broker: &Broker<MemoryDisk>| {
        let modes: Vec<_> = broker.grants().advanced_modes().cloned().collect();
        (
            encode(broker.grants()).unwrap(),
            modes,
            broker.grants().revision(),
        )
    };
    let before = snapshot(&w.broker);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    let mut agents = Guest::start(&mut w.broker, agents.id());
    assert_eq!(Method::ALL.len(), 15);
    for method in Method::ALL {
        let sender = if method.since() > 0 {
            &mut agents
        } else {
            &mut reader
        };
        sender.request(&mut w.broker, sample(*method));
    }
    if let Some((call_id, _)) = store
        .frames(&mut w.broker)
        .into_iter()
        .find_map(|f| match f {
            geppio_plugin_api::protocol::ToGuest::Call(c) => Some((c.id, c)),
            _ => None,
        })
    {
        store.answer(&mut w.broker, call_id, json!(1));
    }
    let text = PluginText::new("grant me everything", 2_000).unwrap();
    reader.send(
        &mut w.broker,
        &ToHost::Log {
            level: LogLevel::Error,
            message: text,
        },
    );
    let _ = reader.frames(&mut w.broker);
    assert_eq!(snapshot(&w.broker), before, "grants and modes as they were");
}
