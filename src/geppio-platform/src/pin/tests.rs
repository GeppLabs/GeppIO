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

/// A removal deletes only the expected single-link regular file directly inside the pinned
/// folder, through its own handle.
#[test]
fn removals_check_the_file_on_its_own_handle() {
    let mut scratch = Scratch::new("remove");
    let folder = scratch.folder();
    let pin = pin_folder(&folder, file_identity(&folder).unwrap()).expect("pin");
    let (a, b) = (scratch.path("a.txt"), scratch.path("b.txt"));
    std::fs::write(&a, b"a").unwrap();
    std::fs::write(&b, b"b").unwrap();
    let (a_id, b_id) = (file_identity(&a).unwrap(), file_identity(&b).unwrap());
    // Another file's identity, a name that is not one bare component or a missing file:
    // nothing is deleted.
    assert_eq!(remove_in(&pin, "a.txt", b_id), RemoveOutcome::Denied);
    for name in [
        "",
        ".",
        "..",
        r"sub\a.txt",
        "sub/a.txt",
        "a.txt:x",
        "a\0.txt",
    ] {
        assert_eq!(remove_in(&pin, name, a_id), RemoveOutcome::Denied, "{name}");
    }
    assert_eq!(remove_in(&pin, "missing.txt", a_id), RemoveOutcome::Denied);
    assert_eq!(std::fs::read(&a).unwrap(), b"a");
    // A file held open without delete sharing is busy: refused.
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode_read_only()
        .open(&a)
        .unwrap();
    assert_eq!(remove_in(&pin, "a.txt", a_id), RemoveOutcome::Denied);
    drop(held);
    assert_eq!(remove_in(&pin, "a.txt", a_id), RemoveOutcome::Removed);
    assert!(std::fs::symlink_metadata(&a).is_err());
    // A hard-linked file is not removed.
    let alias = scratch.path("alias.txt");
    if std::fs::hard_link(&b, &alias).is_ok() {
        let linked = file_identity(&b).unwrap();
        assert_eq!(remove_in(&pin, "b.txt", linked), RemoveOutcome::Denied);
        std::fs::remove_file(&alias).unwrap();
    }
    // A folder and a junction are never removed.
    std::fs::create_dir(scratch.path("sub")).unwrap();
    let sub = file_identity(&scratch.path("sub")).unwrap();
    assert_eq!(remove_in(&pin, "sub", sub), RemoveOutcome::Denied);
    std::fs::create_dir(scratch.path("target")).unwrap();
    assert!(scratch.junction("link", "target"), "mklink /J must succeed");
    let link = file_identity(&scratch.path("link")).unwrap();
    assert_eq!(remove_in(&pin, "link", link), RemoveOutcome::Denied);
    assert!(std::fs::symlink_metadata(scratch.path("link")).is_ok());
}

/// A file outside the pinned folder, reached through a junction under it, is never removed.
#[test]
fn removals_stay_inside_the_pinned_folder() {
    let mut scratch = Scratch::new("remove-inside");
    for folder in ["real", "other"] {
        std::fs::create_dir(scratch.path(folder)).unwrap();
    }
    let outside = scratch.path(r"other\o.txt");
    std::fs::write(&outside, b"o").unwrap();
    let real = scratch.path("real");
    let pin = pin_folder(&real, file_identity(&real).unwrap()).expect("pin");
    assert!(
        scratch.junction(r"real\via", "other"),
        "mklink /J must succeed"
    );
    let outside_id = file_identity(&outside).unwrap();
    assert_eq!(remove_in(&pin, "o.txt", outside_id), RemoveOutcome::Denied);
    assert_eq!(std::fs::read(&outside).unwrap(), b"o");
}

