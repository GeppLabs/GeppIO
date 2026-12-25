//! A file of the folder opened to read by its name there: what opens, that the folder alone answers
//! for it, and that a link in its place is not followed.
use std::fs;
use std::io::{Read as _, Write as _};
use std::os::windows::fs::OpenOptionsExt as _;

use super::*;
use crate::identity::{
    NOT_LOCAL, REPARSE_POINT, file_identity, file_status, handle_status, name_surrogate,
};
use crate::tests::{Scratch, set_offline};

fn open(path: &str) -> FolderListing {
    let own = file_identity(path).expect("a folder");
    list_folder(path, own).expect("this volume lists a folder by its handle")
}

fn text(mut file: File) -> String {
    let mut text = String::new();
    file.read_to_string(&mut text).expect("a file to read");
    text
}

/// The name goes to the file system as it is, also one that the system's path functions would
/// rewrite or take for a device.
#[test]
fn a_file_opens_by_its_name_in_the_folder_and_only_reads() {
    let scratch = Scratch::new("read");
    let longest = "n".repeat(255);
    let names = [
        "a.txt",
        "a\u{301} \u{20ac} \u{1f600}.txt",
        "aux.txt",
        "dot.",
        "space ",
        &longest,
    ];
    for name in names {
        fs::write(scratch.path(name), name).unwrap();
    }
    let folder = open(&scratch.folder());
    for name in names {
        let mut file = folder.open_read(name).expect("a file of the folder");
        let there = file_status(&scratch.path(name)).unwrap();
        assert_eq!(handle_status(&file), there, "{name}");
        assert!(file.write(b"x").is_err() && file.set_len(0).is_err());
        assert_eq!(text(file), name);
    }
    assert_eq!(folder.opened(), 0, "opened for no status");
}

/// The folder answers for itself: moved, and with another one in its place, it gives its own files.
/// By its name comes whatever has it at that moment, which the caller asks who it is.
#[test]
fn a_folder_gives_its_own_files_wherever_it_is() {
    let scratch = Scratch::new("read-moved");
    let write = |file: &str, text: &str| fs::write(scratch.path(file), text).unwrap();
    fs::create_dir(scratch.path("in")).unwrap();
    write(r"in\a.txt", "old");
    let folder = open(&scratch.path("in"));
    let read = |name| folder.open_read(name).map(text);
    assert_eq!(read("a.txt").as_deref(), Some("old"));
    fs::rename(scratch.path("in"), scratch.path("moved")).unwrap();
    fs::create_dir(scratch.path("in")).unwrap();
    write(r"in\a.txt", "new");
    write(r"in\b.txt", "new");
    assert_eq!(read("a.txt").as_deref(), Some("old"));
    assert_eq!(read("b.txt"), None, "a file of the other folder");
    fs::remove_file(scratch.path(r"moved\a.txt")).unwrap();
    assert_eq!(read("a.txt"), None, "it is gone");
    write(r"moved\a.txt", "another");
    assert_eq!(read("a.txt").as_deref(), Some("another"));
}

/// A name that is not one component would lead elsewhere, and what is not a file does not open.
#[test]
fn only_a_file_of_the_folder_opens() {
    let mut scratch = Scratch::new("read-names");
    fs::create_dir(scratch.path("in")).unwrap();
    for file in [r"in\a.txt", "z.txt", "z.txt:s"] {
        fs::write(scratch.path(file), "text").unwrap();
    }
    assert!(scratch.junction("junction", "in"), "mklink /J");
    let folder = open(&scratch.folder());
    assert!(folder.open_read("z.txt").is_some(), "the control");
    let far = "n".repeat(40_000);
    for name in [
        r"in\a.txt",
        "in/a.txt",
        r"junction\a.txt",
        r"\z.txt",
        r"in\..\z.txt",
        "z.txt:s",
        "z.txt::$DATA",
        "z.txt\0",
        ".",
        "..",
        "",
        "in",
        "junction",
        "missing",
        &far,
    ] {
        assert!(folder.open_read(name).is_none(), "{name:?}");
    }
}

/// The same object may have become a link in its place: its status says so before a byte is read.
#[test]
fn a_link_opens_as_itself() {
    let scratch = Scratch::new("read-link");
    for name in ["a.txt", "b.txt"] {
        fs::write(scratch.path(name), "text").unwrap();
    }
    let own = file_identity(&scratch.path("a.txt")).unwrap();
    scratch.link_in_place("a.txt");
    let through = fs::read(scratch.path("a.txt"));
    assert!(through.is_err(), "the control: a link, which leads nowhere");
    let folder = open(&scratch.folder());
    let itself = |name: &str| {
        let file = folder.open_read(name).expect("the link itself");
        let status = handle_status(&file).expect("a status");
        assert!(status.stamp.attributes & REPARSE_POINT != 0, "{name}");
        assert!(name_surrogate(status.reparse_tag), "{name}");
        status.stamp.identity
    };
    assert_eq!(itself("a.txt"), own, "still the same object");
    // A symbolic link needs a right that this machine may not give.
    let target = scratch.path("b.txt");
    if std::os::windows::fs::symlink_file(&target, scratch.path("link.txt")).is_ok() {
        assert_ne!(Some(itself("link.txt")), file_identity(&target));
    } else {
        // Past the capture of the tests' output, so it shows although the test passes.
        let _ = writeln!(
            std::io::stderr(),
            "the symbolic link was not checked (no right to make one here)"
        );
    }
}

/// A file whose content is kept elsewhere says so once it is open.
#[test]
fn a_file_kept_elsewhere_says_so_before_it_is_read() {
    let scratch = Scratch::new("read-offline");
    fs::write(scratch.path("a.txt"), "text").unwrap();
    set_offline(&scratch.plain("a.txt"));
    let file = open(&scratch.folder()).open_read("a.txt").expect("a file");
    let status = handle_status(&file).expect("a status");
    assert!(status.stamp.attributes & NOT_LOCAL != 0);
}

/// While a file is open here, other programs write to it, rename it and delete it; one that another
/// program keeps to itself does not open.
#[test]
fn an_open_file_keeps_nobody_out() {
    let scratch = Scratch::new("read-shared");
    let (path, moved) = (scratch.path("a.txt"), scratch.path("b.txt"));
    fs::write(&path, "text").unwrap();
    let folder = open(&scratch.folder());
    let mut alone = fs::File::options();
    let kept = alone.read(true).share_mode(0).open(&path).unwrap();
    assert!(folder.open_read("a.txt").is_none());
    drop(kept);
    let file = folder.open_read("a.txt").expect("a file of the folder");
    let mut more = fs::File::options().append(true).open(&path).unwrap();
    more.write_all(b" and more").unwrap();
    drop(more);
    fs::rename(&path, &moved).unwrap();
    fs::remove_file(&moved).unwrap();
    assert_eq!(text(file), "text and more");
}
