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
use crate::plugin_host::PluginHost;
use crate::testing::{ManualClock, MemoryRuntime};
use crate::{DataStore, StoreError, StoreProblem, Usage};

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

/// What a [`Scripted`] store with a clock takes to keep a value.
const PUT_MS: u64 = 150;

/// A store that fails what it is told to fail, takes [`PUT_MS`] on a clock for each value it
/// keeps, and reports what it holds as preloaded.
#[derive(Debug, Default)]
struct Scripted {
    values: BTreeMap<(Installation, String), Json>,
    clock: Option<ManualClock>,
    usage: Option<Usage>,
    fail_reads: bool,
    fail_writes: bool,
    problems: Vec<StoreProblem>,
}

impl DataStore for Scripted {
    fn load(
        &mut self,
        _owner: &Installation,
        _now: crate::time::Monotonic,
    ) -> Result<(), StoreError> {
        Ok(())
    }

    fn value(&self, owner: &Installation, key: &str) -> Result<Option<Json>, StoreError> {
        if self.fail_reads {
            return Err(StoreError::Read);
        }
        Ok(self.values.get(&(owner.clone(), key.to_owned())).cloned())
    }

    fn put(&mut self, owner: &Installation, key: &str, value: Json) -> Result<(), StoreError> {
        if let Some(clock) = &self.clock {
            clock.pass(PUT_MS, PUT_MS);
        }
        if self.fail_writes {
            self.problems.push(StoreProblem {
                installation: owner.id(),
                error: StoreError::Write,
            });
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

    fn flush(&mut self, _now: crate::time::Monotonic) {}

    fn next_due(&self, _now: crate::time::Monotonic) -> Option<crate::time::Monotonic> {
        None
    }

    fn flush_all(&mut self) {}

    fn problems(&mut self) -> Vec<StoreProblem> {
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

/// What the host takes to act on a turn's frames is the installation's that sent them: a turn
/// that computes nothing uses the whole time share when acting on it takes that long, and its
/// deliveries then wait. It is no part of its delivery's budget (2,000 ms), which it passes many
/// times over here, so it is never a failure. A turn whose last frame ends the instance costs the
/// same: the next one starts with it.
#[test]
fn reading_a_plugins_frames_costs_its_share() {
    let share_ms = geppio_plugin_api::budget::DEFAULTS.share_ms();
    for ends in [false, true] {
        let clock = ManualClock::new(now());
        let w = with_store(Scripted {
            clock: Some(clock.clone()),
            ..Scripted::default()
        });
        let reader = w.reader;
        let mut host = PluginHost::new(w.broker, MemoryRuntime::new(), clock.boxed());
        host.runtime().script(READER, move || {
            super::lab::on_start(
                move |guest| {
                    for n in 0..share_ms / PUT_MS {
                        guest.request(super::lab::keep(&format!("k{n}"), json!(n)));
                    }
                    if ends {
                        guest.raw("{}");
                    }
                },
                |_, _| {},
            )
        });
        let demand = StartReason::Demand;
        let id = host.broker_mut().activate(reader, demand, now()).unwrap();
        host.pump(60_000);
        let after = clock.now();
        assert_eq!(after, now().after(share_ms), "the store took that long");
        assert_eq!(host.broker().computed_us(reader, after), share_ms * 1_000);
        let runs = (!ends).then_some(id);
        assert_eq!(host.broker().instance_of(reader), runs);
        let next = host.broker_mut().activate(reader, demand, after).unwrap();
        assert!(host.broker().throttled(next, after), "it ended: {ends}");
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
    assert_eq!(
        w.broker.data_problems(),
        vec![StoreProblem {
            installation: w.reader,
            error: StoreError::Write
        }]
    );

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

/// The data folder of these tests, on the in-memory disk.
const DATA: &str = r"C:\Temp\geppio-test-data";

fn data_disk() -> MemoryDisk {
    let disk = MemoryDisk::new();
    disk.add_folders(DATA).unwrap();
    disk.add_folders(r"C:\Users\x\AppData\Roaming").unwrap();
    disk
}

/// The usual plugins, their own data kept on `disk` (written at once, no writer).
fn on_disk(disk: &MemoryDisk) -> World<MemoryDisk> {
    let location = geppio_fs::profile::locate::test(
        disk,
        DATA,
        std::path::Path::new(r"C:\Temp"),
        Some(r"C:\Users\x\AppData\Roaming"),
    )
    .unwrap();
    let profile = geppio_fs::Profile::unbound(disk.clone(), location).unwrap();
    with_data(crate::DataFiles::new(profile, None))
}

fn with_data(store: crate::DataFiles<MemoryDisk>) -> World<MemoryDisk> {
    World::with(
        Setup {
            data: Box::new(store),
            ..setup(Policy::open())
        },
        false,
    )
}

/// The files in the plugin data folder.
fn data_files(disk: &MemoryDisk) -> Vec<String> {
    disk.names(&format!(r"{DATA}\plugin-data"))
}

#[test]
fn data_on_disk_is_kept_or_removed_as_the_person_chose_and_found_only_by_its_installation() {
    let disk = data_disk();
    let mut w = on_disk(&disk);
    let mut other = Guest::start(&mut w.broker, w.other);
    keep(&mut other, &mut w.broker, "mine", json!("other's"));
    w.broker.tick(now());
    assert_eq!(data_files(&disk).len(), 1);
    w.broker
        .uninstall(w.other, DataChoice::Keep, now())
        .unwrap();
    assert_eq!(data_files(&disk).len(), 1, "kept");

    // A new host over the same disk: the same plugin with its installation id finds it;
    // another publisher never does.
    let mut w = on_disk(&disk);
    let mut other = Guest::start(&mut w.broker, w.other);
    assert_eq!(kept(&mut other, &mut w.broker, "mine"), json!("other's"));
    w.broker
        .install(signed(OTHER, 7), other_manifest(false), Vec::new(), now())
        .unwrap();
    let mut signed_other = Guest::start(&mut w.broker, signed(OTHER, 7).id());
    assert_eq!(kept(&mut signed_other, &mut w.broker, "mine"), json!(null));
    w.broker
        .uninstall(w.other, DataChoice::Remove, now())
        .unwrap();
    assert!(data_files(&disk).is_empty(), "removed, as the person asked");

    let mut w = on_disk(&disk);
    let mut other = Guest::start(&mut w.broker, w.other);
    assert_eq!(
        kept(&mut other, &mut w.broker, "mine"),
        json!(null),
        "gone for good"
    );
}

#[test]
fn a_data_file_this_build_cannot_read_answers_failed_and_the_plugin_goes_on() {
    let disk = data_disk();
    let mut w = on_disk(&disk);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    keep(&mut reader, &mut w.broker, "n", json!(1));
    w.broker.tick(now());
    let name = data_files(&disk).pop().unwrap();
    let path = format!(r"{DATA}\plugin-data\{name}");
    let later = String::from_utf8(disk.file(&path).unwrap())
        .unwrap()
        .replace(r#""version":1"#, r#""version":2"#);
    disk.write_file(&path, later.as_bytes()).unwrap();

    let mut w = on_disk(&disk);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let id = reader.request(&mut w.broker, MethodCall::StorageGet { key: skey("n") });
    let storage = Err(ReplyError::Failed(Failure::Host(HostFailure::Storage)));
    assert_eq!(reader.reply(&mut w.broker, id), storage);
    let id = reader.request(&mut w.broker, set("n", json!(2)));
    assert_eq!(reader.reply(&mut w.broker, id), storage);
    assert!(w.broker.is_live(reader.id), "not a failure");
    assert_eq!(
        w.broker.data_problems(),
        vec![StoreProblem {
            installation: w.reader,
            error: StoreError::Unreadable(crate::DataFault::Version)
        }]
    );
    w.broker.tick(now());
    assert_eq!(
        disk.file(&path).unwrap(),
        later.as_bytes(),
        "never written over"
    );
}

#[test]
fn an_update_to_another_publisher_leaves_the_earlier_data_where_it_is() {
    let disk = data_disk();
    let mut w = on_disk(&disk);
    let mut other = Guest::start(&mut w.broker, w.other);
    keep(&mut other, &mut w.broker, "mine", json!("other's"));
    w.broker.tick(now());
    let files = data_files(&disk);
    assert_eq!(files.len(), 1);
    let path = format!(r"{DATA}\plugin-data\{}", files[0]);
    let bytes = disk.file(&path).unwrap();
    // The same installation id, now another publisher's plugin: it finds nothing, and the
    // earlier data stays on disk, untouched, for the person to remove.
    let after = crate::identity::Installation::new(signed(OTHER, 3).plugin().clone(), w.other);
    w.broker
        .update(w.other, after, other_manifest(false), Vec::new(), now())
        .unwrap();
    let mut other = Guest::start(&mut w.broker, w.other);
    assert_eq!(kept(&mut other, &mut w.broker, "mine"), json!(null));
    w.broker.tick(now().after(60_000));
    assert_eq!(disk.file(&path).unwrap(), bytes);
}
