//! The programs of the grants file from one run to the next: whose they are comes from GeppIO's
//! own table, and what the policy of the moment forbids does not come back.

use super::*;
use crate::grants_file::program_tests::sample as with_programs;

/// The file on `disk`, read with the table of the tests.
fn pinned(disk: &MemoryDisk, tag: &str) -> GrantsFile<MemoryDisk> {
    grants(disk, tag).pinning(TABLE)
}

/// How many modes and grants `store` has.
fn held(store: &GrantStore) -> (usize, usize) {
    (store.advanced_modes().count(), store.grants().count())
}

/// The folder is not one of them: nothing asks for a folder yet, so no policy lets one be held.
#[test]
fn programs_survive_a_restart_under_a_policy_that_allows_them() {
    let refuses = Policy::open().denying(Capability::ProgramsRun);
    for (tag, policy, kept) in [
        ("programs-open", Policy::open(), (1, 2)),
        ("programs-denied", refuses, (1, 0)),
        ("programs-closed", Policy::closed(), (0, 0)),
    ] {
        let disk = disk(tag);
        let bytes = encode(&with_programs()).unwrap();
        disk.add_file(&file(tag), bytes.as_bytes()).unwrap();
        let file_ = pinned(&disk, tag);
        let store = file_.load(&[official(1)], &policy, now()).unwrap();
        assert_eq!(held(&store), kept, "{tag}");
        file_.save(&store).unwrap();
        let later = pinned(&disk, tag)
            .load(&[official(1)], &Policy::open(), now())
            .unwrap();
        assert_eq!(held(&later), kept, "{tag}, once saved");
    }
}

/// Without a test's table there is no official plugin: the file gives nothing and is kept.
#[test]
fn a_file_that_names_a_plugin_geppio_did_not_publish_is_kept_and_gives_nothing() {
    let tag = "programs-forged";
    let disk = disk(tag);
    let bytes = encode(&with_programs()).unwrap().into_bytes();
    disk.add_file(&file(tag), &bytes).unwrap();
    let file_ = grants(&disk, tag);
    let read = file_.load(&[official(1)], &Policy::open(), now());
    assert_eq!(
        read.map(|_| ()),
        Err(HostError::Invalid(Invalid::Publisher))
    );
    assert_eq!(file_.save(&GrantStore::new()), Err(HostError::NotLoaded));
    assert_eq!(disk.file(&file(tag)).unwrap(), bytes);
}
