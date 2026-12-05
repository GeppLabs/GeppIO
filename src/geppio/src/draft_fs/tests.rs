use geppio_core::document::recovery::{FILE_LIMIT, StoredDraft, decode_generation};

use super::*;
use crate::testkit::{MemoryDisk, memory_profile};

/// A storage over a new in-memory data folder, and the paths of its three slots.
struct Scratch {
    disk: MemoryDisk,
    profile: Profile<MemoryDisk>,
}

impl Scratch {
    fn new() -> Self {
        let (disk, profile) = memory_profile("drafts");
        Self { disk, profile }
    }
    fn io(&self) -> Io<MemoryDisk> {
        Io::new(Some(self.profile.clone()))
    }
    fn file(&self, slot: Slot) -> String {
        self.profile
            .file_path(slot_file(slot))
            .unwrap()
            .as_str()
            .to_owned()
    }
    fn exists(&self, slot: Slot) -> bool {
        self.disk.exists(&self.file(slot))
    }
    fn bytes(&self, slot: Slot) -> Vec<u8> {
        self.disk.file(&self.file(slot)).unwrap()
    }
    fn put(&self, slot: Slot, bytes: &[u8]) {
        self.disk.write_file(&self.file(slot), bytes).unwrap();
    }
}

fn generation(text: &str) -> DraftGeneration {
    DraftGeneration {
        enabled: true,
        records: vec![StoredDraft {
            key: "00000000-0000-4000-8000-000000000001".into(),
            version: crate::bars::uuid(),
            name: "LEIA-ME.md".into(),
            bom: false,
            text: text.into(),
        }],
    }
}

fn write(
    io: &mut Io<MemoryDisk>,
    generation: &DraftGeneration,
    reset: bool,
) -> Result<(), StorageError> {
    let prepared = io.prepare(generation, reset)?;
    io.promote(&prepared)
}

#[test]
fn slots_are_the_layout_files() {
    assert_eq!(slot_file(Slot::Primary).name(), Slot::Primary.file_name());
    assert_eq!(slot_file(Slot::Previous).name(), Slot::Previous.file_name());
    assert_eq!(slot_file(Slot::Staging).name(), Slot::Staging.file_name());
}

#[test]
fn writes_rotate_and_read_back() {
    let scratch = Scratch::new();
    let mut io = scratch.io();
    assert_eq!(io.load(), Ok(DraftGeneration::default()));
    let first = generation("um");
    write(&mut io, &first, false).unwrap();
    assert_eq!(
        decode_generation(&scratch.bytes(Slot::Primary)),
        Ok(first.clone())
    );
    // A normal write over an existing file backs it up, promotes and drops the backup.
    let second = generation("dois");
    write(&mut io, &second, false).unwrap();
    assert!(!scratch.exists(Slot::Previous));
    assert!(!scratch.exists(Slot::Staging));
    let mut next = scratch.io();
    assert_eq!(next.load(), Ok(second));
}

#[test]
fn a_changed_file_or_a_lost_authority_refuses_the_write() {
    let scratch = Scratch::new();
    let mut io = scratch.io();
    io.load().unwrap();
    write(&mut io, &generation("a"), false).unwrap();
    // Another writer replaced the file after the last write.
    scratch.put(Slot::Primary, b"other");
    assert_eq!(
        write(&mut io, &generation("b"), false),
        Err(StorageError::Invalid)
    );
    // A reset ignores the old witness and replaces it.
    write(&mut io, &DraftGeneration::default(), true).unwrap();
    // A write whose caller lost its authority leaves no staging or backup file.
    let prepared = io.prepare(&generation("c"), false).unwrap();
    assert!(scratch.exists(Slot::Previous));
    assert_eq!(io.abandon(&prepared), StorageError::Stale);
    assert!(!scratch.exists(Slot::Staging));
    assert!(!scratch.exists(Slot::Previous));
    let mut next = scratch.io();
    assert_eq!(next.load(), Ok(DraftGeneration::default()));
}

