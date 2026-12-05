#![cfg(windows)]

use super::*;
use crate::identity::file_identity;
use crate::tests::Scratch;

#[test]
fn renames_never_replace_and_check_the_identity_on_the_handle() {
    let scratch = Scratch::new("rename");
    let folder = scratch.folder();
    let (a, b, c) = (
        scratch.path("a.txt"),
        scratch.path("b.txt"),
        scratch.path("c.txt"),
    );
    std::fs::write(&a, b"a").unwrap();
    std::fs::write(&b, b"b").unwrap();
    let id = file_identity(&a).expect("identity");
    let pin = pin_folder(&folder, file_identity(&folder).unwrap()).expect("pin");
    // An existing destination is never replaced, in any case.
    assert_eq!(
        rename_no_replace(&pin, &a, "b.txt", id),
        RenameOutcome::Exists
    );
    assert_eq!(
        rename_no_replace(&pin, &a, "B.TXT", id),
        RenameOutcome::Exists
    );
    assert_eq!(std::fs::read(&b).unwrap(), b"b");
    // Another file's identity is refused before anything changes.
    let other = file_identity(&b).unwrap();
    assert_eq!(
        rename_no_replace(&pin, &a, "c.txt", other),
        RenameOutcome::Denied
    );
    assert!(std::fs::symlink_metadata(&c).is_err());
    // The new name is one bare component.
    for name in [
        "",
        ".",
        "..",
        r"sub\x.txt",
        "sub/x.txt",
        "x:stream",
        r"..\x.txt",
        "x\0.txt",
    ] {
        assert_eq!(
            rename_no_replace(&pin, &a, name, id),
            RenameOutcome::Denied,
            "{name}"
        );
    }
    // A source with a NUL is refused before any call.
    assert_eq!(
        rename_no_replace(&pin, &format!("{a}\0"), "d.txt", id),
        RenameOutcome::Denied
    );
    assert_eq!(
        rename_no_replace(&pin, &a, "c.txt", id),
        RenameOutcome::Moved
    );
    assert!(std::fs::symlink_metadata(&a).is_err());
    assert_eq!(file_identity(&c), Some(id));
    assert_eq!(
        rename_no_replace(&pin, &a, "d.txt", id),
        RenameOutcome::Denied
    );
    // A hard-linked file is not renamed.
    let link = scratch.path("link.txt");
    if std::fs::hard_link(&c, &link).is_ok() {
        let linked = file_identity(&c).unwrap();
        assert_eq!(linked.links, 2);
        assert_eq!(
            rename_no_replace(&pin, &c, "d.txt", linked),
            RenameOutcome::Denied
        );
    }
}

#[test]
fn pinned_files_are_exclusive_held_and_deleted_through_their_handle() {
    use std::io::Write as _;
    let scratch = Scratch::new("pinned");
    let folder = scratch.folder();
    let target = scratch.path("alvo.txt");
    std::fs::write(&target, b"antigo").unwrap();
    let pin = pin_folder(&folder, file_identity(&folder).unwrap()).expect("pin");
    // An existing name is never opened; a name that is not one bare component refuses.
    assert_eq!(
        create_in(&pin, "alvo.txt").err(),
        Some(CreateOutcome::Exists)
    );
    for name in ["", "..", r"sub\x.tmp", "x:stream", "x\0.tmp"] {
        assert_eq!(
            create_in(&pin, name).err(),
            Some(CreateOutcome::Denied),
            "{name}"
        );
    }
    // Dropped before it is kept: deleted through its handle.
    let temporary = scratch.path("t1.tmp");
    let staged = create_in(&pin, "t1.tmp").expect("create");
    staged.file().unwrap().write_all(b"novo").unwrap();
    assert_eq!(staged.identity().links, 1);
    // While held, nobody else can write, rename or delete it.
    assert!(
        std::fs::OpenOptions::new()
            .write(true)
            .open(&temporary)
            .is_err()
    );
    assert!(std::fs::rename(&temporary, scratch.path("t2.tmp")).is_err());
    assert_eq!(std::fs::read(&temporary).unwrap(), b"novo");
    drop(staged);
    assert!(std::fs::symlink_metadata(&temporary).is_err());
    // Renamed over the target through its own handle: the target is replaced and kept.
    let mut staged = create_in(&pin, "t3.tmp").expect("create");
    staged.file().unwrap().write_all(b"novo").unwrap();
    let identity = staged.identity();
    assert_eq!(
        staged.rename_replace(&pin, "alvo.txt"),
        RenameOutcome::Moved
    );
    staged.close();
    assert_eq!(std::fs::read(&target).unwrap(), b"novo");
    assert_eq!(file_identity(&target), Some(identity));
    assert!(std::fs::symlink_metadata(scratch.path("t3.tmp")).is_err());
    // A read-only target refuses; the temporary is then deleted when dropped.
    let mut permissions = std::fs::metadata(&target).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&target, permissions.clone()).unwrap();
    let mut staged = create_in(&pin, "t4.tmp").expect("create");
    assert_eq!(
        staged.rename_replace(&pin, "alvo.txt"),
        RenameOutcome::Denied
    );
    drop(staged);
    assert!(std::fs::symlink_metadata(scratch.path("t4.tmp")).is_err());
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&target, permissions).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"novo");
    // A discarded file is gone; a kept file stays.
    let staged = create_in(&pin, "t5.tmp").expect("create");
    assert!(staged.discard());
    assert!(std::fs::symlink_metadata(scratch.path("t5.tmp")).is_err());
    let mut kept = create_in(&pin, "novo.md").expect("create");
    kept.keep();
    kept.close();
    assert!(std::fs::symlink_metadata(scratch.path("novo.md")).is_ok());
}

