//! The broker, driven by scripted instances: each test plays the plugins' side by writing the
//! frames a plugin would send (encoded as the prelude does) and reading the frames the broker
//! hands them. Every time comes from the test.

mod acts;
mod allowed;
mod appended;
mod budgets;
mod calls;
mod caps;
mod chains;
mod data;
mod desk;
mod dispatch;
mod due;
mod due_runs;
mod due_saves;
mod due_surfaces;
mod events;
mod fair;
mod gestures;
mod given_up;
mod go_on;
mod host;
mod kept;
mod lab;
mod lifecycle;
mod only;
mod order;
mod owed;
mod pace;
mod programs;
mod projects;
mod pump;
mod restarts;
mod sequences;
mod slow_ends;
mod starting;
mod surfaces;
mod telling;
mod timers;
mod waiting;

use std::sync::Arc;
use std::time::Duration;

use geppio_fs::Disk;
pub(super) use geppio_fs::disk::memory::MemoryDisk;
use geppio_plugin_api::protocol::{
    CallId, HeldId, MethodCall, RequestId, StartReason, ToGuest, ToHost,
};
use geppio_plugin_api::{
    CallKind, EndpointKind, EndpointVersion, Json, Locale, Manifest, Name, StorageKey,
};
use serde_json::{Value, json};

use super::{Broker, DataChoice, Dispatched, Give, InstanceId, Setup};
use crate::authority::Policy;
use crate::fixtures::*;
use crate::grant::{GrantStore, Lifetime};
use crate::identity::InstallationId;
use crate::projects::ProjectViews;
use crate::time::{Monotonic, Now, Time};

/// The moment every test starts from: the two clocks far apart, so a test that reads the
/// wrong one fails.
pub(super) fn now() -> Now {
    Now {
        monotonic: Monotonic::from_millis(5_000_000),
        wall: Time::from_millis(1_765_000_000_000),
    }
}

pub(super) fn setup<D: Disk>(policy: Policy) -> Setup<D> {
    Setup {
        grants: GrantStore::new(),
        file: None,
        policy,
        projects: ProjectViews::default(),
        locale: Locale::En,
        save_bound: Duration::from_secs(30),
        data: Box::new(crate::MemoryStore::new()),
        numbers: Arc::default(),
        known: Vec::new(),
    }
}

pub(super) fn json(value: Value) -> Json {
    Json::from_host_value(value).unwrap()
}

pub(super) fn skey(text: &str) -> StorageKey {
    StorageKey::parse(text).unwrap()
}

/// `endpoints.call` of `name` (version 1) of the local plugin `provider`.
pub(super) fn call(provider: &str, kind: CallKind, name: &str, input: Value) -> MethodCall {
    MethodCall::EndpointsCall {
        provider: plugin(provider),
        kind,
        name: Name::parse_endpoint(name).unwrap(),
        version: EndpointVersion::new(1).unwrap(),
        input: json(input),
        timeout_ms: None,
    }
}

/// `endpoints.emit` of `name`, version 1.
pub(super) fn emit(name: &str, payload: Value) -> MethodCall {
    MethodCall::EndpointsEmit {
        name: Name::parse_endpoint(name).unwrap(),
        version: EndpointVersion::new(1).unwrap(),
        payload: json(payload),
    }
}

/// The plugin side of one instance.
pub(super) struct Guest {
    pub(super) id: InstanceId,
    next: u64,
}

impl Guest {
    /// Starts an instance of `installation`, takes its `init` and answers `started`.
    pub(super) fn start<D: Disk>(broker: &mut Broker<D>, installation: InstallationId) -> Guest {
        Guest::start_at(broker, installation, now())
    }

    /// The same at `at`.
    pub(super) fn start_at<D: Disk>(
        broker: &mut Broker<D>,
        installation: InstallationId,
        at: Now,
    ) -> Guest {
        let id = broker
            .activate(installation, StartReason::Demand, at)
            .unwrap();
        let guest = Guest { id, next: 0 };
        let init = guest.frames_at(broker, at);
        assert!(matches!(init.as_slice(), [ToGuest::Init(_)]), "{init:?}");
        assert_eq!(guest.send(broker, &ToHost::Started), Dispatched::Read);
        guest
    }

    /// Sends `frame` as the prelude writes it.
    pub(super) fn send<D: Disk>(&self, broker: &mut Broker<D>, frame: &ToHost) -> Dispatched {
        self.raw(broker, &frame.encode())
    }

    /// Sends the bytes of `text`.
    pub(super) fn raw<D: Disk>(&self, broker: &mut Broker<D>, text: &str) -> Dispatched {
        broker.dispatch(self.id, text.as_bytes(), now()).unwrap()
    }

    /// Sends a request with the next id, at `at`.
    pub(super) fn request_at<D: Disk>(
        &mut self,
        broker: &mut Broker<D>,
        call: MethodCall,
        at: Now,
    ) -> RequestId {
        self.sends(broker, None, call, at)
    }

    /// Sends a request with the next id at `at`, made in the delivery `held` if it waited.
    fn sends<D: Disk>(
        &mut self,
        broker: &mut Broker<D>,
        held: Option<HeldId>,
        call: MethodCall,
        at: Now,
    ) -> RequestId {
        self.next += 1;
        let id = RequestId::new(self.next).unwrap();
        let frame = ToHost::Request { id, held, call };
        broker
            .dispatch(self.id, frame.encode().as_bytes(), at)
            .unwrap();
        id
    }

