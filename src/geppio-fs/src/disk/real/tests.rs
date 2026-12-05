#![cfg(windows)]
//! The real disk on Windows: objects answer for themselves, links and junctions are refused
//! where authority is checked, and writes go through held handles.
use super::*;
use crate::testing::Scratch;

fn name(text: &str) -> FileName {
    FileName::new(text).unwrap()
}

fn hold(path: &AbsPath) -> RealHeld {
    let entry = RealDisk.status(path).unwrap().expect("exists");
    RealDisk.hold(path, &entry.witness.identity).expect("hold")
}

#[test]
fn objects_answer_for_themselves() {
    let mut scratch = Scratch::new("status");
    std::fs::create_dir(scratch.text("real")).unwrap();
    std::fs::write(scratch.text(r"real\a.txt"), b"cinco").unwrap();
    assert!(scratch.junction("link", "real"), "mklink /J must succeed");
    let kind = |relative: &str| {
        RealDisk
            .status(&scratch.path(relative))
            .unwrap()
            .map(|entry| entry.kind)
    };
    assert_eq!(kind("real"), Some(Kind::Folder));
    assert_eq!(kind(r"real\a.txt"), Some(Kind::File));
    assert_eq!(kind("link"), Some(Kind::Link));
    assert_eq!(kind("missing"), None);
    assert_eq!(kind(r"missing\a.txt"), None);
    let file = RealDisk
        .status(&scratch.path(r"real\a.txt"))
        .unwrap()
        .unwrap();
    assert_eq!(file.witness.size, 5);
    assert_eq!(file.witness.identity.links, 1);
    // The canonical spelling follows the junction.
    let through = RealDisk.canonical(&scratch.path(r"link\a.txt")).unwrap();
    assert!(through.within(&scratch.path("real")), "{through}");
    assert_eq!(
        RealDisk.canonical(&scratch.path("missing")),
        Err(FsError::Missing)
    );
}

#[test]
fn junctions_are_never_held_or_read_through_a_held_folder() {
    let mut scratch = Scratch::new("junction");
    for folder in ["root", "outside"] {
        std::fs::create_dir(scratch.text(folder)).unwrap();
    }
    std::fs::write(scratch.text(r"outside\segredo.txt"), b"segredo").unwrap();
    assert!(
        scratch.junction(r"root\via", "outside"),
        "mklink /J must succeed"
    );
    let root = hold(&scratch.path("root"));
    // As a child: refused before anything behind it is opened.
    assert_eq!(
        RealDisk.hold_child(&root, &name("via")).err(),
        Some(FsError::Link)
    );
    assert_eq!(
        RealDisk.entry(&root, &name("via")).unwrap().unwrap().kind,
        Kind::Link
    );
    // As a path: never held.
    let link = scratch.path(r"root\via");
    let entry = RealDisk.status(&link).unwrap().unwrap();
    assert_eq!(
        RealDisk.hold(&link, &entry.witness.identity).err(),
        Some(FsError::Link)
    );
    // Creating, reading or removing through it is refused.
    assert_eq!(
        RealDisk.read(&root, &name("via"), 100).err(),
        Some(FsError::Link)
    );
    assert!(RealDisk.create_folder(&root, &name("via")).is_err());
    assert_eq!(
        std::fs::read(scratch.text(r"outside\segredo.txt")).unwrap(),
        b"segredo"
    );
}

/// A file symbolic link needs a privilege this machine may not hold: the test is ignored by
/// default (run it with `--ignored` where the privilege is held) and fails if it cannot
/// create the link, so it never passes without checking anything.
#[test]
#[ignore = "creates a file symbolic link: needs the privilege to create symbolic links"]
fn symbolic_links_are_never_read_or_replaced() {
    let scratch = Scratch::new("symlink");
    std::fs::create_dir(scratch.text("root")).unwrap();
    std::fs::write(scratch.text("segredo.txt"), b"segredo").unwrap();
    assert!(
        scratch.symlink(r"root\alvo.txt", "segredo.txt"),
        "the symbolic link could not be created"
    );
    let root = hold(&scratch.path("root"));
    assert_eq!(
        RealDisk.read(&root, &name("alvo.txt"), 100).err(),
        Some(FsError::Link)
    );
    let entry = RealDisk.entry(&root, &name("alvo.txt")).unwrap().unwrap();
    assert_eq!(entry.kind, Kind::Link);
    let mut staged = RealDisk.create(&root, &name("t.tmp"), b"novo").unwrap();
    // A replacement through the staged handle replaces the link itself, never its target;
    // `atomic::write` refuses a link before it gets there.
    RealDisk
        .replace(&root, &mut staged, &name("alvo.txt"))
        .unwrap();
    assert_eq!(
        std::fs::read(scratch.text("segredo.txt")).unwrap(),
        b"segredo"
    );
}

