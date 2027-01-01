//! The host's side: the policy when grants and modes are given, saves waited for or queued,
//! the grants file's problems, a forged grant on disk, uninstalling and updating.

use std::path::Path;
use std::time::Duration;

use geppio_fs::disk::memory::{MemoryDisk, Step};
use geppio_fs::{Profile, Writer};
use geppio_plugin_api::protocol::{DenyReason, ReplyError};
use geppio_plugin_api::{CallKind, Capability, EndpointKind};
use serde_json::{Value, json};

use super::*;
use crate::broker::{EndCause, RETRY_FIRST_MS, RETRY_MAX_MS, Saved};
use crate::error::HostError;
use crate::grants_file::{FileProblem, GrantsFile, Reported, decode, encode};

const APP_DATA: &str = r"C:\Users\x\AppData\Roaming";

fn folder(tag: &str) -> String {
    format!(r"C:\Temp\geppio-test-{tag}")
}

pub(super) fn path(tag: &str) -> String {
    format!(r"{}\plugin-grants.json", folder(tag))
}

/// A disk with a data folder, its writer and its grants file, holding `bytes` if given.
pub(super) fn on_disk(
    tag: &str,
    bytes: Option<&[u8]>,
) -> (MemoryDisk, Writer<MemoryDisk>, GrantsFile<MemoryDisk>) {
    let (disk, writer, profile) = data_folder(tag, bytes);
    let file = GrantsFile::new(profile, Some(writer.clone()));
    (disk, writer, file)
}

/// A disk with a data folder and its writer, its grants file holding `bytes` if given.
pub(super) fn data_folder(
    tag: &str,
    bytes: Option<&[u8]>,
) -> (MemoryDisk, Writer<MemoryDisk>, Profile<MemoryDisk>) {
    let disk = MemoryDisk::new();
    disk.add_folders(&folder(tag)).unwrap();
    disk.add_folders(APP_DATA).unwrap();
    if let Some(bytes) = bytes {
        disk.add_file(&path(tag), bytes).unwrap();
    }
    let location = geppio_fs::profile::locate::test(
        &disk,
        &folder(tag),
        Path::new(r"C:\Temp"),
        Some(APP_DATA),
    )
    .unwrap();
    let profile = Profile::new(disk.clone(), location).unwrap();
    let (writer, _failures) = Writer::start(profile.clone()).unwrap();
    (disk, writer, profile)
}

pub(super) fn installed() -> Vec<crate::identity::Installation> {
    vec![
        installation(READER, 1),
        installation(STORE, 2),
        installation(OTHER, 3),
    ]
}

pub(super) fn edges_on_disk(disk: &MemoryDisk, tag: &str) -> usize {
    let bytes = disk.file(&path(tag)).unwrap();
    let store = decode(&bytes, TABLE, now().wall).unwrap();
    store.grants().count()
}

#[test]
fn the_policy_is_kept_when_grants_and_modes_are_given() {
    let mut w = World::with(
        setup::<MemoryDisk>(Policy::open().denying(Capability::BudgetMemory)),
        false,
    );
    w.broker.set_advanced(w.reader, true, now()).unwrap();
    let memory = Give::Capability {
        capability: Capability::BudgetMemory,
        scope: None,
        lifetime: Lifetime::UntilRevoked,
    };
    assert_eq!(
        w.broker.give(w.reader, memory, now()),
        Err(HostError::Policy)
    );
    let time = Give::Capability {
        capability: Capability::BudgetTime,
        scope: None,
        lifetime: Lifetime::UntilRevoked,
    };
    assert!(w.broker.give(w.reader, time, now()).is_ok());

    let mut w = World::with(
        setup::<MemoryDisk>(Policy::open().without_advanced()),
        false,
    );
    assert_eq!(
        w.broker.set_advanced(w.reader, true, now()),
        Err(HostError::Policy)
    );
    assert!(!w.broker.grants().advanced(&installation(READER, 1)));

    let mut w = World::with(setup::<MemoryDisk>(Policy::open().without_edges()), false);
    let edge = Give::Edge {
        provider: w.store,
        key: store_get(),
        lifetime: Lifetime::UntilRevoked,
    };
    assert_eq!(w.broker.give(w.reader, edge, now()), Err(HostError::Policy));
    assert_eq!(w.broker.grants().grants().count(), 0);
}

