//! When the host is wanted for what it writes: a save that failed on the writer's thread wakes
//! it and is due at its delay, one that can never pass is not due at all, and a host that
//! waits for the writer is not due either.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use geppio_fs::Writer;
use geppio_fs::disk::memory::Step;
use geppio_plugin_api::EndpointKind;

use super::host::{installed, on_disk};
use super::*;
use crate::broker::{RETRY_FIRST_MS, Saved};
use crate::error::HostError;
use crate::grants_file::disk_tests::held;
use crate::grants_file::{FileProblem, GrantsFile};
use crate::{Due, Wake};

/// A wake that counts its calls.
fn counted() -> (Wake, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&calls);
    let wake = Wake::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    (wake, calls)
}

fn settled(writer: &Writer<MemoryDisk>) {
    assert!(writer.flush(Duration::from_secs(30)).complete);
}

fn over(file: GrantsFile<MemoryDisk>, grants: GrantStore) -> World<MemoryDisk> {
    let setup = Setup {
        grants,
        file: Some(file),
        ..setup(Policy::open())
    };
    World::with(setup, false)
}

#[test]
fn a_queued_save_that_failed_wakes_the_host_and_is_due_at_its_delay() {
    let (disk, writer, file) = on_disk("due-retry", None);
    let (wake, calls) = counted();
    let file = file.waking(wake);
    let grants = file
        .load(&installed(), &Policy::open(), now().wall)
        .unwrap();
    let mut w = over(file, grants);
    settled(&writer);
    disk.revive();
    disk.fail(Step::Create, 1);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    // The job is out: nothing to do until it fails, and the host does not ask.
    settled(&writer);
    assert_eq!(calls.load(Ordering::SeqCst), 1, "woken once");
    // Awake, the host sees the failure and sets the first attempt.
    assert_eq!(w.broker.next_due(now()), Due::Now);
    assert_eq!(w.broker.tick(now()), Saved::Unchanged);
    let first = now().after(RETRY_FIRST_MS);
    assert_eq!(w.broker.next_due(now()), Due::At(first.monotonic));
    assert_eq!(w.broker.next_due(first), Due::Now);
    assert_eq!(w.broker.tick(first), Saved::Queued);
    settled(&writer);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "a save that is done wakes nobody"
    );
    assert_eq!(w.broker.next_due(first), Due::Never);
}

#[test]
fn a_save_still_out_or_replaced_by_a_newer_one_is_not_due() {
    let (_disk, writer, file) = on_disk("due-out", None);
    let grants = file
        .load(&installed(), &Policy::open(), now().wall)
        .unwrap();
    let mut w = over(file, grants);
    settled(&writer);
    // The writer's thread is held, so both saves wait in its queue: the newer replaces the
    // older, which never runs.
    let release = held(&writer);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    assert_eq!(w.broker.next_due(now()), Due::Never, "handed over");
    w.grant(w.reader, w.store, EndpointKind::Command, "store.put");
    assert_eq!(w.broker.next_due(now()), Due::Never);
    release.send(()).unwrap();
    settled(&writer);
    assert_eq!(w.broker.next_due(now()), Due::Never);
}

#[test]
fn a_save_that_was_refused_is_tried_again_only_after_a_change() {
    let (_disk, _writer, file) = on_disk("due-refused", Some(b"{\"kind\":"));
    let problems = file.problems();
    assert!(
        file.load(&installed(), &Policy::open(), now().wall)
            .is_err()
    );
    let _ = problems.take();
    let mut w = over(file, GrantStore::new());
    let refused = Saved::NotSaved(HostError::NotLoaded);
    let give = |name| Give::Edge {
        provider: installation(STORE, 2).id(),
        key: crate::fixtures::key(EndpointKind::Service, name, 1),
        lifetime: Lifetime::UntilRevoked,
    };
    assert_eq!(
        w.broker.give(w.reader, give("store.get"), now()),
        Ok(refused.clone())
    );
    // Not at every tick: each would encode the store again and count the problem again.
    assert_eq!(w.broker.next_due(now()), Due::Never);
    for ms in [0, 1_000, 60_000] {
        assert_eq!(w.broker.tick(now().after(ms)), Saved::Unchanged);
    }
    let reported = problems.take();
    assert_eq!(reported.len(), 1);
    assert_eq!(
        reported[0].problem,
        FileProblem::NotSaved(HostError::NotLoaded)
    );
    assert_eq!(reported[0].times, 1);
    // The next change is worth an attempt, and so is a revocation the person waits for.
    let subject = w.broker.grants().grants().next().unwrap().subject().clone();
    assert_eq!(w.broker.revoke(w.reader, &subject, now()), Ok(refused));
}

#[test]
fn a_revocation_that_was_not_saved_is_due_at_once() {
    let (disk, writer, file) = on_disk("due-revoked", None);
    let grants = file
        .load(&installed(), &Policy::open(), now().wall)
        .unwrap();
    let mut w = over(file, grants);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    settled(&writer);
    disk.revive();
    disk.fail(Step::Create, 1);
    let subject = w.broker.grants().grants().next().unwrap().subject().clone();
    let saved = w.broker.revoke(w.reader, &subject, now()).unwrap();
    assert!(
        matches!(saved, Saved::NotSaved(HostError::Disk(_))),
        "{saved:?}"
    );
    assert_eq!(
        w.broker.next_due(now()),
        Due::Now,
        "the disk still grants it"
    );
    assert_eq!(w.broker.tick(now()), Saved::Queued);
    settled(&writer);
    assert_eq!(w.broker.next_due(now()), Due::Never);
}

#[test]
fn grants_kept_for_the_run_only_are_never_due() {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    assert_eq!(w.broker.next_due(now()), Due::Never);
    assert_eq!(w.broker.tick(now()), Saved::Unchanged);
}