/// Whether the file system takes `.gıt` (a dotless ı) for `.git`. Found on the NTFS temp volume
/// of the development machine (2026-12-05): it does not; `.gıt` is created beside `.git` as a
/// different name. So an existing `.gıt` is not the Git folder ([`crate::name::is_git`]) and
/// stays shown, while a new name `.gıt` is refused ([`crate::name::created`]) in case another
/// file system folds `ı` to `I`. This test records the finding and checks the rule either way.
#[test]
fn a_dotless_git_name_exists_apart_and_is_refused_only_as_a_new_name() {
    let scratch = Scratch::new("gitname");
    std::fs::create_dir(scratch.text(".git")).unwrap();
    let same = match std::fs::create_dir(scratch.text(".gıt")) {
        Ok(()) => false,
        Err(error) => {
            assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists, "{error}");
            true
        }
    };
    let entries = std::fs::read_dir(scratch.root.as_str()).unwrap().count();
    assert_eq!(entries, if same { 1 } else { 2 });
    eprintln!("this file system takes .gıt for .git: {same}");
    assert!(!crate::name::is_git(".gıt") && crate::name::shown(".gıt").is_ok());
    assert!(crate::name::created(".gıt").is_err());
}

#[test]
fn a_write_to_a_name_deleted_moments_before_is_confirmed() {
    use crate::atomic::{Expect, Staging};
    let scratch = Scratch::new("tunnel");
    let folder = hold(&scratch.root);
    // The system gives the file renamed to this name the creation time of the one deleted
    // (name tunnelling): the write still knows its file by its index.
    std::fs::write(scratch.text("alvo.txt"), b"antigo").unwrap();
    std::fs::remove_file(scratch.text("alvo.txt")).unwrap();
    for bytes in [&b"novo"[..], b"outro"] {
        let written = crate::atomic::write(
            &RealDisk,
            &folder,
            &name("alvo.txt"),
            bytes,
            &Expect::Any,
            &Staging::Unique,
            16,
        );
        assert!(written.is_ok(), "{written:?}");
        assert_eq!(std::fs::read(scratch.text("alvo.txt")).unwrap(), bytes);
    }
}

#[test]
fn writes_go_through_held_handles() {
    let scratch = Scratch::new("write");
    let folder = hold(&scratch.root);
    std::fs::write(scratch.text("alvo.txt"), b"antigo").unwrap();
    assert_eq!(
        RealDisk.create(&folder, &name("alvo.txt"), b"x").err(),
        Some(FsError::Exists)
    );
    let mut staged = RealDisk.create(&folder, &name("t.tmp"), b"novo").unwrap();
    let witness = RealDisk.staged_witness(&staged);
    assert_eq!(witness.size, 4);
    // Held: nobody else can write it meanwhile.
    assert!(
        std::fs::OpenOptions::new()
            .write(true)
            .open(scratch.text("t.tmp"))
            .is_err()
    );
    RealDisk
        .replace(&folder, &mut staged, &name("alvo.txt"))
        .unwrap();
    drop(staged);
    let read = RealDisk
        .read(&folder, &name("alvo.txt"), 4)
        .unwrap()
        .unwrap();
    assert_eq!(read.bytes, b"novo");
    assert!(read.witness.same_object(&witness));
    assert_eq!(
        RealDisk.read(&folder, &name("alvo.txt"), 3).err(),
        Some(FsError::TooLarge)
    );
    // Dropped before it is kept: deleted through its handle.
    drop(RealDisk.create(&folder, &name("u.tmp"), b"x").unwrap());
    assert!(std::fs::symlink_metadata(scratch.text("u.tmp")).is_err());
    let kept = RealDisk.create(&folder, &name("v.txt"), b"v").unwrap();
    assert_eq!(RealDisk.keep(&folder, kept).unwrap().size, 1);
    // Renames and removals check the witness first.
    let v = RealDisk.entry(&folder, &name("v.txt")).unwrap().unwrap();
    assert_eq!(
        RealDisk.rename(
            &folder,
            &name("v.txt"),
            &read.witness,
            &name("w.txt"),
            false
        ),
        Err(FsError::Changed)
    );
    assert_eq!(
        RealDisk.rename(
            &folder,
            &name("v.txt"),
            &v.witness,
            &name("alvo.txt"),
            false
        ),
        Err(FsError::Exists)
    );
    RealDisk
        .rename(&folder, &name("v.txt"), &v.witness, &name("w.txt"), false)
        .unwrap();
    let w = RealDisk.entry(&folder, &name("w.txt")).unwrap().unwrap();
    assert!(w.witness.same_object(&v.witness));
    RealDisk
        .remove(&folder, &name("w.txt"), &w.witness)
        .unwrap();
    assert_eq!(
        RealDisk.remove(&folder, &name("w.txt"), &w.witness),
        Err(FsError::Missing)
    );
    // A hard-linked file is neither read nor removed.
    if std::fs::hard_link(scratch.text("alvo.txt"), scratch.text("alias.txt")).is_ok() {
        assert_eq!(
            RealDisk.read(&folder, &name("alvo.txt"), 10).err(),
            Some(FsError::HardLinked)
        );
    }
}

