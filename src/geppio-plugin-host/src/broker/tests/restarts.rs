//! One host after another over the same files: what a load left out is gone from the file too, a
//! plugin installed again starts with nothing of the one before it, whoever takes something away
//! hears whether the file still holds it, what a save left undone goes as the host goes, and a
//! removal of data never overtakes the grants it goes with.

use std::time::Duration;

use geppio_fs::disk::memory::Step;
use geppio_fs::{Profile, Writer};
use geppio_plugin_api::EndpointKind;

use super::host::{data_folder, edges_on_disk, installed, on_disk, path};
use super::*;
use crate::broker::{Numbers, Saved};
use crate::data_file::HANDOVER_MS;
use crate::error::HostError;
use crate::grants_file::GrantsFile;
use crate::grants_file::disk_tests::held;
use crate::identity::Installation;
use crate::service::DataStore;
use crate::{DataFiles, Due};

fn settled(writer: &Writer<MemoryDisk>) {
    assert!(writer.flush(Duration::from_secs(30)).complete);
}

/// What a start over `file` begins from, when the plugins of `known` were installed before.
fn over(file: &GrantsFile<MemoryDisk>, known: &[Installation]) -> Setup<MemoryDisk> {
    Setup {
        grants: file.load(known, &Policy::open(), now().wall).unwrap(),
        file: Some(file.clone()),
        known: known.to_vec(),
        ..setup(Policy::open())
    }
}

/// All but the reader.
fn rest() -> [Installation; 2] {
    [installation(STORE, 2), installation(OTHER, 3)]
}

/// The person installs the reader again, with the id it had.
fn again(broker: &mut Broker<MemoryDisk>) -> Result<Saved, HostError> {
    let reader = installation(READER, 1);
    broker.install_new(reader, reader_manifest(), Vec::new(), now())
}

/// The reader's data on the disk of `profile`: one value, written by `writer`.
fn with_data(profile: Profile<MemoryDisk>, writer: &Writer<MemoryDisk>) -> DataFiles<MemoryDisk> {
    let reader = installation(READER, 1);
    let mut data = DataFiles::new(profile, Some(writer.clone()));
    data.load(&reader, now().monotonic).unwrap();
    data.put(&reader, "n", json(json!(1))).unwrap();
    data.flush(now().monotonic);
    settled(writer);
    data
}

/// How many plugins' data files there are.
fn data_files(disk: &MemoryDisk, tag: &str) -> usize {
    let folder = format!(r"C:\Temp\geppio-test-{tag}\plugin-data");
    disk.names(&folder).len()
}

