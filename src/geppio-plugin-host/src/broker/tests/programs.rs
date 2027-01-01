//! A program through the broker: given, kept and taken back as the person's other grants are, and
//! asked with the project that the caller itself sees.

use geppio_fs::disk::memory::Step;
use geppio_fs::{FsError, Writer};
use geppio_plugin_api::ProjectKey;
use geppio_plugin_api::protocol::{DenyReason, ReplyError, StartReason};

use super::host::{on_disk, path};
use super::*;
use crate::Due;
use crate::activity::{About, Change, Verdict};
use crate::authority::Need;
use crate::broker::Saved;
use crate::error::HostError;
use crate::grant::{EndReason, Subject};
use crate::grants_file::decode;
use crate::grants_file::disk_tests::held;
use crate::projects::{SeenProject, Views};

/// A broker with GeppIO's own plugin, which asks for `tool` and `other`.
fn broker(setup: Setup<MemoryDisk>) -> Broker<MemoryDisk> {
    let mut broker = Broker::new(setup);
    let manifest = asking(&[program("tool"), program("other")]);
    broker
        .install(official(1), manifest, Vec::new(), now())
        .unwrap();
    broker
}

fn give(name: &str) -> Give {
    Give::Program {
        name: program_name(name),
        found: found(name),
    }
}

fn subject(name: &str) -> Subject {
    Subject::Program(program_name(name))
}

/// A broker as [`broker`] makes it, its grants file on a disk that can fail, and its plugin's
/// advanced mode on.
struct Kept {
    tag: &'static str,
    disk: MemoryDisk,
    writer: Writer<MemoryDisk>,
    broker: Broker<MemoryDisk>,
}

fn on_a_disk(tag: &'static str) -> Kept {
    let (disk, writer, file) = on_disk(tag, None);
    let file = file.pinning(TABLE);
    let own = official(1);
    let grants = file
        .load(std::slice::from_ref(&own), &Policy::open(), now().wall)
        .unwrap();
    let mut broker = broker(Setup {
        grants,
        file: Some(file),
        ..setup(Policy::open())
    });
    broker.set_advanced(own.id(), true, now()).unwrap();
    Kept {
        tag,
        disk,
        writer,
        broker,
    }
}

impl Kept {
    /// What the file has now, without waiting for the writer.
    fn written(&self) -> Vec<Subject> {
        let bytes = self.disk.file(&path(self.tag)).unwrap();
        let store = decode(&bytes, TABLE, now().wall).unwrap();
        let subjects = store.grants().map(|grant| grant.subject().clone());
        subjects.collect()
    }

    /// What counts now.
    fn counts(&self) -> Vec<Subject> {
        let grants = self.broker.grants().grants();
        grants.map(|grant| grant.subject().clone()).collect()
    }

    /// The next write fails.
    fn fail(&self) {
        assert!(self.writer.flush(Duration::from_secs(30)).complete);
        self.disk.revive();
        self.disk.fail(Step::Create, 1);
    }

    /// The host's next tick, which is due at once, and what the file has after it.
    fn after_a_tick(&mut self) -> Vec<Subject> {
        assert_eq!(self.broker.next_due(now()), Due::Now);
        assert_eq!(self.broker.tick(now()), Saved::Queued);
        assert!(self.writer.flush(Duration::from_secs(30)).complete);
        self.written()
    }
}

#[test]
fn a_program_is_given_kept_and_taken_back() {
    let own = official(1);
    let mut kept = on_a_disk("programs");
    for name in ["tool", "other"] {
        let given = kept.broker.give(own.id(), give(name), now());
        assert_eq!(given, Ok(Saved::Written), "{name}");
        assert_eq!(kept.written().last(), Some(&subject(name)));
    }
    let revoked = kept.broker.revoke(own.id(), &subject("other"), now());
    assert_eq!(revoked, Ok(Saved::Written));
    assert_eq!(kept.written(), [subject("tool")]);
    let broker = &mut kept.broker;
    // Asked for in another way, it waits, and only a new question ends that.
    let mut tool = program("tool");
    tool["purpose"] = json!({"en": "Answers everybody."});
    broker
        .update(own.id(), own.clone(), asking(&[tool]), Vec::new(), now())
        .unwrap();
    let confirmed = broker.confirm(own.id(), &subject("tool"), now());
    assert_eq!(confirmed, Err(HostError::OneByOne));
    broker.give(own.id(), give("tool"), now()).unwrap();
    assert!(broker.grants().grants().all(|grant| !grant.waiting()));
}

/// One that the file did not take is not allowed, and the file does not get it later: not a new
/// one, and not another in the place of one that was allowed, which is gone too.
#[test]
fn a_program_that_could_not_be_written_is_not_allowed() {
    let own = official(1);
    let mut kept = on_a_disk("programs-unwritten");
    kept.broker.give(own.id(), give("tool"), now()).unwrap();
    for (name, stay) in [("other", vec![subject("tool")]), ("tool", Vec::new())] {
        kept.fail();
        let given = kept.broker.give(own.id(), give(name), now());
        assert!(matches!(given, Err(HostError::Disk(_))), "{given:?}");
        assert_eq!(kept.counts(), stay, "{name}");
        let activity = kept.broker.grants().activity(own.id()).unwrap();
        let last = activity.changes().last().unwrap();
        assert_eq!(last.about, About::Program(program_name(name)));
        assert_eq!(
            last.change,
            Change::Ended(EndReason::NotSaved),
            "not by the person"
        );
        assert_eq!(kept.after_a_tick(), stay, "{name}");
        assert_eq!(kept.broker.next_due(now()), Due::Never);
    }
}