#[test]
fn a_revocation_is_on_disk_before_the_call_returns() {
    let tag = "waited";
    let (disk, writer, file) = on_disk(tag, None);
    let grants = file
        .load(&installed(), &Policy::open(), now().wall)
        .unwrap();
    let mut w = World::with(
        Setup {
            grants,
            file: Some(file),
            ..setup(Policy::open())
        },
        false,
    );
    let give = Give::Edge {
        provider: w.store,
        key: store_get(),
        lifetime: Lifetime::UntilRevoked,
    };
    assert_eq!(w.broker.give(w.reader, give, now()), Ok(Saved::Queued));
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert_eq!(edges_on_disk(&disk, tag), 1);
    let subject = w.broker.grants().grants().next().unwrap().subject().clone();
    assert_eq!(
        w.broker.revoke(w.reader, &subject, now()),
        Ok(Saved::Written)
    );
    assert_eq!(
        edges_on_disk(&disk, tag),
        0,
        "written before revoke returned"
    );
    assert_eq!(w.broker.tick(now()), Saved::Unchanged);
}

#[test]
fn a_save_that_fails_is_answered_and_reported() {
    let tag = "failing";
    let (disk, writer, file) = on_disk(tag, None);
    let problems = file.problems();
    let grants = file
        .load(&installed(), &Policy::open(), now().wall)
        .unwrap();
    let mut w = World::with(
        Setup {
            grants,
            file: Some(file),
            ..setup(Policy::open())
        },
        false,
    );
    w.broker.set_advanced(w.reader, true, now()).unwrap();
    assert!(writer.flush(Duration::from_secs(30)).complete);
    disk.revive();
    disk.fail(Step::Create, 1);
    let saved = w.broker.set_advanced(w.reader, false, now()).unwrap();
    assert!(
        matches!(saved, Saved::NotSaved(HostError::Disk(_))),
        "{saved:?}"
    );
    assert!(
        !w.broker.grants().advanced(&installation(READER, 1)),
        "in effect for this run"
    );
    let reported = problems.take();
    assert!(
        reported
            .iter()
            .any(|p| matches!(p.problem, FileProblem::NotSaved(_))),
        "{reported:?}"
    );
}

/// A world on a disk whose writes of the grants file go through the writer.
fn on_writer(tag: &str) -> (MemoryDisk, Writer<MemoryDisk>, World<MemoryDisk>) {
    let (disk, writer, file) = on_disk(tag, None);
    let grants = file
        .load(&installed(), &Policy::open(), now().wall)
        .unwrap();
    let w = World::with(
        Setup {
            grants,
            file: Some(file),
            ..setup(Policy::open())
        },
        false,
    );
    assert!(writer.flush(Duration::from_secs(30)).complete);
    disk.revive();
    (disk, writer, w)
}

#[test]
fn a_queued_save_that_failed_is_written_again_with_a_growing_delay() {
    let tag = "retry";
    let (disk, writer, mut w) = on_writer(tag);
    let problems = w.broker.file.as_ref().unwrap().problems();
    // The first write and the first attempt again fail (a failure of the system).
    disk.fail(Step::Create, 1);
    disk.fail(Step::Create, 2);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    assert!(writer.flush(Duration::from_secs(30)).complete);
    let retry = |w: &World<MemoryDisk>| w.broker.file.as_ref().unwrap().needs_retry();
    assert!(retry(&w));
    let on_disk_now = |disk: &MemoryDisk| {
        disk.file(&path(tag))
            .map_or(0, |_| edges_on_disk(disk, tag))
    };
    assert_eq!(on_disk_now(&disk), 0);
    // Seen at the tick: the first attempt is a second later.
    assert_eq!(w.broker.tick(now()), Saved::Unchanged);
    assert_eq!(
        w.broker.tick(now().after(RETRY_FIRST_MS - 1)),
        Saved::Unchanged
    );
    assert_eq!(w.broker.tick(now().after(RETRY_FIRST_MS)), Saved::Queued);
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert!(retry(&w), "it failed again");
    // The next, twice as far.
    let second = RETRY_FIRST_MS + 2 * RETRY_FIRST_MS;
    assert_eq!(w.broker.tick(now().after(second - 1)), Saved::Unchanged);
    assert_eq!(w.broker.tick(now().after(second)), Saved::Queued);
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert_eq!(on_disk_now(&disk), 1);
    assert!(!retry(&w));
    assert_eq!(
        w.broker.tick(now().after(second + RETRY_MAX_MS)),
        Saved::Unchanged
    );
    let reported = problems.take();
    assert_eq!(
        reported.len(),
        1,
        "two identical failures, one problem: {reported:?}"
    );
    assert_eq!(reported[0].times, 2);
}

#[test]
fn a_failed_save_that_cannot_pass_by_itself_is_not_tried_again() {
    let tag = "stuck";
    let (disk, writer, mut w) = on_writer(tag);
    // The system refuses to replace the file.
    disk.fail(Step::Replace, 1);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert!(!w.broker.file.as_ref().unwrap().needs_retry());
    for at in [0, RETRY_FIRST_MS, RETRY_MAX_MS, 10 * RETRY_MAX_MS] {
        assert_eq!(w.broker.tick(now().after(at)), Saved::Unchanged);
    }
    // The next change writes again.
    w.grant(w.reader, w.store, EndpointKind::Command, "store.put");
    assert!(writer.flush(Duration::from_secs(30)).complete);
    assert_eq!(edges_on_disk(&disk, tag), 2);
}