/// The rename lands in the pinned folder; a source outside it is refused; a folder swapped
/// for a junction (or another folder) behind the same path is never pinned.
#[test]
fn renames_resolve_against_the_verified_parent_only() {
    let mut scratch = Scratch::new("parent");
    let (real, other) = (scratch.path("real"), scratch.path("other"));
    std::fs::create_dir(&real).unwrap();
    std::fs::create_dir(&other).unwrap();
    let (a, outside) = (scratch.path(r"real\a.txt"), scratch.path(r"other\o.txt"));
    std::fs::write(&a, b"a").unwrap();
    std::fs::write(&outside, b"o").unwrap();
    let (real_id, a_id) = (file_identity(&real).unwrap(), file_identity(&a).unwrap());
    let outside_id = file_identity(&outside).unwrap();
    let pin = pin_folder(&real, real_id).expect("pin");
    // A pinned folder cannot be renamed away meanwhile.
    assert!(std::fs::rename(&real, scratch.path("moved")).is_err());
    assert_eq!(
        rename_no_replace(&pin, &outside, "x.txt", outside_id),
        RenameOutcome::Denied
    );
    assert_eq!(
        rename_no_replace(&pin, &a, "b.txt", a_id),
        RenameOutcome::Moved
    );
    assert_eq!(
        std::fs::read(scratch.path(r"real\b.txt")).ok(),
        Some(b"a".to_vec())
    );
    assert!(std::fs::symlink_metadata(scratch.path(r"other\b.txt")).is_err());
    drop(pin);
    // Another identity at the path is refused.
    assert!(pin_folder(&other, real_id).is_none());
    // A file is never pinned as a folder.
    assert!(pin_folder(&scratch.path(r"real\b.txt"), a_id).is_none());
    // The folder swapped for a junction to another folder.
    std::fs::rename(&real, scratch.path("real-old")).unwrap();
    if scratch.junction("real", "other") {
        assert!(pin_folder(&real, real_id).is_none());
        let other_id = file_identity(&other).unwrap();
        assert!(pin_folder(&real, other_id).is_none());
    }
}

/// A chain of held folders stays anchored to its first one: a child is held only when its own
/// name is the held parent's name plus the child's, so a junction above the parent that is
/// re-pointed afterwards cannot redirect it.
#[test]
fn children_are_held_only_inside_the_held_parent() {
    let mut scratch = Scratch::new("child");
    for folder in [
        "real",
        r"real\inner",
        r"real\inner\sub",
        "other",
        r"other\inner",
        r"other\inner\sub",
    ] {
        std::fs::create_dir(scratch.path(folder)).unwrap();
    }
    std::fs::write(scratch.path(r"real\inner\file.txt"), b"x").unwrap();
    let inner = scratch.path(r"real\inner");
    let inner_id = file_identity(&inner).unwrap();
    let parent = pin_folder(&inner, inner_id).expect("pin");
    let child = pin_child(&parent, "sub").expect("child");
    let mut created = create_in(&child, "a.txt").expect("create");
    created.keep();
    created.close();
    assert!(std::fs::symlink_metadata(scratch.path(r"real\inner\sub\a.txt")).is_ok());
    // Not a child folder: a file, a missing name, a name that is not one bare component.
    for name in [
        "file.txt", "missing", "", "..", r"sub\x", "sub/x", "x:y", "s\0",
    ] {
        assert!(pin_child(&parent, name).is_none(), "{name}");
    }
    // A junction is never held.
    if scratch.junction(r"real\inner\link", "other") {
        assert!(pin_child(&parent, "link").is_none());
    }
    // A parent reached through a junction above it, re-pointed after the parent was held.
    if scratch.junction("via", "real") {
        let through = scratch.path(r"via\inner");
        let held = pin_folder(&through, inner_id).expect("pin through the junction");
        assert!(pin_child(&held, "sub").is_some());
        if scratch.unlink("via") && scratch.junction("via", "other") {
            assert!(
                pin_child(&held, "sub").is_none(),
                "a path that now resolves elsewhere is refused"
            );
            assert!(create_in(&held, "b.txt").is_err());
            assert!(std::fs::symlink_metadata(scratch.path(r"other\inner\b.txt")).is_err());
        }
    }
}

/// Names compare as the file system compares them: ignoring case by the system's ordinal
/// rules, on the raw UTF-16 units.
#[test]
fn names_compare_as_the_file_system_does() {
    use super::windows::same_name;
    let units = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
    assert!(same_name(&units("Alvo.TXT"), &units("alvo.txt")));
    assert!(same_name(
        &units("Proj/A\u{e7}\u{e3}o"),
        &units("proj/A\u{c7}\u{c3}O")
    ));
    assert!(!same_name(&units("a.txt"), &units("b.txt")));
    assert!(!same_name(&units("a"), &units("a ")));
    // Two names that differ only by an unpaired surrogate are different names.
    assert!(!same_name(&[0x61, 0xD800], &[0x61, 0xD801]));
    assert!(!same_name(&[0xDC00], &[0xDC01]));
    assert!(same_name(&[0x61, 0xD800], &[0x41, 0xD800]));
    // Sharp s and capital sharp s are different names for the file system.
    assert!(!same_name(&units("\u{df}"), &units("\u{1e9e}")));
}