#[test]
fn a_refused_promotion_removes_what_the_write_created() {
    let scratch = Scratch::new();
    let mut io = scratch.io();
    io.load().unwrap();
    write(&mut io, &generation("a"), false).unwrap();
    let prepared = io.prepare(&generation("b"), false).unwrap();
    assert!(scratch.exists(Slot::Staging) && scratch.exists(Slot::Previous));
    // Another writer replaced the primary file between the two phases.
    scratch.put(Slot::Primary, b"other");
    assert_eq!(io.promote(&prepared), Err(StorageError::Invalid));
    assert!(!scratch.exists(Slot::Staging));
    assert!(!scratch.exists(Slot::Previous));
    assert_eq!(scratch.bytes(Slot::Primary), b"other");
    // A staging file someone else changed is not removed.
    let mut fresh = scratch.io();
    scratch
        .disk
        .remove_entry(&scratch.file(Slot::Primary))
        .unwrap();
    fresh.load().unwrap();
    let prepared = fresh.prepare(&generation("c"), false).unwrap();
    scratch.put(Slot::Staging, b"changed");
    assert_eq!(fresh.abandon(&prepared), StorageError::Invalid);
    assert!(scratch.exists(Slot::Staging));
}

#[test]
fn a_data_folder_swapped_for_a_link_is_refused_before_anything_is_created() {
    let scratch = Scratch::new();
    let mut io = scratch.io();
    io.load().unwrap();
    write(&mut io, &generation("a"), false).unwrap();
    // The data folder replaced by a link to another folder.
    let folder = scratch.profile.path().as_str().to_owned();
    scratch.disk.add_folders(r"C:\elsewhere").unwrap();
    scratch
        .disk
        .rename_entry(&folder, r"C:\Temp\geppio-test-old")
        .unwrap();
    scratch.disk.add_link(&folder, r"C:\elsewhere").unwrap();
    assert_eq!(io.load(), Err(Invalid));
    assert!(write(&mut io, &generation("b"), false).is_err());
    assert!(
        scratch.disk.names(r"C:\elsewhere").is_empty(),
        "nothing created through it"
    );
}

#[test]
fn an_interrupted_rotation_needs_an_inspection() {
    let scratch = Scratch::new();
    let mut io = scratch.io();
    io.load().unwrap();
    let first = generation("guardado");
    write(&mut io, &first, false).unwrap();
    // A crash left a staging file: the next launch is interrupted and writes stop.
    scratch.put(Slot::Staging, b"partial");
    let mut next = scratch.io();
    assert_eq!(next.load(), Ok(first.clone()));
    assert!(next.storage.interrupted);
    assert_eq!(
        write(&mut next, &generation("x"), false),
        Err(StorageError::Invalid)
    );
    // "Conferir cópias": the primary file holds the confirmed generation; the abandoned
    // staging file is retired and writes resume.
    assert_eq!(next.reconcile(&first, None), Ok(first.clone()));
    assert!(!scratch.exists(Slot::Staging));
    assert!(!next.storage.interrupted);
    write(&mut next, &generation("y"), false).unwrap();
    // A damaged primary file with a backup: the backup is trusted and rewritten.
    let backup = scratch.bytes(Slot::Primary);
    scratch.put(Slot::Previous, &backup);
    scratch.put(Slot::Primary, b"\0\0\0\x09damaged");
    let mut third = scratch.io();
    let loaded = third.load().unwrap();
    assert_eq!(loaded.records[0].text, "y");
    assert_eq!(third.reconcile(&loaded, None), Ok(loaded.clone()));
    let mut fourth = scratch.io();
    assert_eq!(fourth.load(), Ok(loaded));
    assert!(!scratch.exists(Slot::Previous));
}

#[test]
fn refused_slots_and_missing_profiles_fail() {
    let scratch = Scratch::new();
    let mut io = scratch.io();
    io.load().unwrap();
    write(&mut io, &generation("a"), false).unwrap();
    // A hard-linked primary file is refused; without a backup the load fails.
    let alias = format!(r"{}\alias", scratch.profile.path());
    scratch
        .disk
        .add_hard_link(&scratch.file(Slot::Primary), &alias)
        .unwrap();
    let mut linked = scratch.io();
    assert_eq!(linked.load(), Err(Invalid));
    scratch.disk.remove_entry(&alias).unwrap();
    // An oversized primary file is invalid.
    scratch.put(Slot::Primary, &vec![0u8; FILE_LIMIT + 1]);
    let mut big = scratch.io();
    assert_eq!(big.load(), Err(Invalid));
    let mut none = Io::<MemoryDisk>::new(None);
    assert_eq!(none.load(), Err(Invalid));
}
