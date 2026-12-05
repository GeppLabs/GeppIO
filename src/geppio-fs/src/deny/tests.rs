use super::*;
use crate::disk::memory::{MemoryDisk, Step};

const OWN: &str = r"C:\Users\x\AppData\Roaming\GeppLabs\GeppIO";

fn abs(text: &str) -> AbsPath {
    AbsPath::parse(text).unwrap()
}

fn setup() -> (MemoryDisk, DenySet) {
    let disk = MemoryDisk::new();
    disk.add_folders(OWN).unwrap();
    disk.add_folders(r"C:\Program Files\GeppIO").unwrap();
    disk.add_folders(r"C:\projetos\app").unwrap();
    disk.add_link(r"C:\projetos\atalho", OWN).unwrap();
    let mut deny = DenySet::new();
    deny.add(abs(OWN));
    deny.add(abs(r"C:\Program Files\GeppIO"));
    // Not there yet: denied once it appears.
    deny.add(abs(r"C:\plugins\store"));
    // Not even its volume is there.
    deny.add(abs(r"Z:\plugins"));
    (disk, deny)
}

fn overlaps(disk: &MemoryDisk, deny: &DenySet, path: &str) -> bool {
    deny.overlaps(disk, &abs(path)).unwrap()
}

#[test]
fn folders_are_denied_by_identity_in_both_directions() {
    let (disk, deny) = setup();
    assert!(!deny.is_empty());
    // The denied folder itself, under any spelling or route.
    assert!(overlaps(&disk, &deny, OWN));
    assert!(overlaps(
        &disk,
        &deny,
        r"c:\users\X\appdata\roaming\gepplabs\geppio"
    ));
    assert!(overlaps(&disk, &deny, r"C:\projetos\atalho"));
    // Inside it, and containing it.
    disk.add_folders(&format!(r"{OWN}\diagnostics")).unwrap();
    assert!(overlaps(&disk, &deny, &format!(r"{OWN}\diagnostics")));
    assert!(overlaps(&disk, &deny, r"C:\Users\x"));
    assert!(overlaps(&disk, &deny, r"C:\"));
    assert!(overlaps(&disk, &deny, r"C:\Program Files"));
    // Elsewhere.
    assert!(!overlaps(&disk, &deny, r"C:\projetos\app"));
    assert!(!overlaps(&disk, &deny, r"C:\projetos"));
    let own = chain_of(&disk, &abs(r"C:\Program Files\GeppIO")).unwrap();
    assert_eq!(deny.contains(&disk, &own[0]), Ok(true));
    assert_eq!(
        deny.contains(&disk, &own[1]),
        Ok(false),
        "an ancestor is not itself denied"
    );
    // A candidate that does not exist is an error, not a pass.
    assert_eq!(
        deny.overlaps(&disk, &abs(r"C:\missing")),
        Err(FsError::Missing)
    );
}

#[test]
fn a_denied_folder_is_denied_before_it_appears_and_after_it_is_created_again() {
    let (disk, deny) = setup();
    // `C:\plugins\store` is not there: a folder that would contain it is refused, a sibling
    // is not.
    disk.add_folders(r"C:\plugins\other").unwrap();
    assert!(overlaps(&disk, &deny, r"C:\plugins"));
    assert!(!overlaps(&disk, &deny, r"C:\plugins\other"));
    // It appears: itself and anything inside it are refused.
    disk.add_folders(r"C:\plugins\store\a").unwrap();
    assert!(overlaps(&disk, &deny, r"C:\plugins\store"));
    assert!(overlaps(&disk, &deny, r"C:\plugins\store\a"));
    // Deleted and created again: a new object, still denied by its location.
    disk.remove_entry(r"C:\plugins\store").unwrap();
    disk.add_folders(r"C:\plugins\store").unwrap();
    assert!(overlaps(&disk, &deny, r"C:\plugins\store"));
    let again = chain_of(&disk, &abs(r"C:\plugins\store")).unwrap();
    assert_eq!(deny.contains(&disk, &again[0]), Ok(true));
}

#[test]
fn a_folder_moved_away_is_followed_by_its_location() {
    let (disk, deny) = setup();
    disk.add_folders(r"C:\elsewhere").unwrap();
    disk.rename_entry(r"C:\Program Files\GeppIO", r"C:\elsewhere\renamed")
        .unwrap();
    // The location is denied, not the object that left it.
    assert!(!overlaps(&disk, &deny, r"C:\elsewhere\renamed"));
    disk.add_folders(r"C:\Program Files\GeppIO").unwrap();
    assert!(overlaps(&disk, &deny, r"C:\Program Files\GeppIO"));
}

#[test]
fn a_location_that_cannot_be_resolved_refuses() {
    let (disk, deny) = setup();
    disk.fail(Step::Canonical, disk.count(Step::Canonical) + 2);
    assert_eq!(
        deny.overlaps(&disk, &abs(r"C:\projetos\app")),
        Err(FsError::Io)
    );
    let mut empty = DenySet::new();
    assert!(empty.is_empty());
    empty.add(abs(OWN));
    empty.add(abs(OWN));
    assert_eq!(empty, {
        let mut one = DenySet::new();
        one.add(abs(OWN));
        one
    });
}