/// A first host that lets the reader use the store and turns its advanced mode on, both on the
/// disk.
fn granted(file: &GrantsFile<MemoryDisk>, writer: &Writer<MemoryDisk>) -> World<MemoryDisk> {
    let mut w = World::with(over(file, &installed()), false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    w.broker.set_advanced(w.reader, true, now()).unwrap();
    settled(writer);
    w
}

/// An uninstall that did not reach the file: the next start has no reader, the one after it has
/// one again, with the id it had.
#[test]
fn what_a_load_left_out_does_not_come_back_with_the_plugin() {
    let tag = "left-out";
    let (disk, writer, file) = on_disk(tag, None);
    drop(granted(&file, &writer));
    let mut broker = Broker::new(over(&file, &rest()));
    settled(&writer);
    assert_eq!(edges_on_disk(&disk, tag), 1, "a load writes nothing");
    assert_eq!(broker.next_due(now()), Due::Now);
    assert_eq!(broker.tick(now()), Saved::Queued);
    settled(&writer);

    let third = over(&file, &installed());
    assert_eq!(third.grants.grants().count(), 0);
    assert!(!third.grants.advanced(&installation(READER, 1)));
    // A load that left nothing out leaves nothing to write.
    let mut broker = Broker::new(third);
    assert_eq!(broker.next_due(now()), Due::Never);
    assert_eq!(broker.tick(now()), Saved::Unchanged);
}

#[test]
fn a_plugin_installed_while_the_host_runs_starts_with_no_grant() {
    let tag = "anew";
    let (disk, writer, file) = on_disk(tag, None);
    drop(granted(&file, &writer));
    // The reader's files could not be read, so it is not installed; its grants are kept.
    let mut broker = Broker::new(over(&file, &installed()));
    broker
        .install(installation(STORE, 2), store_manifest(), Vec::new(), now())
        .unwrap();
    assert_eq!(broker.tick(now()), Saved::Unchanged);
    assert_eq!(broker.grants().grants().count(), 1);
    let reader = installation(READER, 1);
    assert_eq!(again(&mut broker), Ok(Saved::Written));
    assert_eq!(broker.grants().grants().count(), 0);
    assert!(!broker.grants().advanced(&reader));
    assert_eq!(edges_on_disk(&disk, tag), 0);
    // Refused for one that is there, which keeps what the person gave it since.
    broker.set_advanced(reader.id(), true, now()).unwrap();
    assert_eq!(again(&mut broker), Err(HostError::Installed));
    assert!(broker.grants().advanced(&reader));
}

/// A file that was not read holds what the person takes away, and the next start may read it.
#[test]
fn nothing_taken_away_is_told_as_saved_while_the_file_was_not_read() {
    let tag = "unread";
    let (disk, writer, file) = on_disk(tag, None);
    drop(granted(&file, &writer));
    let kept = disk.file(&path(tag)).unwrap();
    disk.write_file(&path(tag), b"{").unwrap();
    assert!(
        file.load(&installed(), &Policy::open(), now().wall)
            .is_err()
    );
    let start = Setup {
        file: Some(file.clone()),
        known: installed(),
        ..setup(Policy::open())
    };
    let mut w = World::with(start, false);
    let unread = Saved::NotSaved(HostError::NotLoaded);
    assert_eq!(w.broker.settle(now()), unread);
    let (reader, manifest) = (installation(READER, 1), reader_manifest());
    let answers = [
        w.broker.set_advanced(w.reader, false, now()),
        w.broker
            .update(w.reader, reader, manifest, Vec::new(), now()),
        w.broker.uninstall(w.reader, DataChoice::Keep, now()),
        again(&mut w.broker),
    ];
    for answer in answers {
        assert_eq!(answer, Ok(unread.clone()));
    }
    drop(w);
    // The next start reads it. The reader is new to it, since no answer said it was saved.
    disk.write_file(&path(tag), &kept).unwrap();
    let mut next = Broker::new(over(&file, &rest()));
    assert_eq!(next.grants().grants().count(), 0);
    assert_eq!(next.settle(now()), Saved::Written);
    assert_eq!(edges_on_disk(&disk, tag), 0);
    // Known from here on: nothing of it is left to come back.
    let read = file
        .load(&installed(), &Policy::open(), now().wall)
        .unwrap();
    assert_eq!(read.grants().count(), 0);
}

/// The disk refuses the grants twice, once waited for and once queued: the person who installs
/// the plugin again changes nothing more, and must not hear that nothing was to be saved.
#[test]
fn a_plugin_installed_after_a_save_that_failed_waits_for_a_save_of_its_own() {
    let tag = "failed";
    let (disk, writer, file) = on_disk(tag, None);
    drop(granted(&file, &writer));
    let mut w = World::with(over(&file, &installed()), false);
    disk.revive();
    disk.fail(Step::Create, 1);
    disk.fail(Step::Create, 2);
    let removed = w.broker.uninstall(w.reader, DataChoice::Remove, now());
    assert!(matches!(removed, Ok(Saved::NotSaved(_))), "{removed:?}");
    settled(&writer);
    assert_eq!(edges_on_disk(&disk, tag), 1, "both failed");
    assert_eq!(again(&mut w.broker), Ok(Saved::Written));
    assert_eq!(edges_on_disk(&disk, tag), 0);
}

/// The person gave the reader a permission, and its save hangs behind the disk, where the
/// uninstall and the install wait their time out too: the file is as it was before all of it, and
/// that save is still to write.
#[test]
fn a_plugin_installed_while_an_older_save_is_out_is_not_told_as_saved() {
    let tag = "out";
    let (disk, writer, file) = on_disk(tag, None);
    let start = Setup {
        save_bound: Duration::from_millis(1),
        ..over(&file, &installed())
    };
    let mut w = World::with(start, false);
    let release = held(&writer);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    let late = Saved::NotSaved(HostError::Disk(geppio_fs::FsError::Unconfirmed));
    let removed = w.broker.uninstall(w.reader, DataChoice::Remove, now());
    assert_eq!(removed, Ok(late.clone()));
    assert_eq!(again(&mut w.broker), Ok(late));
    // The process ends once the permission is written, before what took it away.
    disk.revive();
    disk.kill(Step::Create, 2);
    drop(release);
    settled(&writer);
    assert!(disk.killed());
    disk.revive();
    assert_eq!(edges_on_disk(&disk, tag), 1);
    assert_eq!(over(&file, &rest()).grants.grants().count(), 0);
}

/// The process ends as it saves the grants without a plugin installed again: its install was not
/// told as saved, so it is new to the next start.
#[test]
fn a_plugin_installed_again_as_the_process_ended_starts_with_no_grant() {
    let tag = "ended";
    let (disk, writer, file) = on_disk(tag, None);
    drop(granted(&file, &writer));
    let mut w = World::with(over(&file, &installed()), false);
    disk.revive();
    disk.kill(Step::Create, 1);
    let removed = w.broker.uninstall(w.reader, DataChoice::Keep, now());
    assert!(matches!(removed, Ok(Saved::NotSaved(_))), "{removed:?}");
    let anew = again(&mut w.broker);
    assert!(matches!(anew, Ok(Saved::NotSaved(_))), "{anew:?}");
    settled(&writer);
    assert!(disk.killed());
    disk.revive();
    assert_eq!(edges_on_disk(&disk, tag), 1);
    let start = over(&file, &rest());
    assert_eq!(start.grants.grants().count(), 0);
    let mut next = Broker::new(start);
    assert_eq!(again(&mut next), Ok(Saved::Written));
    assert_eq!(edges_on_disk(&disk, tag), 0);
}

/// The disk refuses the grants and takes the removal: the next start does not know the plugin, and
/// takes out what is left of it.
#[test]
fn grants_that_the_disk_kept_go_at_the_next_start() {
    let tag = "kept";
    let (disk, writer, profile) = data_folder(tag, None);
    let file = GrantsFile::new(profile.clone(), Some(writer.clone()));
    drop(granted(&file, &writer));
    let start = Setup {
        data: Box::new(with_data(profile, &writer)),
        ..over(&file, &installed())
    };
    let mut w = World::with(start, false);
    disk.revive();
    disk.fail(Step::Create, 1);
    disk.fail(Step::Create, 2);
    let removed = w.broker.uninstall(w.reader, DataChoice::Remove, now());
    assert!(matches!(removed, Ok(Saved::NotSaved(_))), "{removed:?}");
    settled(&writer);
    drop(w);
    assert_eq!((edges_on_disk(&disk, tag), data_files(&disk, tag)), (1, 0));
    let mut next = Broker::new(over(&file, &rest()));
    assert_eq!(next.grants().grants().count(), 0);
    assert_eq!(next.settle(now()), Saved::Written);
    assert_eq!(edges_on_disk(&disk, tag), 0);
}

/// The reader's files cannot be read, so it is not here; its number is still its own.
#[test]
fn a_number_stays_with_the_plugin_it_was_given_to_before() {
    let tag = "number";
    let (disk, writer, file) = on_disk(tag, None);
    drop(granted(&file, &writer));
    let mut broker = Broker::new(over(&file, &installed()));
    broker
        .install(installation(STORE, 2), store_manifest(), Vec::new(), now())
        .unwrap();
    let other = installation(OTHER, 1);
    let taken = broker.install_new(other, other_manifest(false), Vec::new(), now());
    assert_eq!(taken, Err(HostError::Installed));
    // So the file never names two plugins by one number, which would refuse every later save.
    let store = installation(STORE, 2).id();
    broker.set_advanced(store, true, now()).unwrap();
    let off = broker.set_advanced(store, false, now());
    assert_eq!(off, Ok(Saved::Written));
    assert_eq!(edges_on_disk(&disk, tag), 1, "the reader keeps its own");
}

#[test]
fn a_plugin_whose_files_cannot_be_read_is_uninstalled_like_any_other() {
    let tag = "absent";
    let (disk, writer, profile) = data_folder(tag, None);
    let file = GrantsFile::new(profile.clone(), Some(writer.clone()));
    drop(granted(&file, &writer));
    let start = Setup {
        data: Box::new(with_data(profile, &writer)),
        ..over(&file, &installed())
    };
    let mut broker = Broker::new(start);
    broker
        .install(installation(STORE, 2), store_manifest(), Vec::new(), now())
        .unwrap();
    assert_eq!((edges_on_disk(&disk, tag), data_files(&disk, tag)), (1, 1));
    let reader = installation(READER, 1);
    let removed = broker.uninstall(reader.id(), DataChoice::Remove, now());
    assert_eq!(removed, Ok(Saved::Written));
    settled(&writer);
    assert_eq!((edges_on_disk(&disk, tag), data_files(&disk, tag)), (0, 0));
    let read = file
        .load(&installed(), &Policy::open(), now().wall)
        .unwrap();
    assert!(!read.advanced(&reader));
    let twice = broker.uninstall(reader.id(), DataChoice::Remove, now());
    assert_eq!(twice, Err(HostError::Unknown));
}

#[test]
fn what_waits_to_be_saved_again_is_handed_over_as_the_host_goes() {
    let tag = "goes";
    let (disk, writer, file) = on_disk(tag, None);
    let mut w = granted(&file, &writer);
    // The person takes a grant back; its save fails, and so does the next one.
    disk.revive();
    disk.fail(Step::Create, 1);
    disk.fail(Step::Create, 2);
    let subject = w.broker.grants().grants().next().unwrap().subject().clone();
    let saved = w.broker.revoke(w.reader, &subject, now()).unwrap();
    assert!(matches!(saved, Saved::NotSaved(_)), "{saved:?}");
    assert_eq!(w.broker.tick(now()), Saved::Queued);
    settled(&writer);
    assert_eq!(w.broker.tick(now()), Saved::Unchanged, "it waits its delay");
    assert_eq!(edges_on_disk(&disk, tag), 1);
    assert_eq!(w.broker.leave(), Saved::Queued);
    settled(&writer);
    assert_eq!(edges_on_disk(&disk, tag), 0);
    assert_eq!(w.broker.leave(), Saved::Unchanged, "nothing is left");
    // From here on no change waits for the disk, which may be the reason it goes.
    let release = held(&writer);
    let off = w.broker.set_advanced(w.reader, false, now());
    assert_eq!(off, Ok(Saved::Queued));
    drop(release);
    settled(&writer);
    let read = file
        .load(&installed(), &Policy::open(), now().wall)
        .unwrap();
    assert!(!read.advanced(&installation(READER, 1)));
}

/// The grants could not be saved within the wait, and the person asked for the data to go too:
/// the process may end between the two writes, and then only the data may be left. A write of that
/// data was waiting for the disk before either.
#[test]
fn a_removal_of_data_follows_the_grants_whose_save_was_late() {
    let tag = "order";
    let (disk, writer, profile) = data_folder(tag, None);
    let file = GrantsFile::new(profile.clone(), Some(writer.clone()));
    drop(granted(&file, &writer));
    let mut data = with_data(profile, &writer);
    let release = held(&writer);
    let reader = installation(READER, 1);
    data.put(&reader, "n", json(json!(2))).unwrap();
    data.flush(now().monotonic.after(HANDOVER_MS));
    let setup = Setup {
        data: Box::new(data),
        save_bound: Duration::from_millis(1),
        ..over(&file, &installed())
    };
    let mut w = World::with(setup, false);
    let removed = w.broker.uninstall(w.reader, DataChoice::Remove, now());
    let late = HostError::Disk(geppio_fs::FsError::Unconfirmed);
    assert_eq!(removed, Ok(Saved::NotSaved(late)));
    // The process ends as it removes the data.
    disk.revive();
    disk.kill(Step::Remove, 1);
    drop(release);
    settled(&writer);
    assert!(disk.killed());
    assert_eq!(edges_on_disk(&disk, tag), 0, "its grants went first");
    assert_eq!(data_files(&disk, tag), 1, "data that nobody finds");
}

/// The interface holds the names of what the last host showed for a moment after the next one
/// started: none of them names anything of that one.
#[test]
fn one_host_after_another_gives_no_number_twice() {
    let numbers = Arc::new(Numbers::default());
    let host = |numbers: &Arc<Numbers>| {
        let setup: Setup<MemoryDisk> = Setup {
            numbers: Arc::clone(numbers),
            ..setup(Policy::open())
        };
        let mut w = World::with(setup, false);
        let run = Guest::start(&mut w.broker, w.reader).id;
        let edition = w.broker.registry.get(w.reader).unwrap().edition;
        (run, edition)
    };
    let (first, second) = (host(&numbers), host(&numbers));
    assert_ne!(first.0, second.0, "the runs");
    assert_ne!(first.1, second.1, "the editions");
}