#[test]
fn held_folders_stay_put_and_children_are_created_inside() {
    let scratch = Scratch::new("held");
    std::fs::create_dir(scratch.text("a")).unwrap();
    let a = hold(&scratch.path("a"));
    assert!(std::fs::rename(scratch.text("a"), scratch.text("b")).is_err());
    RealDisk.create_folder(&a, &name("sub")).unwrap();
    assert_eq!(
        RealDisk.create_folder(&a, &name("sub")),
        Err(FsError::Exists)
    );
    let sub = RealDisk.hold_child(&a, &name("sub")).unwrap();
    assert_eq!(RealDisk.held_path(&sub), &scratch.path(r"a\sub"));
    assert_eq!(
        RealDisk.hold_child(&a, &name("missing")).err(),
        Some(FsError::Missing)
    );
    std::fs::write(scratch.text(r"a\f.txt"), b"x").unwrap();
    assert_eq!(
        RealDisk.hold_child(&a, &name("f.txt")).err(),
        Some(FsError::Kind)
    );
    let mut names: Vec<(String, Kind)> = RealDisk
        .list(&a)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            match entry.name {
                ListedName::Text(text) => (text, entry.kind),
                ListedName::Invalid => (String::new(), entry.kind),
            }
        })
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        names,
        [("f.txt".into(), Kind::File), ("sub".into(), Kind::Folder)]
    );
    assert_ne!(RealDisk.unique(), RealDisk.unique());
}

/// A held folder reached through a junction that is re-pointed afterwards: its entries,
/// reads and listing now resolve elsewhere and are refused, never answered from there.
#[test]
fn a_held_folder_whose_path_now_leads_elsewhere_answers_nothing() {
    let mut scratch = Scratch::new("elsewhere");
    for folder in ["real", r"real\inner", "other", r"other\inner"] {
        std::fs::create_dir(scratch.text(folder)).unwrap();
    }
    std::fs::write(scratch.text(r"real\inner\a.txt"), b"real").unwrap();
    std::fs::write(scratch.text(r"other\inner\a.txt"), b"other").unwrap();
    assert!(scratch.junction("via", "real"), "mklink /J must succeed");
    let held = hold(&scratch.path(r"via\inner"));
    let a = name("a.txt");
    assert_eq!(
        RealDisk.read(&held, &a, 64).unwrap().unwrap().bytes,
        b"real"
    );
    assert_eq!(RealDisk.list(&held).unwrap().count(), 1);
    assert!(
        scratch.unlink_and_point("via", "other"),
        "mklink /J must succeed"
    );
    assert_eq!(RealDisk.entry(&held, &a).err(), Some(FsError::Changed));
    assert_eq!(RealDisk.read(&held, &a, 64).err(), Some(FsError::Changed));
    assert!(matches!(RealDisk.list(&held), Err(FsError::Changed)));
    assert_eq!(
        std::fs::read(scratch.text(r"other\inner\a.txt")).unwrap(),
        b"other"
    );
}