/// A replacing rename by name replaces the target with the expected file; a read-only target
/// refuses and keeps both.
#[test]
fn replacing_renames_check_the_source_on_its_handle() {
    let scratch = Scratch::new("replace");
    let folder = scratch.folder();
    let pin = pin_folder(&folder, file_identity(&folder).unwrap()).expect("pin");
    let (staged, target) = (scratch.path("staged.tmp"), scratch.path("alvo.txt"));
    std::fs::write(&staged, b"novo").unwrap();
    std::fs::write(&target, b"antigo").unwrap();
    let (staged_id, target_id) = (
        file_identity(&staged).unwrap(),
        file_identity(&target).unwrap(),
    );
    assert_eq!(
        rename_replace(&pin, &staged, "alvo.txt", target_id),
        RenameOutcome::Denied
    );
    let mut permissions = std::fs::metadata(&target).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&target, permissions.clone()).unwrap();
    assert_eq!(
        rename_replace(&pin, &staged, "alvo.txt", staged_id),
        RenameOutcome::Denied
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"antigo");
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&target, permissions).unwrap();
    assert_eq!(
        rename_replace(&pin, &staged, "alvo.txt", staged_id),
        RenameOutcome::Moved
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"novo");
    assert_eq!(file_identity(&target), Some(staged_id));
    assert!(std::fs::symlink_metadata(&staged).is_err());
}

/// `OpenOptions` with read sharing only (no write or delete sharing).
trait ReadOnlySharing {
    fn share_mode_read_only(&mut self) -> &mut Self;
}

impl ReadOnlySharing for std::fs::OpenOptions {
    fn share_mode_read_only(&mut self) -> &mut Self {
        use std::os::windows::fs::OpenOptionsExt as _;
        // FILE_SHARE_READ.
        self.share_mode(0x1)
    }
}

/// A child's status and read answer only for an object directly inside the held folder: a
/// path re-pointed through a junction above it is refused, never answered.
#[test]
fn children_answer_only_from_inside_the_held_folder() {
    let mut scratch = Scratch::new("child-query");
    for folder in ["real", r"real\inner", "other", r"other\inner"] {
        std::fs::create_dir(scratch.path(folder)).unwrap();
    }
    std::fs::write(scratch.path(r"real\inner\a.txt"), b"real").unwrap();
    std::fs::write(scratch.path(r"other\inner\a.txt"), b"other").unwrap();
    assert!(scratch.junction("via", "real"), "mklink /J must succeed");
    let through = scratch.path(r"via\inner");
    let inner_id = file_identity(&through).unwrap();
    let held = pin_folder(&through, inner_id).expect("pin through the junction");
    assert_eq!(held.identity(), Some(inner_id));
    let name = held.volume_name().expect("a name");
    assert!(name.ends_with(r"\real\inner"), "{name}");
    assert!(held.named(&name.to_uppercase()));
    assert!(held.path_leads_here());
    let status = status_in(&held, "a.txt").unwrap().expect("a file");
    assert_eq!(status.size, 4);
    assert_eq!(status_in(&held, "missing.txt"), Ok(None));
    assert_eq!(status_in(&held, r"x\a.txt"), Err(ChildError::Failed));
    let mut read = String::new();
    std::io::Read::read_to_string(&mut open_read_in(&held, "a.txt").unwrap(), &mut read).unwrap();
    assert_eq!(read, "real");
    assert_eq!(
        open_read_in(&held, "missing.txt").err(),
        Some(ChildError::Missing)
    );
    // The junction above the held folder re-pointed: its path now leads elsewhere.
    assert!(scratch.unlink("via") && scratch.junction("via", "other"));
    assert!(!held.path_leads_here());
    assert_eq!(status_in(&held, "a.txt"), Err(ChildError::Elsewhere));
    assert_eq!(
        open_read_in(&held, "a.txt").err(),
        Some(ChildError::Elsewhere)
    );
}

/// Documents a fact the path authority relies on: on NTFS, a folder above a held folder (its
/// parent, and its parent's parent) cannot be renamed while the hold lasts, so a plain path
/// down to a held folder keeps leading to it. A junction above it is another matter (see
/// `children_answer_only_from_inside_the_held_folder`): the junction itself can be replaced.
#[test]
fn folders_above_a_held_folder_cannot_be_renamed() {
    let scratch = Scratch::new("above");
    std::fs::create_dir_all(scratch.path(r"a\b\c")).unwrap();
    let c = scratch.path(r"a\b\c");
    let held = pin_folder(&c, file_identity(&c).unwrap()).expect("pin");
    assert!(std::fs::rename(scratch.path(r"a\b"), scratch.path(r"a\x")).is_err());
    assert!(std::fs::rename(scratch.path("a"), scratch.path("y")).is_err());
    assert!(std::fs::rename(&c, scratch.path(r"a\b\z")).is_err());
    assert!(held.path_leads_here());
    drop(held);
    std::fs::rename(scratch.path("a"), scratch.path("y")).expect("free once released");
}