#[test]
fn a_grants_file_that_cannot_be_read_is_reported_and_never_written() {
    let tag = "unreadable";
    let (disk, _writer, file) = on_disk(tag, Some(b"{\"kind\":"));
    let problems = file.problems();
    assert!(
        file.load(&installed(), &Policy::open(), now().wall)
            .is_err()
    );
    assert!(matches!(
        problems.take().as_slice(),
        [Reported {
            problem: FileProblem::Unreadable(_),
            times: 1
        }]
    ));
    let mut w = World::with(
        Setup {
            file: Some(file),
            ..setup(Policy::open())
        },
        false,
    );
    let give = Give::Edge {
        provider: w.store,
        key: store_get(),
        lifetime: Lifetime::UntilRevoked,
    };
    assert_eq!(
        w.broker.give(w.reader, give, now()),
        Ok(Saved::NotSaved(HostError::NotLoaded))
    );
    assert_eq!(
        problems.take(),
        vec![Reported {
            problem: FileProblem::NotSaved(HostError::NotLoaded),
            times: 1
        }]
    );
    assert_eq!(
        disk.file(&path(tag)).unwrap(),
        b"{\"kind\":",
        "kept as it was"
    );
}

/// A grant record on disk for an edge the consumer does not declare counts for nothing.
#[test]
fn an_undeclared_edge_is_denied_even_with_a_forged_grant_record_on_disk() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut value: Value = serde_json::from_str(&encode(w.broker.grants()).unwrap()).unwrap();
    value["edges"][0]["holder"] =
        json!({"publisher": "local", "id": OTHER, "installation": "03".repeat(16)});
    let tag = "forged";
    let (_disk, _writer, file) = on_disk(tag, Some(value.to_string().as_bytes()));
    let grants = file
        .load(&installed(), &Policy::open(), now().wall)
        .unwrap();
    assert_eq!(grants.grants().count(), 1, "the forged record was read");
    let mut w = World::with(
        Setup {
            grants,
            file: Some(file),
            ..setup(Policy::open())
        },
        false,
    );
    let mut other = Guest::start(&mut w.broker, w.other);
    let store = Guest::start(&mut w.broker, w.store);
    let id = other.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!({})),
    );
    assert_eq!(
        other.reply(&mut w.broker, id),
        Err(ReplyError::Denied(DenyReason::NotDeclared))
    );
    assert!(store.frames(&mut w.broker).is_empty());
}

#[test]
fn an_uninstall_or_an_update_ends_the_running_instance() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let store = Guest::start(&mut w.broker, w.store);
    w.broker
        .update(
            w.store,
            installation(STORE, 2),
            store_manifest(),
            Vec::new(),
            now(),
        )
        .unwrap();
    assert_eq!(
        w.broker.ends(w.store).last().unwrap().cause,
        EndCause::Replaced
    );
    assert_eq!(w.broker.instance_of(w.store), None);
    assert_eq!(
        w.broker.grants().grants().count(),
        1,
        "an update that changes nothing keeps it"
    );
    let _ = store;
    let store = Guest::start(&mut w.broker, w.store);
    let id = reader.request(
        &mut w.broker,
        call(STORE, CallKind::Service, "store.get", json!({})),
    );
    let (call_id, _) = store.call(&mut w.broker);
    w.broker
        .uninstall(w.store, DataChoice::Remove, now())
        .unwrap();
    assert_eq!(
        reader.reply(&mut w.broker, id),
        Err(ReplyError::Unavailable),
        "its provider ended"
    );
    assert_eq!(w.broker.grants().grants().count(), 0);
    let _ = call_id;
    assert_eq!(
        w.broker.activate(
            w.store,
            geppio_plugin_api::protocol::StartReason::Demand,
            now()
        ),
        None,
        "no plugin to start"
    );
    assert_eq!(w.broker.ends(w.store).count(), 0, "nothing is kept of it");
}

pub(super) fn signed(id: &str, n: u8) -> crate::identity::Installation {
    let fingerprint = "0f".repeat(32);
    crate::identity::Installation::new(
        geppio_plugin_api::PluginRef {
            publisher: geppio_plugin_api::Publisher::parse(&format!("key:{fingerprint}")).unwrap(),
            id: geppio_plugin_api::PluginId::parse(id).unwrap(),
        },
        crate::identity::InstallationId::from_bytes([n; 16]),
    )
}

