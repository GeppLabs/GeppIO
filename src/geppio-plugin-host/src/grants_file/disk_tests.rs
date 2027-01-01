//! The grants file on the in-memory disk: it survives a restart and a crash at any step of a
//! write, it is never written over when it could not be read or another program changed it,
//! and its writes run through the writer.

use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use geppio_fs::disk::memory::{MemoryDisk, Step};
use geppio_fs::{FsError, Profile, ProfileFile, Writer};

use super::tests::sample;
use super::*;
use crate::authority::Policy;
use crate::fixtures::*;
use crate::grant::{Lifetime, Subject};
use crate::time::Time;

mod programs;
mod standing;

const APP_DATA: &str = r"C:\Users\x\AppData\Roaming";

fn folder(tag: &str) -> String {
    format!(r"C:\Temp\geppio-test-{tag}")
}

fn file(tag: &str) -> String {
    format!(r"{}\plugin-grants.json", folder(tag))
}

/// A disk with a disposable data folder.
fn disk(tag: &str) -> MemoryDisk {
    let disk = MemoryDisk::new();
    disk.add_folders(&folder(tag)).unwrap();
    disk.add_folders(APP_DATA).unwrap();
    disk
}

fn location(disk: &MemoryDisk, tag: &str) -> geppio_fs::profile::Location {
    geppio_fs::profile::locate::test(disk, &folder(tag), Path::new(r"C:\Temp"), Some(APP_DATA))
        .unwrap()
}

/// The data folder written from any thread (no writer), as a test drives it.
fn grants(disk: &MemoryDisk, tag: &str) -> GrantsFile<MemoryDisk> {
    GrantsFile::new(
        Profile::unbound(disk.clone(), location(disk, tag)).unwrap(),
        None,
    )
}

/// Holds the thread of `writer` until what this gives is told, or dropped.
pub(crate) fn held(writer: &Writer<MemoryDisk>) -> Sender<()> {
    let (release, held) = channel::<()>();
    assert!(writer.submit(ProfileFile::Preferences, move |_| {
        let _ = held.recv();
        Ok(())
    }));
    release
}

/// The moment of every load: when the sample's grants were given.
fn now() -> Time {
    Time::from_millis(1_765_000_000_000)
}

/// The plugins installed before the start: the sample's two.
fn installed() -> Vec<crate::identity::Installation> {
    vec![installation(READER, 1), installation(STORE, 2)]
}

/// The sample with one grant less: another content to write over it.
fn smaller() -> GrantStore {
    let mut store = sample();
    let subject = store.grants().next().unwrap().subject().clone();
    store
        .revoke(&installation(READER, 1), &subject, Time::from_millis(1))
        .unwrap();
    store
}

#[test]
fn grants_survive_a_restart() {
    let disk = disk("restart");
    let first = grants(&disk, "restart");
    assert_eq!(
        first
            .load(&installed(), &Policy::open(), now())
            .unwrap()
            .grants()
            .count(),
        0,
        "no file: no grant"
    );
    first.save(&sample()).unwrap();
    assert_eq!(
        disk.file(&file("restart")).unwrap(),
        encode(&sample()).unwrap().into_bytes()
    );
    let next = grants(&disk, "restart")
        .load(&installed(), &Policy::open(), now())
        .unwrap();
    assert_eq!(encode(&next).unwrap(), encode(&sample()).unwrap());
    assert!(
        next.grants()
            .all(|grant| grant.lifetime() == Lifetime::UntilRevoked)
    );
}

#[test]
fn a_file_not_read_is_never_written() {
    let unread = disk("unread");
    let file_ = grants(&unread, "unread");
    assert_eq!(file_.save(&sample()), Err(HostError::NotLoaded));
    assert!(!unread.exists(&file("unread")));

    for (tag, bytes) in [
        ("broken", b"{\"kind\":\"geppio-plugin-grants\"".to_vec()),
        ("forged", {
            let text = encode(&sample())
                .unwrap()
                .replace("\"person\"", "\"assembly\"");
            text.into_bytes()
        }),
    ] {
        let held = disk(tag);
        held.add_file(&file(tag), &bytes).unwrap();
        let file_ = grants(&held, tag);
        assert!(
            file_.load(&installed(), &Policy::open(), now()).is_err(),
            "{tag}"
        );
        assert_eq!(
            file_.save(&GrantStore::new()),
            Err(HostError::NotLoaded),
            "{tag}"
        );
        assert_eq!(
            held.file(&file(tag)).unwrap(),
            bytes,
            "{tag}: kept as it was"
        );
    }
}

