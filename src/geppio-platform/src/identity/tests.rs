use super::*;

#[test]
fn paths_with_a_nul_are_refused_before_any_call() {
    assert_eq!(file_identity("C:\\a\0b"), None);
    assert_eq!(file_stamp("C:\\a\0"), None);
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
