//! A folder that another program made a junction in its place. It is the same object, with the
//! identity it had, and the folder it is in goes on calling it a folder while that program keeps
//! it open: neither the identity nor a listing tells.
use super::*;
use crate::identity::{REPARSE_POINT, file_identity, file_status, name_surrogate};
use crate::tests::Scratch;

/// A folder with a file, an empty folder `in`, and a folder `out` with a file that is only
/// reached through a link.
fn scratch(tag: &str) -> Scratch {
    let scratch = Scratch::new(tag);
    std::fs::write(scratch.path("a.txt"), b"text").expect("a file");
    std::fs::create_dir(scratch.path("in")).expect("a folder");
    std::fs::create_dir(scratch.path("out")).expect("a folder");
    std::fs::write(scratch.path(r"out\outside.txt"), b"text").expect("a file");
    scratch
}

fn identity(path: &str) -> Identity {
    file_identity(path).expect("an object")
}

/// The next name of `listing`, as text.
fn named(listing: &mut FolderListing) -> Option<String> {
    let name = listing.next_name()?.expect("a name");
    Some(String::from_utf16(name).expect("text"))
}

/// The names in the folder that the path leads to, as the standard library lists it.
fn through(path: &str) -> Vec<String> {
    let entries = std::fs::read_dir(path).expect("a folder");
    let name = |entry: std::fs::DirEntry| entry.file_name().into_string().expect("text");
    entries
        .map(|entry| name(entry.expect("an entry")))
        .collect()
}

#[test]
fn a_folder_made_a_junction_in_its_place_is_not_listed() {
    let mut scratch = scratch("list-in-place");
    let folder = scratch.path("in");
    let own = identity(&folder);
    assert!(list_folder(&folder, own).is_ok(), "the control: a folder");
    let held = scratch.junction_in_place("in", "out");
    assert_eq!(identity(&folder), own, "the control: the same object");
    assert_eq!(through(&folder), ["outside.txt"], "the control: it leads");
    let refused = list_folder(&folder, own).err();
    assert_eq!(refused, Some(ListRefusal::NotAFolder));
    drop(held);
    let refused = list_folder(&folder, own).err();
    assert_eq!(
        refused,
        Some(ListRefusal::NotAFolder),
        "and after it closed"
    );
}

#[test]
fn an_entry_made_a_junction_in_its_place_answers_as_one() {
    let mut scratch = scratch("list-in-place-entry");
    let folder = scratch.path("in");
    let _held = scratch.junction_in_place("in", "out");
    let mut listing = list_folder(&scratch.folder(), identity(&scratch.folder())).expect("listed");
    assert_eq!(named(&mut listing).as_deref(), Some("a.txt"));
    assert!(matches!(listing.status(), Ok(Some(_))));
    assert_eq!(named(&mut listing).as_deref(), Some("in"));
    let late = listing.inner.attributes & REPARSE_POINT == 0;
    assert!(late, "the control: the folder it is in is late");
    let status = listing.status().expect("a status").expect("an entry");
    assert!(name_surrogate(status.reparse_tag));
    assert_eq!(file_status(&folder), Ok(Some(status)));
    assert_eq!(listing.opened(), 2, "a.txt, to compare, and the junction");
}

/// A listing that was open before stays on the folder that was: it was empty, and it leads
/// nowhere.
#[test]
fn a_listing_open_before_does_not_follow() {
    let mut scratch = scratch("list-in-place-open");
    let folder = scratch.path("in");
    let mut listing = list_folder(&folder, identity(&folder)).expect("listed");
    let _held = scratch.junction_in_place("in", "out");
    assert_eq!(through(&folder), ["outside.txt"], "the control: it leads");
    assert!(named(&mut listing).is_none());
}