/// A crash at any step of a write leaves the old file or the new one, never a part; up to
/// the rename, the old one.
#[test]
fn a_killed_write_leaves_the_previous_file() {
    let old = encode(&smaller()).unwrap();
    let new = encode(&sample()).unwrap();
    let steps = [
        Step::Status,
        Step::Canonical,
        Step::Hold,
        Step::Create,
        Step::Write,
        Step::Flush,
        Step::Replace,
        Step::Read,
    ];
    let mut kills = 0;
    for step in steps {
        for nth in 1..=2 {
            let tag = "killed";
            let memory = disk(tag);
            let file_ = grants(&memory, tag);
            file_.load(&installed(), &Policy::open(), now()).unwrap();
            file_.save(&smaller()).unwrap();
            memory.revive();
            memory.kill(step, nth);
            let saved = file_.save(&sample());
            let killed = memory.killed();
            memory.revive();
            let found = encode(
                &grants(&memory, tag)
                    .load(&installed(), &Policy::open(), now())
                    .unwrap(),
            )
            .unwrap();
            if !killed {
                assert!(saved.is_ok(), "{step:?} {nth}: no kill, no failure");
                assert_eq!(found, new);
                continue;
            }
            kills += 1;
            assert!(saved.is_err(), "{step:?} {nth}");
            assert!(
                found == old || found == new,
                "{step:?} {nth}: a part of a file"
            );
            if !matches!(step, Step::Read) {
                assert_eq!(found, old, "{step:?} {nth}: before the rename");
            }
        }
    }
    assert!(kills >= steps.len(), "every step was killed at least once");
}

#[test]
fn another_programs_content_is_never_written_over() {
    let tag = "conflict";
    let disk = disk(tag);
    let file_ = grants(&disk, tag);
    file_.load(&installed(), &Policy::open(), now()).unwrap();
    file_.save(&smaller()).unwrap();
    let theirs = encode(&GrantStore::new()).unwrap();
    disk.write_file(&file(tag), theirs.as_bytes()).unwrap();
    assert_eq!(
        file_.save(&sample()),
        Err(HostError::Disk(FsError::Changed))
    );
    assert_eq!(disk.file(&file(tag)).unwrap(), theirs.as_bytes());
}

#[test]
fn its_own_content_under_a_new_witness_or_none_is_written_again() {
    let tag = "own";
    let disk = disk(tag);
    let file_ = grants(&disk, tag);
    file_.load(&installed(), &Policy::open(), now()).unwrap();
    file_.save(&smaller()).unwrap();
    let own = disk.file(&file(tag)).unwrap();
    disk.write_file(&file(tag), &own).unwrap();
    file_.save(&sample()).unwrap();
    assert_eq!(
        disk.file(&file(tag)).unwrap(),
        encode(&sample()).unwrap().as_bytes()
    );
    disk.remove_entry(&file(tag)).unwrap();
    file_.save(&smaller()).unwrap();
    assert_eq!(
        disk.file(&file(tag)).unwrap(),
        encode(&smaller()).unwrap().as_bytes()
    );
}

#[test]
fn writes_run_on_the_writer_and_a_failure_comes_back_through_it() {
    let tag = "writer";
    let disk = disk(tag);
    let profile = Profile::new(disk.clone(), location(&disk, tag)).unwrap();
    let (writer, failures) = Writer::start(profile.clone()).unwrap();
    let file_ = GrantsFile::new(profile, Some(writer.clone()));
    file_.load(&installed(), &Policy::open(), now()).unwrap();
    file_.save(&smaller()).unwrap();
    file_.save(&sample()).unwrap();
    let flushed = writer.flush(Duration::from_secs(30));
    assert!(flushed.complete && flushed.failures.is_empty());
    assert_eq!(failures.try_next(), None);
    assert_eq!(
        disk.file(&file(tag)).unwrap(),
        encode(&sample()).unwrap().as_bytes()
    );
    assert!(
        disk.writers()
            .iter()
            .all(|thread| thread == geppio_fs::writer::THREAD)
    );

    disk.write_file(&file(tag), b"{}").unwrap();
    file_.save(&smaller()).unwrap();
    let flushed = writer.flush(Duration::from_secs(30));
    let failure = geppio_fs::Failure {
        key: ProfileFile::PluginGrants.into(),
        error: FsError::Changed,
    };
    // The job may end before the flush is asked for: the flush then has nothing to report,
    // and the failure is the one the receiver already holds.
    assert!(flushed.complete);
    assert!(
        flushed.failures.iter().all(|reported| *reported == failure),
        "{:?}",
        flushed.failures
    );
    assert_eq!(failures.try_next(), Some(failure));
    assert_eq!(failures.try_next(), None);
    assert_eq!(disk.file(&file(tag)).unwrap(), b"{}");
}