pub(super) fn keep(guest: &mut Guest, broker: &mut Broker<MemoryDisk>, key: &str, value: Value) {
    let set = geppio_plugin_api::protocol::MethodCall::StorageSet {
        key: skey(key),
        value: json(value),
    };
    let id = guest.request(broker, set);
    assert!(guest.reply(broker, id).is_ok());
}

pub(super) fn kept(guest: &mut Guest, broker: &mut Broker<MemoryDisk>, key: &str) -> Value {
    let id = guest.request(
        broker,
        geppio_plugin_api::protocol::MethodCall::StorageGet { key: skey(key) },
    );
    guest.reply(broker, id).unwrap().value().clone()
}

#[test]
fn another_publisher_finds_none_of_the_plugins_data_or_log() {
    let mut w = world(false);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    keep(&mut reader, &mut w.broker, "note", json!(1));
    let line = geppio_plugin_api::PluginText::new("hello", 2_000).unwrap();
    let log = geppio_plugin_api::protocol::ToHost::Log {
        level: geppio_plugin_api::protocol::LogLevel::Info,
        message: line,
    };
    reader.send(&mut w.broker, &log);
    assert_eq!(w.broker.log(w.reader).count(), 1);
    // The same plugin, updated: its data stays.
    w.broker
        .update(
            w.reader,
            installation(READER, 1),
            reader_manifest(),
            Vec::new(),
            now(),
        )
        .unwrap();
    let mut reader = Guest::start(&mut w.broker, w.reader);
    assert_eq!(kept(&mut reader, &mut w.broker, "note"), json!(1));
    // Another publisher: another plugin, which finds nothing.
    w.broker
        .update(
            w.reader,
            signed(READER, 1),
            reader_manifest(),
            Vec::new(),
            now(),
        )
        .unwrap();
    let mut reader = Guest::start(&mut w.broker, w.reader);
    assert_eq!(kept(&mut reader, &mut w.broker, "note"), json!(null));
    assert_eq!(w.broker.log(w.reader).count(), 0);
}

#[test]
fn an_update_or_an_uninstall_drops_queued_events_and_timers() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Event, "store.changed");
    let mut store = Guest::start(&mut w.broker, w.store);
    let mut reader = Guest::start(&mut w.broker, w.reader);
    let timer = geppio_plugin_api::protocol::MethodCall::TimerSet {
        name: geppio_plugin_api::Name::parse("tick").unwrap(),
        after_ms: 1_000,
        every_ms: None,
    };
    let id = reader.request(&mut w.broker, timer.clone());
    assert!(reader.reply(&mut w.broker, id).is_ok());
    let id = store.request(&mut w.broker, timer);
    assert!(store.reply(&mut w.broker, id).is_ok());
    w.broker.stop(w.reader, now()).unwrap();
    for n in 0..3 {
        store.request(&mut w.broker, emit("store.changed", json!(n)));
    }
    w.broker.tick(now());
    w.broker
        .update(
            w.reader,
            installation(READER, 1),
            reader_manifest(),
            Vec::new(),
            now(),
        )
        .unwrap();
    assert_eq!(w.broker.timers.of(&installation(READER, 1)).count(), 0);
    let reader = Guest::start(&mut w.broker, w.reader);
    assert!(
        reader.frames(&mut w.broker).is_empty(),
        "the events waiting for the reader are gone"
    );
    w.broker.stop(w.reader, now()).unwrap();
    store.request(&mut w.broker, emit("store.changed", json!(9)));
    w.broker
        .uninstall(w.store, DataChoice::Remove, now())
        .unwrap();
    assert_eq!(w.broker.timers.of(&installation(STORE, 2)).count(), 0);
    let reader = Guest::start(&mut w.broker, w.reader);
    assert!(
        reader.frames(&mut w.broker).is_empty(),
        "the events from the store are gone"
    );
}

#[test]
fn each_installation_keeps_its_own_ends_and_instance_ids_are_never_given_twice() {
    let mut w = world(false);
    let reader = Guest::start(&mut w.broker, w.reader);
    w.broker.stop(w.reader, now()).unwrap();
    let mut ids = vec![reader.id];
    for _ in 0..20 {
        let store = Guest::start(&mut w.broker, w.store);
        ids.push(store.id);
        w.broker.stop(w.store, now()).unwrap();
    }
    assert_eq!(
        w.broker.ends(w.reader).count(),
        1,
        "not pushed out by another plugin's"
    );
    assert_eq!(w.broker.ends(w.store).count(), crate::broker::ENDS_KEPT);
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 21);
    w.broker.registry.numbers.give_every_instance();
    assert_eq!(
        w.broker.activate(
            w.other,
            geppio_plugin_api::protocol::StartReason::Demand,
            now()
        ),
        None,
        "every instance id was given"
    );
}
