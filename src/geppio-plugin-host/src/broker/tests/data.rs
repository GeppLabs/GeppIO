//! A plugin's own data across an uninstall (kept by default, removed when the person asks;
//! found only by the same plugin with the same installation id), and the store behind it: its
//! failures answer the plugin with the host's storage code, and the quota is checked against
//! what the store itself counts.

use std::collections::BTreeMap;

use geppio_plugin_api::protocol::{Failure, HostFailure, MethodCall, ReplyError};
use geppio_plugin_api::{Budget, Json};
use serde_json::json;

use super::host::{keep, kept, signed};
use super::*;
use crate::HostError;
use crate::identity::Installation;
use crate::{DataStore, StoreError, Usage};

#[test]
fn an_uninstall_keeps_the_data_unless_the_person_asks_and_only_the_same_plugin_finds_it() {
    let mut w = world(false);
    let mut other = Guest::start(&mut w.broker, w.other);
    keep(&mut other, &mut w.broker, "mine", json!("other's"));
    w.broker
        .uninstall(w.other, DataChoice::Keep, now())
        .unwrap();
    assert_eq!(w.broker.log(w.other).count(), 0, "the log goes");
    // Another plugin is never given the installation id.
    let fourth = manifest("acme.fourth", json!([]), json!([]), json!([]));
    assert_eq!(
        w.broker
            .install(installation("acme.fourth", 3), fourth, Vec::new(), now()),
        Err(HostError::Installed)
    );
    // The same plugin from another publisher, under another installation id, finds nothing.
    w.broker
        .install(signed(OTHER, 7), other_manifest(false), Vec::new(), now())
        .unwrap();
    let id = signed(OTHER, 7).id();
    let mut signed_other = Guest::start(&mut w.broker, id);
    assert_eq!(kept(&mut signed_other, &mut w.broker, "mine"), json!(null));
    w.broker.uninstall(id, DataChoice::Remove, now()).unwrap();
    // The same plugin with its installation id finds its data, and no grant.
    w.broker
        .install(
            installation(OTHER, 3),
            other_manifest(false),
            Vec::new(),
            now(),
        )
        .unwrap();
    let mut other = Guest::start(&mut w.broker, w.other);
    assert_eq!(kept(&mut other, &mut w.broker, "mine"), json!("other's"));
    assert_eq!(
        w.broker.grants().grants_of(&installation(OTHER, 3)).count(),
        0
    );
    // Removed, as the person asked: gone for good.
    w.broker
        .uninstall(w.other, DataChoice::Remove, now())
        .unwrap();
    w.broker
        .install(
            installation(OTHER, 3),
            other_manifest(false),
            Vec::new(),
            now(),
        )
        .unwrap();
    let mut other = Guest::start(&mut w.broker, w.other);
    assert_eq!(kept(&mut other, &mut w.broker, "mine"), json!(null));
}

/// A store that fails what it is told to fail, and reports what it holds as preloaded.
#[derive(Debug, Default)]
struct Scripted {
    values: BTreeMap<(Installation, String), Json>,
    usage: Option<Usage>,
    fail_reads: bool,
    fail_writes: bool,
    problems: Vec<StoreError>,
}

impl DataStore for Scripted {
    fn load(&mut self, _owner: &Installation) -> Result<(), StoreError> {
        Ok(())
    }

    fn value(&self, owner: &Installation, key: &str) -> Result<Option<Json>, StoreError> {
        if self.fail_reads {
            return Err(StoreError::Read);
        }
        Ok(self.values.get(&(owner.clone(), key.to_owned())).cloned())
    }

    fn put(&mut self, owner: &Installation, key: &str, value: Json) -> Result<(), StoreError> {
        if self.fail_writes {
            self.problems.push(StoreError::Write);
            return Err(StoreError::Write);
        }
        self.values.insert((owner.clone(), key.to_owned()), value);
        Ok(())
    }

    fn remove(&mut self, owner: &Installation, key: &str) -> Result<(), StoreError> {
        self.values.remove(&(owner.clone(), key.to_owned()));
        Ok(())
    }

    fn keys(&self, _owner: &Installation) -> Result<Vec<String>, StoreError> {
        Ok(Vec::new())
    }

    fn usage(&self, _owner: &Installation) -> Result<Usage, StoreError> {
        Ok(self.usage.unwrap_or_default())
    }

    fn forget(&mut self, _owner: &Installation) -> Result<(), StoreError> {
        Ok(())
    }

    fn flush(&mut self) -> Result<(), StoreError> {
        Ok(())
    }

    fn problems(&mut self) -> Vec<StoreError> {
        std::mem::take(&mut self.problems)
    }
}

fn with_store(store: Scripted) -> World<MemoryDisk> {
    World::with(
        Setup {
            data: Box::new(store),
            ..setup(Policy::open())
        },
        false,
    )
}

fn set(key: &str, value: serde_json::Value) -> MethodCall {
    MethodCall::StorageSet {
        key: skey(key),
        value: json(value),
    }
}

#[test]
fn a_store_that_fails_answers_the_plugin_with_the_host_code_never_null() {
    let storage = Err(ReplyError::Failed(Failure::Host(HostFailure::Storage)));
    let mut w = with_store(Scripted {
        fail_writes: true,
        ..Scripted::default()
    });
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let id = reader.request(&mut w.broker, set("k", json!(1)));
    assert_eq!(reader.reply(&mut w.broker, id), storage);
    assert_eq!(w.broker.data_problems(), vec![StoreError::Write]);

    let mut w = with_store(Scripted {
        fail_reads: true,
        ..Scripted::default()
    });
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let id = reader.request(&mut w.broker, MethodCall::StorageGet { key: skey("k") });
    assert_eq!(reader.reply(&mut w.broker, id), storage, "never null");
    let id = reader.request(&mut w.broker, set("k", json!(1)));
    assert_eq!(
        reader.reply(&mut w.broker, id),
        storage,
        "the quota cannot be checked"
    );
}

#[test]
fn the_quota_is_checked_against_what_the_store_counts() {
    let keys = usize::try_from(geppio_plugin_api::budget::DEFAULTS.storage_keys()).unwrap();
    let bytes = usize::try_from(geppio_plugin_api::budget::DEFAULTS.storage_bytes()).unwrap();
    // Preloaded at its keys: a new key is refused, nothing new counted by the host.
    let mut w = with_store(Scripted {
        usage: Some(Usage { keys, bytes: 0 }),
        ..Scripted::default()
    });
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let id = reader.request(&mut w.broker, set("k", json!(1)));
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::BudgetExceeded(Budget::Storage))
    );
    // Two bytes under its quota: the key `k` and the value `1` (a byte each) fill it
    // exactly; the value `12` is one byte past.
    let near = |value: serde_json::Value| {
        let mut w = with_store(Scripted {
            usage: Some(Usage {
                keys: 0,
                bytes: bytes - 2,
            }),
            ..Scripted::default()
        });
        let mut reader = Guest::start(&mut w.broker, w.reader);
        let id = reader.request(&mut w.broker, set("k", value));
        reader.reply(&mut w.broker, id)
    };
    assert!(near(json!(1)).is_ok(), "at the quota");
    assert_eq!(
        near(json!(12)),
        Err(ReplyError::BudgetExceeded(Budget::Storage)),
        "one byte past"
    );
}