/// The disk took longer than the person waits: nobody knows then whether the file will have it.
#[test]
fn a_program_whose_write_outlasts_the_wait_is_not_allowed() {
    let mut kept = on_a_disk("programs-late");
    assert!(kept.writer.flush(Duration::from_secs(30)).complete);
    kept.broker.save_bound = Duration::from_millis(1);
    let release = held(&kept.writer);
    let given = kept.broker.give(official(1).id(), give("tool"), now());
    assert_eq!(given, Err(HostError::Disk(FsError::Unconfirmed)));
    assert!(kept.counts().is_empty());
    drop(release);
    assert!(kept.after_a_tick().is_empty());
}

/// As the host leaves, a save is queued and no tick comes after it.
#[test]
fn no_program_is_allowed_once_the_host_leaves() {
    let mut kept = on_a_disk("programs-leaving");
    kept.broker.leave();
    let given = kept.broker.give(official(1).id(), give("tool"), now());
    assert_eq!(given, Err(HostError::Disk(FsError::Unconfirmed)));
    assert!(kept.counts().is_empty());
    assert!(kept.writer.flush(Duration::from_secs(30)).complete);
    assert!(kept.written().is_empty());
}

/// Taken back, it stops counting whatever the disk does, and the answer says that the file still
/// has it, until the next tick.
#[test]
fn a_program_taken_back_does_not_count_while_the_file_still_has_it() {
    let own = official(1);
    let mut kept = on_a_disk("programs-revoked");
    kept.broker.give(own.id(), give("tool"), now()).unwrap();
    kept.fail();
    let revoked = kept.broker.revoke(own.id(), &subject("tool"), now());
    let unwritten = matches!(revoked, Ok(Saved::NotSaved(HostError::Disk(_))));
    assert!(unwritten, "{revoked:?}");
    assert!(kept.counts().is_empty());
    assert_eq!(kept.written(), [subject("tool")]);
    assert!(kept.after_a_tick().is_empty());
}

/// The policy of the application until the person can answer such a question.
#[test]
fn a_closed_policy_lets_nobody_give_a_program() {
    let id = official(1).id();
    let mut broker = broker(setup(Policy::closed()));
    let on = broker.set_advanced(id, true, now());
    assert_eq!(on, Err(HostError::Policy));
    let given = broker.give(id, give("tool"), now());
    assert_eq!(given, Err(HostError::AdvancedOff));
    broker.set_policy(Policy::open(), now());
    broker.set_advanced(id, true, now()).unwrap();
    broker.set_policy(Policy::closed(), now());
    let given = broker.give(id, give("tool"), now());
    assert_eq!(given, Err(HostError::Policy));
    assert_eq!(broker.grants().grants().count(), 0);
}

fn key(n: u8) -> ProjectKey {
    ProjectKey::from_bytes([n; 16])
}

/// A start is judged by what the caller itself sees at that moment, and what was decided is in its
/// activity, with the program's name.
#[test]
fn a_start_is_judged_by_the_projects_the_caller_sees() {
    let own = official(1);
    let place = ProjectViews::default();
    let mut broker = broker(Setup {
        projects: place.clone(),
        ..setup(Policy::open())
    });
    broker.set_advanced(own.id(), true, now()).unwrap();
    let given = broker.give(own.id(), give("tool"), now());
    assert_eq!(given, Ok(Saved::Memory), "there is no file");
    let instance = broker
        .activate(own.id(), StartReason::Demand, now())
        .unwrap();
    let start = |broker: &mut Broker<MemoryDisk>, name: &str, n: u8| {
        let need = Need::Program {
            name: program_name(name),
            project: key(n),
        };
        let about = About::Program(program_name(name));
        let started = broker.gate(instance, need, about.clone(), now(), |_| Ok(()));
        let activity = broker.grants().activity(own.id()).unwrap();
        let last = activity.decisions().last().unwrap();
        assert_eq!(last.about, about);
        assert_eq!(last.verdict == Verdict::Allowed, started.is_ok());
        started.map(|_| ())
    };
    let denied = |reason: DenyReason| Err(ReplyError::Denied(reason));
    let first = start(&mut broker, "tool", 1);
    assert_eq!(first, Err(ReplyError::Unavailable), "there is no list yet");
    assert_eq!(start(&mut broker, "other", 1), denied(DenyReason::NoGrant));
    let seen = |n: u8, trusted: bool| SeenProject {
        key: key(n),
        name: "Notes".to_owned(),
        trusted,
    };
    let mut views = Views::default();
    views.give(own.clone(), vec![seen(1, true), seen(2, false)]);
    views.give(official(2), vec![seen(3, true)]);
    place.set(views);
    assert_eq!(start(&mut broker, "tool", 1), Ok(()));
    assert_eq!(start(&mut broker, "tool", 2), denied(DenyReason::Trust));
    assert_eq!(start(&mut broker, "tool", 3), denied(DenyReason::Project));
    assert_eq!(start(&mut broker, "other", 1), denied(DenyReason::NoGrant));
    broker.set_policy(Policy::closed(), now());
    assert_eq!(start(&mut broker, "tool", 1), denied(DenyReason::Policy));
}