/// What a file is known to hold is what was read of it, or written and read back.
#[test]
fn a_file_is_known_to_hold_what_its_bytes_say_and_nothing_else() {
    let tag = "holds";
    let disk = disk(tag);
    let file_ = grants(&disk, tag);
    assert!(!file_.holds(&GrantStore::new()), "it was not read");
    file_.load(&installed(), &Policy::open(), now()).unwrap();
    assert!(file_.holds(&GrantStore::new()), "no file: no grant");
    assert!(!file_.holds(&smaller()));
    file_.save(&smaller()).unwrap();
    assert!(file_.holds(&smaller()));
    assert!(!file_.holds(&sample()));
}

/// The bytes reach the file but their read-back fails, and so does the read that would tell: what
/// the file held before is no longer known to be there.
#[test]
fn a_file_is_not_known_to_hold_what_it_held_before_a_save_that_failed() {
    let tag = "landed";
    let disk = disk(tag);
    let file_ = grants(&disk, tag);
    file_.load(&installed(), &Policy::open(), now()).unwrap();
    file_.save(&smaller()).unwrap();
    assert!(file_.holds(&smaller()));
    disk.revive();
    disk.fail(Step::Read, 1);
    disk.fail(Step::Read, 2);
    file_.save(&sample()).unwrap_err();
    let written = disk.file(&file(tag)).unwrap();
    assert_eq!(written, encode(&sample()).unwrap().into_bytes());
    assert!(!file_.holds(&smaller()));
    file_.save(&sample()).unwrap();
    assert!(file_.holds(&sample()));
}

/// A store its own reader would refuse (here: one installation id naming two plugins, which
/// the store cannot tell) is never written.
#[test]
fn a_store_the_reader_would_refuse_is_not_written() {
    let tag = "refused";
    let disk = disk(tag);
    let file_ = grants(&disk, tag);
    file_.load(&installed(), &Policy::open(), now()).unwrap();
    let mut store = sample();
    store
        .set_advanced(&installation(OTHER, 1), true, Time::from_millis(1))
        .unwrap();
    assert_eq!(
        file_.save(&store),
        Err(HostError::Invalid(Invalid::InstallationId))
    );
    assert!(!disk.exists(&file(tag)));
}

/// A load keeps only what concerns the plugins installed before the start: a plugin installed
/// again starts with nothing, whatever an interrupted uninstall left in the file.
#[test]
fn a_load_drops_what_concerns_installations_no_longer_there() {
    let tag = "leftovers";
    let disk = disk(tag);
    let file_ = grants(&disk, tag);
    file_.load(&installed(), &Policy::open(), now()).unwrap();
    file_.save(&sample()).unwrap();
    let without_store = grants(&disk, tag)
        .load(&[installation(READER, 1)], &Policy::open(), now())
        .unwrap();
    assert_eq!(
        without_store.grants().count(),
        1,
        "only the capability grant"
    );
    assert!(without_store.advanced(&installation(READER, 1)));
    let without_reader = grants(&disk, tag)
        .load(&[installation(STORE, 2)], &Policy::open(), now())
        .unwrap();
    assert_eq!(without_reader.grants().count(), 0);
    assert_eq!(without_reader.advanced_modes().count(), 0);
    assert!(without_reader.revision() != 0, "a change to write");
}

/// A load keeps only what the policy of the moment allows, and what it left out does not wait in
/// the file: once the store is saved, a load that allows everything finds none of it.
#[test]
fn a_load_drops_for_good_what_the_policy_forbids() {
    let held = |store: &GrantStore| {
        let edges = store
            .grants()
            .filter(|grant| matches!(grant.subject(), Subject::Edge(_)));
        let edges = edges.count();
        let modes = store.advanced_modes().count();
        (modes, store.grants().count() - edges, edges)
    };
    let policies = [
        ("open", Policy::open(), (1, 1, 2)),
        ("closed", Policy::closed(), (0, 0, 0)),
        ("advanced", Policy::open().without_advanced(), (0, 0, 2)),
        ("edges", Policy::open().without_edges(), (1, 1, 0)),
        (
            "memory",
            Policy::open().denying(Capability::BudgetMemory),
            (1, 0, 2),
        ),
    ];
    for (tag, policy, kept) in policies {
        let disk = disk(tag);
        let earlier = grants(&disk, tag);
        earlier.load(&installed(), &Policy::open(), now()).unwrap();
        earlier.save(&sample()).unwrap();
        let file_ = grants(&disk, tag);
        let store = file_.load(&installed(), &policy, now()).unwrap();
        assert_eq!(held(&store), kept, "{tag}");
        assert_eq!(
            store.revision() != 0,
            tag != "open",
            "{tag}: a change to write"
        );
        file_.save(&store).unwrap();
        let later = grants(&disk, tag)
            .load(&installed(), &Policy::open(), now())
            .unwrap();
        assert_eq!(held(&later), kept, "{tag}, once saved");
    }
}
