use super::*;
use crate::disk::{Disk, Kind, ListedName};
use crate::name::FileName;
use crate::path::AbsPath;

fn abs(text: &str) -> AbsPath {
    AbsPath::parse(text).unwrap()
}

fn name(text: &str) -> FileName {
    FileName::new(text).unwrap()
}

fn hold(disk: &MemoryDisk, path: &str) -> MemoryHeld {
    let entry = disk.status(&abs(path)).unwrap().unwrap();
    disk.hold(&abs(path), &entry.witness.identity).unwrap()
}

#[test]
fn objects_answer_for_themselves_and_links_lead_elsewhere() {
    let disk = MemoryDisk::new();
    disk.add_folders(r"C:\data\real").unwrap();
    disk.add_file(r"C:\data\real\a.txt", b"um").unwrap();
    disk.add_link(r"C:\data\link", r"C:\data\real").unwrap();
    disk.add_placeholder(r"C:\data\cloud").unwrap();
    let kind = |path: &str| disk.status(&abs(path)).unwrap().map(|entry| entry.kind);
    assert_eq!(kind(r"C:\data\real"), Some(Kind::Folder));
    assert_eq!(kind(r"C:\data\real\a.txt"), Some(Kind::File));
    assert_eq!(kind(r"C:\data\link"), Some(Kind::Link));
    assert_eq!(kind(r"C:\data\cloud"), Some(Kind::Placeholder));
    assert_eq!(kind(r"C:\data\missing"), None);
    assert_eq!(kind(r"C:\data\missing\a.txt"), None);
    // A link on the way is followed, as the system does; the last one is not.
    assert_eq!(kind(r"C:\data\link\a.txt"), Some(Kind::File));
    assert_eq!(
        disk.canonical(&abs(r"c:\DATA\link\A.TXT"))
            .unwrap()
            .as_str(),
        r"C:\data\real\a.txt"
    );
    assert_eq!(
        disk.canonical(&abs(r"C:\data\missing")),
        Err(FsError::Missing)
    );
    // A file in the middle of a path is a failure, not an absence.
    assert_eq!(disk.status(&abs(r"C:\data\real\a.txt\x")), Err(FsError::Io));
    assert_eq!(disk.status(&abs(r"D:\x")), Ok(None));
}