    /// Says that requests of the delivery it handles wait, under the number `n`.
    pub(super) fn holds<D: Disk>(&self, broker: &mut Broker<D>, n: u64) {
        let frame = ToHost::Held(HeldId::new(n).unwrap());
        assert_eq!(self.send(broker, &frame), Dispatched::Read);
    }

    /// Sends a request that waited since the delivery it held under the number `n`.
    pub(super) fn request_held<D: Disk>(
        &mut self,
        broker: &mut Broker<D>,
        n: u64,
        call: MethodCall,
    ) -> RequestId {
        self.sends(broker, HeldId::new(n), call, now())
    }

    /// Sends a request with the next id.
    pub(super) fn request<D: Disk>(
        &mut self,
        broker: &mut Broker<D>,
        call: MethodCall,
    ) -> RequestId {
        self.request_at(broker, call, now())
    }

    /// The next frame waiting for the instance at `at`: what it sends from here on, until it takes
    /// another, it sends while handling this one.
    pub(super) fn next<D: Disk>(&self, broker: &mut Broker<D>, at: Now) -> Option<ToGuest> {
        let bytes = broker.next_frame(self.id, at)?;
        Some(ToGuest::decode(&bytes).unwrap())
    }

    /// Every frame waiting for the instance, each delivery's turn ended after it.
    pub(super) fn frames<D: Disk>(&self, broker: &mut Broker<D>) -> Vec<ToGuest> {
        self.frames_at(broker, now())
    }

    /// The same at `at`.
    pub(super) fn frames_at<D: Disk>(&self, broker: &mut Broker<D>, at: Now) -> Vec<ToGuest> {
        std::iter::from_fn(|| self.next(broker, at)).collect()
    }

    /// The one reply waiting, to `id`.
    pub(super) fn reply<D: Disk>(
        &self,
        broker: &mut Broker<D>,
        id: RequestId,
    ) -> Result<Json, geppio_plugin_api::ReplyError> {
        let frames = self.frames(broker);
        match frames.as_slice() {
            [ToGuest::Reply { id: got, outcome }] if *got == id => outcome.clone(),
            other => panic!("not one reply to {id:?}: {other:?}"),
        }
    }

    /// The one call waiting: its id and the frame.
    pub(super) fn call<D: Disk>(
        &self,
        broker: &mut Broker<D>,
    ) -> (CallId, geppio_plugin_api::protocol::Call) {
        let frames = self.frames(broker);
        match frames.as_slice() {
            [ToGuest::Call(call)] => (call.id, call.clone()),
            other => panic!("not one call: {other:?}"),
        }
    }

    /// Answers the call `id` with `value`.
    pub(super) fn answer<D: Disk>(
        &self,
        broker: &mut Broker<D>,
        id: CallId,
        value: Value,
    ) -> Dispatched {
        self.send(
            broker,
            &ToHost::Reply {
                id,
                outcome: Ok(json(value)),
            },
        )
    }
}

/// The plugin that calls the reader: it consumes `reader.list` and, when `put` is given,
/// the store's protected `store.put` with that purpose.
pub(super) fn other_manifest(put: bool) -> Manifest {
    let mut consumes = vec![consumption(
        READER,
        "service",
        "reader.list",
        1,
        "Shows what was read.",
    )];
    if put {
        consumes.push(consumption(
            STORE,
            "command",
            "store.put",
            1,
            "Saves its own notes.",
        ));
    }
    manifest(OTHER, json!([]), json!([]), Value::Array(consumes))
}

/// The usual three plugins installed: the store (2) the reader consumes (1), and another
/// plugin (3) that calls the reader.
pub(super) struct World<D: Disk> {
    pub(super) broker: Broker<D>,
    pub(super) reader: InstallationId,
    pub(super) store: InstallationId,
    pub(super) other: InstallationId,
}

impl<D: Disk> World<D> {
    pub(super) fn with(setup: Setup<D>, put: bool) -> World<D> {
        let mut broker = Broker::new(setup);
        let (reader, store, other) = (
            installation(READER, 1),
            installation(STORE, 2),
            installation(OTHER, 3),
        );
        broker
            .install(store.clone(), store_manifest(), Vec::new(), now())
            .unwrap();
        broker
            .install(reader.clone(), reader_manifest(), Vec::new(), now())
            .unwrap();
        broker
            .install(other.clone(), other_manifest(put), Vec::new(), now())
            .unwrap();
        World {
            broker,
            reader: reader.id(),
            store: store.id(),
            other: other.id(),
        }
    }

    /// Grants `holder` the edge to `name` (version 1) of `provider`, until revoked.
    pub(super) fn grant(
        &mut self,
        holder: InstallationId,
        provider: InstallationId,
        kind: EndpointKind,
        name: &str,
    ) {
        let give = Give::Edge {
            provider,
            key: crate::fixtures::key(kind, name, 1),
            lifetime: Lifetime::UntilRevoked,
        };
        self.broker.give(holder, give, now()).unwrap();
    }
}

pub(super) fn world(put: bool) -> World<MemoryDisk> {
    World::with(setup(Policy::open()), put)
}
