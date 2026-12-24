use super::*;

#[test]
fn paths_with_a_nul_are_refused_before_any_call() {
    assert_eq!(file_identity("C:\\a\0b"), None);
    assert_eq!(file_stamp("C:\\a\0"), None);
    assert_eq!(file_status("C:\\a\0"), Err(QueryFailed::Other));
}

/// A failure is a refusal of the object only when it is known to be about it. A machine without
/// memory, files or resources left and a device that fails say nothing about it.
#[cfg(windows)]
#[test]
fn only_a_failure_about_the_object_is_a_refusal() {
    for code in [5, 32, 1392, 1920] {
        assert_eq!(windows::why(code), QueryFailed::Refused, "{code}");
    }
    for code in [0, 1, 4, 8, 21, 23, 55, 1117, 1167, 1450] {
        assert_eq!(windows::why(code), QueryFailed::Other, "{code}");
    }
}

/// A status is one object's identity, stamp, size and reparse tag; a missing object (or a
/// missing folder on its way) is `None`, and a junction answers for itself.
#[cfg(windows)]
#[test]
fn a_status_describes_the_object_itself() {
    let mut scratch = crate::tests::Scratch::new("status");
    let file = scratch.path("a.txt");
    std::fs::write(&file, b"cinco").unwrap();
    let status = file_status(&file).unwrap().expect("a file");
    assert_eq!(status.size, 5);
    assert_eq!(status.reparse_tag, 0);
    assert_eq!(status.stamp, file_stamp(&file).unwrap());
    assert_eq!(status.stamp.attributes & (DIRECTORY | REPARSE_POINT), 0);
    let opened = std::fs::File::open(&file).unwrap();
    assert_eq!(handle_status(&opened), Some(status));
    drop(opened);
    // Content changes move the size and the change time; the identity stays.
    std::fs::write(&file, b"seis!!").unwrap();
    let changed = file_status(&file).unwrap().unwrap();
    assert_eq!(changed.size, 6);
    // The last write is the one the system's own listing tells, whatever time it was given.
    let listed = |path: &str| {
        std::os::windows::fs::MetadataExt::last_write_time(&std::fs::metadata(path).unwrap())
    };
    assert_eq!(changed.last_write, listed(&file));
    let past = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let writer = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
    writer.set_modified(past).unwrap();
    let given = handle_status(&writer).unwrap();
    assert_eq!(given.last_write, listed(&file));
    assert_eq!(
        given.last_write,
        (11_644_473_600 + 1_700_000_000) * 10_000_000
    );
    assert_ne!(given.stamp.change_time, given.last_write);
    drop(writer);
    assert_eq!(changed.stamp.identity, status.stamp.identity);
    assert_eq!(file_status(&scratch.path("missing.txt")), Ok(None));
    assert_eq!(file_status(&scratch.path(r"missing\a.txt")), Ok(None));
    let folder = file_status(&scratch.folder()).unwrap().unwrap();
    assert_ne!(folder.stamp.attributes & DIRECTORY, 0);
    std::fs::create_dir(scratch.path("target")).unwrap();
    assert!(scratch.junction("link", "target"), "mklink /J must succeed");
    let link = file_status(&scratch.path("link")).unwrap().unwrap();
    assert_ne!(link.stamp.attributes & REPARSE_POINT, 0);
    assert!(name_surrogate(link.reparse_tag), "{:#x}", link.reparse_tag);
    let target = file_status(&scratch.path("target")).unwrap().unwrap();
    assert_ne!(link.stamp.identity, target.stamp.identity);
}

#[test]
fn name_surrogates_are_the_tags_that_name_another_object() {
    // Symbolic links and mount points (junctions) name another object.
    assert!(name_surrogate(0xA000_000C));
    assert!(name_surrogate(0xA000_0003));
    // A cloud files placeholder does not.
    assert!(!name_surrogate(0x9000_001A));
}

#[cfg(windows)]
#[test]
fn identity_is_stable_and_missing_objects_have_none() {
    let dir = std::env::temp_dir();
    let dir = dir.to_str().expect("temp path").trim_end_matches('\\');
    let a = file_identity(dir).expect("temp identity");
    assert_eq!(file_identity(dir), Some(a));
    assert!(a.links >= 1);
    let missing = format!("{dir}\\geppio-identity-missing-7f3a");
    assert_eq!(file_identity(&missing), None);
    assert_eq!(file_stamp(&missing), None);
}

/// An open file keeps answering for itself after another file took its path.
#[cfg(windows)]
#[test]
fn a_handle_answers_for_the_file_it_opened() {
    let scratch = crate::tests::Scratch::new("identity");
    let (a, b) = (scratch.path("a.txt"), scratch.path("b.txt"));
    std::fs::write(&a, b"a").unwrap();
    std::fs::write(&b, b"b").unwrap();
    let file = std::fs::File::open(&a).unwrap();
    let id = handle_identity(&file).expect("handle identity");
    let stamp = handle_stamp(&file).expect("handle stamp");
    assert_eq!(file_identity(&a), Some(id));
    assert_eq!(file_stamp(&a), Some(stamp));
    assert_eq!(stamp.identity, id);
    assert_eq!(id.links, 1);
    drop(file);
    let file = std::fs::File::open(&a).unwrap();
    std::fs::rename(&a, scratch.path("moved.txt")).unwrap();
    std::fs::rename(&b, &a).unwrap();
    assert_eq!(handle_identity(&file), Some(id));
    assert_ne!(file_identity(&a), Some(id));
}

/// Documents what a witness can see of a write made through another handle that is still
/// open. Asserted: the new size is visible at once, before the writer closes, and the change
/// time never goes back. Observed on NTFS (not asserted, it depends on the system timer): the
/// change time moves with a write while the writer's handle is still open, not at its close,
/// but at the system timer's resolution, so writes within one tick (well under a millisecond
/// to about 16 ms, depending on the timer) show the same change time; a rewrite of the same
/// size within one tick leaves a witness (identity, attributes, change time, size) unchanged.
#[cfg(windows)]
#[test]
fn another_handle_sees_a_write_before_the_writer_closes() {
    use std::io::Write as _;
    let scratch = crate::tests::Scratch::new("change-time");
    let path = scratch.path("a.txt");
    std::fs::write(&path, b"0").unwrap();
    let before = file_status(&path).unwrap().unwrap();
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    let mut last = before;
    for size in 2..=4 {
        file.write_all(b"x").unwrap();
        let seen = file_status(&path).unwrap().unwrap();
        assert_eq!(seen.size, size, "the size moves before the writer closes");
        assert!(seen.stamp.change_time >= last.stamp.change_time);
        assert_eq!(seen.stamp.identity, before.stamp.identity);
        last = seen;
    }
    drop(file);
    let closed = file_status(&path).unwrap().unwrap();
    assert_eq!(closed.size, 4);
    assert!(closed.stamp.change_time >= last.stamp.change_time);
}