#[test]
fn every_path_reached_is_recorded() {
    let disk = MemoryDisk::new();
    disk.add_folders(r"C:\a\b").unwrap();
    disk.add_folders(r"C:\other").unwrap();
    disk.add_link(r"C:\a\via", r"C:\other").unwrap();
    disk.status(&abs(r"C:\a\b")).unwrap();
    assert_eq!(disk.touched(), [r"C:\", r"C:\a", r"C:\a\b"]);
    disk.forget_touched();
    disk.status(&abs(r"C:\a\via\x")).unwrap();
    assert!(disk.touched().contains(&r"C:\other".to_owned()));
    disk.forget_touched();
    let held = hold(&disk, r"C:\a");
    disk.entry(&held, &name("b")).unwrap();
    assert!(disk.touched().contains(&r"C:\a\b".to_owned()));
}

#[test]
fn held_folders_cannot_be_renamed_or_removed() {
    let disk = MemoryDisk::new();
    disk.add_folders(r"C:\a\b\c").unwrap();
    let held = hold(&disk, r"C:\a\b");
    assert_eq!(
        disk.rename_entry(r"C:\a\b", r"C:\a\x"),
        Err(FsError::Refused)
    );
    // An ancestor of a held folder neither.
    assert_eq!(disk.remove_entry(r"C:\a"), Err(FsError::Refused));
    let child = disk.hold_child(&held, &name("c")).unwrap();
    assert_eq!(disk.held_path(&child).as_str(), r"C:\a\b\c");
    drop((held, child));
    disk.rename_entry(r"C:\a\b", r"C:\a\x").unwrap();
    assert!(disk.exists(r"C:\a\x\c"));
    // The identity changes nothing about what a hold expects.
    let entry = disk.status(&abs(r"C:\a\x")).unwrap().unwrap();
    disk.add_folders(r"C:\a\y").unwrap();
    assert!(matches!(
        disk.hold(&abs(r"C:\a\y"), &entry.witness.identity),
        Err(FsError::Changed)
    ));
}

#[test]
fn files_are_created_exclusively_and_replaced_through_their_handle() {
    let disk = MemoryDisk::new();
    disk.add_folders(r"C:\p").unwrap();
    disk.add_file(r"C:\p\alvo.txt", b"antigo").unwrap();
    let folder = hold(&disk, r"C:\p");
    assert!(matches!(
        disk.create(&folder, &name("ALVO.TXT"), b"x"),
        Err(FsError::Exists)
    ));
    let mut staged = disk.create(&folder, &name("t.tmp"), b"novo").unwrap();
    let witness = disk.staged_witness(&staged);
    assert_eq!(witness.size, 4);
    disk.replace(&folder, &mut staged, &name("alvo.txt"))
        .unwrap();
    drop(staged);
    assert_eq!(disk.file(r"C:\p\alvo.txt").unwrap(), b"novo");
    assert!(!disk.exists(r"C:\p\t.tmp"));
    let read = disk.read(&folder, &name("alvo.txt"), 10).unwrap().unwrap();
    assert!(read.witness.same_object(&witness));
    // Dropped before it is kept: deleted.
    drop(disk.create(&folder, &name("u.tmp"), b"x").unwrap());
    assert!(!disk.exists(r"C:\p\u.tmp"));
    let kept = disk.create(&folder, &name("v.txt"), b"v").unwrap();
    let kept = disk.keep(&folder, kept).unwrap();
    assert_eq!(kept.size, 1);
    assert!(disk.exists(r"C:\p\v.txt"));
    let discarded = disk.create(&folder, &name("w.tmp"), b"w").unwrap();
    assert!(disk.discard(discarded));
    // A read-only target refuses a replacement; the staged file can still be deleted.
    disk.set_read_only(r"C:\p\alvo.txt", true).unwrap();
    let mut staged = disk.create(&folder, &name("t2.tmp"), b"x").unwrap();
    assert_eq!(
        disk.replace(&folder, &mut staged, &name("alvo.txt")),
        Err(FsError::Refused)
    );
    assert!(disk.discard(staged));
    assert_eq!(disk.file(r"C:\p\alvo.txt").unwrap(), b"novo");
}

#[test]
fn reads_renames_and_removals_check_the_object() {
    let disk = MemoryDisk::new();
    disk.add_folders(r"C:\p\sub").unwrap();
    disk.add_file(r"C:\p\a.txt", b"abc").unwrap();
    disk.add_file(r"C:\p\b.txt", b"b").unwrap();
    disk.add_link(r"C:\p\link.txt", r"C:\p\a.txt").unwrap();
    disk.add_hard_link(r"C:\p\b.txt", r"C:\p\alias.txt")
        .unwrap();
    let folder = hold(&disk, r"C:\p");
    assert_eq!(disk.read(&folder, &name("missing"), 10), Ok(None));
    assert_eq!(
        disk.read(&folder, &name("a.txt"), 2).err(),
        Some(FsError::TooLarge)
    );
    assert_eq!(
        disk.read(&folder, &name("link.txt"), 10).err(),
        Some(FsError::Link)
    );
    assert_eq!(
        disk.read(&folder, &name("b.txt"), 10).err(),
        Some(FsError::HardLinked)
    );
    assert_eq!(
        disk.read(&folder, &name("sub"), 10).err(),
        Some(FsError::Kind)
    );
    let a = disk.read(&folder, &name("a.txt"), 3).unwrap().unwrap();
    assert_eq!(a.bytes, b"abc");
    // Another writer: the old witness no longer holds.
    disk.write_file(r"C:\p\a.txt", b"abcd").unwrap();
    assert_eq!(
        disk.rename(&folder, &name("a.txt"), &a.witness, &name("c.txt"), false),
        Err(FsError::Changed)
    );
    assert_eq!(
        disk.remove(&folder, &name("a.txt"), &a.witness),
        Err(FsError::Changed)
    );
    let a = disk.read(&folder, &name("a.txt"), 10).unwrap().unwrap();
    disk.add_file(r"C:\p\c.txt", b"c").unwrap();
    assert_eq!(
        disk.rename(&folder, &name("a.txt"), &a.witness, &name("c.txt"), false),
        Err(FsError::Exists)
    );
    disk.rename(&folder, &name("a.txt"), &a.witness, &name("c.txt"), true)
        .unwrap();
    assert_eq!(disk.file(r"C:\p\c.txt").unwrap(), b"abcd");
    let c = disk.entry(&folder, &name("c.txt")).unwrap().unwrap();
    assert!(c.witness.same_object(&a.witness));
    assert_eq!(
        disk.remove(&folder, &name("c.txt"), &a.witness),
        Err(FsError::Changed)
    );
    disk.remove(&folder, &name("c.txt"), &c.witness).unwrap();
    assert_eq!(
        disk.remove(&folder, &name("c.txt"), &c.witness),
        Err(FsError::Missing)
    );
}

#[test]
fn listings_stream_every_entry() {
    let disk = MemoryDisk::new();
    disk.add_folders(r"C:\big").unwrap();
    for index in 0..100_000 {
        disk.add_file(&format!(r"C:\big\f{index:06}.txt"), b"")
            .unwrap();
    }
    let folder = hold(&disk, r"C:\big");
    let mut listing = disk.list(&folder).unwrap();
    let first: Vec<_> = listing.by_ref().take(512).collect();
    assert_eq!(first.len(), 512);
    assert_eq!(
        first[0].as_ref().unwrap().name,
        ListedName::Text("f000000.txt".into())
    );
    assert_eq!(listing.count(), 100_000 - 512);
}

#[test]
fn faults_fail_a_step_or_end_the_process() {
    let disk = MemoryDisk::new();
    disk.add_folders(r"C:\p").unwrap();
    let folder = hold(&disk, r"C:\p");
    disk.fail(Step::Write, 1);
    assert!(disk.create(&folder, &name("a.tmp"), b"abcd").is_err());
    assert!(!disk.exists(r"C:\p\a.tmp"), "a failed write cleans up");
    assert!(!disk.killed());
    disk.kill(Step::Write, 2);
    assert!(disk.create(&folder, &name("b.tmp"), b"abcd").is_err());
    assert!(disk.killed());
    assert_eq!(disk.file(r"C:\p\b.tmp").unwrap(), b"ab", "half written");
    assert_eq!(disk.status(&abs(r"C:\p")), Err(FsError::Io));
    disk.revive();
    assert_eq!(disk.count(Step::Write), 0);
    assert!(disk.status(&abs(r"C:\p")).unwrap().is_some());
}
