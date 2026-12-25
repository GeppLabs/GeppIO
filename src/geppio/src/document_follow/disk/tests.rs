#![cfg(windows)]

use std::path::Path;

use super::*;
use crate::host_fs::asked::{note, noted};
use crate::testkit::in_place::in_place;
use crate::testkit::{Profile, run_command, set_created};

/// A folder with `src\notes.txt`, and the file as a document knows it.
struct Known {
    folder: Profile,
    path: String,
    evidence: Evidence,
}

impl Known {
    fn new() -> Self {
        let folder = Profile::create();
        let src = folder.0.join("src");
        std::fs::create_dir(&src).expect("a folder of the test");
        write(&src.join("notes.txt"), "alpha\n");
        let path = src.join("notes.txt").to_str().map(str::to_owned);
        let path = path.expect("a Unicode folder");
        let (evidence, _) = document_fs::read(&path).expect("the file of the test");
        Self {
            folder,
            path,
            evidence,
        }
    }

    fn look(&self) -> Seen {
        look(&self.path, (&self.evidence).into(), None)
    }

    fn read_again(&self) -> Reading {
        read_again(&self.path, self.evidence.parent_chain())
    }

    /// What [`read_again`] refuses with, or its text.
    fn refused(&self) -> Result<String, DocumentError> {
        match self.read_again() {
            Reading::Text(_, decoded) => Ok(decoded.text),
            Reading::Refused(code) => Err(code),
            Reading::Missing => panic!("the file is missing"),
            Reading::Unsettled => panic!("the read did not settle"),
        }
    }

    fn src(&self) -> std::path::PathBuf {
        self.folder.0.join("src")
    }
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).expect("a file of another program");
}

/// A status tells the file as it was read from any other, without its content.
#[test]
fn a_look_tells_a_changed_file_from_the_same_one() {
    let known = Known::new();
    assert_eq!(known.look(), Seen::Same);
    write(Path::new(&known.path), "alpha\nbeta\n");
    assert_eq!(known.look(), Seen::Different);
    std::fs::remove_file(&known.path).expect("the file of the test");
    assert_eq!(known.look(), Seen::Missing);
    std::fs::remove_dir(known.src()).expect("its folder");
    assert_eq!(known.look(), Seen::Missing, "nor its folder");
}

/// Another file with the same bytes, moved over the first, is different to a look, and the read
/// tells that its text is the same.
#[test]
fn a_file_with_the_same_bytes_is_read_once() {
    let known = Known::new();
    let incoming = known.src().join("incoming");
    write(&incoming, "alpha\n");
    std::fs::rename(&incoming, &known.path).expect("moved over the first");
    assert_eq!(known.look(), Seen::Different);
    let Reading::Text(evidence, _) = known.read_again() else {
        panic!("a text file of the same folder");
    };
    assert_eq!(evidence.bytes, known.evidence.bytes);
    assert_eq!(look(&known.path, (&evidence).into(), None), Seen::Same);
}

/// A save goes over the text that the document knows, also once the file was touched or another one
/// with that text took its place, and tells which file it replaced. It goes over nothing else: what
/// is there then stays.
#[test]
fn a_save_goes_over_the_known_text_and_no_other() {
    let known = Known::new();
    let path = Path::new(&known.path);
    let save = |text: &str| save_known(&known.evidence, text.as_bytes());
    let there = || std::fs::read_to_string(path).expect("the file of the test");
    // Its creation is another moment too: two writes can come within one step of the clock.
    let touches = || {
        write(path, "alpha\n");
        set_created(path);
    };
    let moves = || {
        let incoming = known.src().join("incoming");
        write(&incoming, "alpha\n");
        std::fs::rename(&incoming, path).expect("moved over the first");
    };
    for another in [&touches as &dyn Fn(), &moves] {
        another();
        assert_eq!(known.look(), Seen::Different);
        let Reading::Text(before, _) = known.read_again() else {
            panic!("a text file of the same folder");
        };
        let (saved, replaced) = save("mine\n").expect("the known text was there");
        assert_eq!(there(), "mine\n");
        assert_eq!(replaced, before.chain);
        assert_eq!(look(&known.path, (&saved).into(), None), Seen::Same);
    }
    let refused = |code, text: &str| {
        assert_eq!(save("mine\n").err(), Some(code), "{text}");
        assert_eq!(there(), text);
    };
    write(path, "outside\n");
    refused(DocumentError::Conflict, "outside\n");
    // The save that is made once more can be refused too, and says why.
    touches();
    run_command(&["attrib", "+R"], &[path]);
    refused(DocumentError::Write, "alpha\n");
    run_command(&["attrib", "-R"], &[path]);
    // The same text under two names: a save would leave the other one behind.
    let other = known.folder.0.join("other name");
    std::fs::hard_link(path, &other).expect("another name");
    refused(DocumentError::Unsupported, "alpha\n");
    std::fs::remove_file(&other).expect("the other name");
    // Another folder took the place of the document's, with a file of the same text, then a link to
    // that one.
    std::fs::rename(known.src(), known.folder.0.join("before")).expect("the folder goes");
    std::fs::create_dir(known.src()).expect("another folder");
    touches();
    refused(DocumentError::Conflict, "alpha\n");
    let moved = known.folder.0.join("moved");
    std::fs::rename(known.src(), &moved).expect("the other folder goes");
    run_command(&["mklink", "/J"], &[&known.src(), &moved]);
    refused(DocumentError::Unsupported, "alpha\n");
    std::fs::remove_dir(known.src()).expect("the junction");
}

/// The version that a tab asks about is told from the one the document knows and from any
/// other, and it is read again only when it is another one by then.
#[test]
fn a_look_knows_the_version_that_a_tab_asks_about() {
    let known = Known::new();
    let read = |text: &str| {
        write(Path::new(&known.path), text);
        let Reading::Text(evidence, _) = known.read_again() else {
            panic!("a text file of the same folder");
        };
        evidence
    };
    let asked = Version::from(&read("outside\n"));
    let look = || look(&known.path, (&known.evidence).into(), Some(asked));
    let parents = known.evidence.parent_chain();
    let again = || read_if_other(&known.path, asked, parents);
    assert_eq!(look(), Seen::Asked);
    assert!(again().is_none());
    write(Path::new(&known.path), "outside again\n");
    assert_eq!(look(), Seen::Different);
    let Some(Reading::Text(evidence, _)) = again() else {
        panic!("a text file of the same folder");
    };
    assert_eq!(evidence.bytes, b"outside again\n");
}

/// A file whose content is not on this computer is told apart before anything reads it.
#[test]
fn a_file_that_is_not_local_is_told_apart() {
    let known = Known::new();
    run_command(&["attrib", "+O"], &[Path::new(&known.path)]);
    assert_eq!(known.look(), Seen::NotLocal);
    run_command(&["attrib", "-O"], &[Path::new(&known.path)]);
    assert_eq!(known.look(), Seen::Different, "its change time moved");
}

/// Why a tab cannot show the file: what the person's own reload says of it.
#[test]
fn a_file_that_is_no_text_for_a_tab_is_refused() {
    let known = Known::new();
    let path = Path::new(&known.path);
    write(path, "alpha\0");
    assert_eq!(known.refused(), Err(DocumentError::Unsupported));
    let large = "x".repeat(geppio_fs::limits::DOCUMENT + 1);
    write(path, &large);
    assert_eq!(known.refused(), Err(DocumentError::Oversized));
    write(path, "beta\n");
    assert_eq!(known.refused(), Ok("beta\n".to_owned()));
}

/// The folder is another one, or a junction: what is at the path is not the document's file,
/// whatever it holds.
#[test]
fn a_file_of_another_folder_is_refused() {
    let known = Known::new();
    let (src, away) = (known.src(), known.folder.0.join("away"));
    std::fs::rename(&src, &away).expect("the folder moved");
    assert!(matches!(known.read_again(), Reading::Missing));
    std::fs::create_dir(&src).expect("another folder in its place");
    write(Path::new(&known.path), "beta\n");
    assert_eq!(known.refused(), Err(DocumentError::Conflict));
    std::fs::remove_dir_all(&src).expect("the other folder");
    run_command(&["mklink", "/J"], &[&src, &away]);
    assert_eq!(known.refused(), Err(DocumentError::Conflict));
    std::fs::remove_dir(&src).expect("the junction");
    std::fs::rename(&away, &src).expect("the folder moved back");
    assert_eq!(known.refused(), Ok("alpha\n".to_owned()));
}

/// The folder of the file, emptied, is made a junction in its place, which keeps its identity:
/// its chain is still the document's, and the link alone tells that it is not the folder.
#[test]
fn a_folder_made_a_junction_in_its_place_is_refused() {
    let known = Known::new();
    let (src, away) = (known.src(), known.folder.0.join("away"));
    std::fs::create_dir(&away).expect("a folder elsewhere");
    std::fs::rename(&known.path, away.join("notes.txt")).expect("the file, now there");
    let text = |path: &Path| path.to_str().expect("a Unicode folder").to_owned();
    let held = in_place(&text(&src), &text(&away));
    assert_eq!(known.refused(), Err(DocumentError::Conflict));
    drop(held);
    assert_eq!(known.refused(), Err(DocumentError::Conflict));
    std::fs::remove_dir(&src).expect("the junction");
}

/// The folder of the file becomes a link, to a folder without such a file and then to nothing.
/// The folders are asked from the drive down and no further than the link: what it leads to may
/// be on another machine, and is never asked.
#[test]
fn nothing_is_asked_of_what_a_link_leads_to() {
    let known = Known::new();
    let (src, away) = (known.src(), known.folder.0.join("away"));
    std::fs::rename(&src, &away).expect("the folder moved");
    assert_eq!(known.look(), Seen::Missing, "no folder and no link");
    assert!(gone(&known.path));
    let empty = known.folder.0.join("empty");
    std::fs::create_dir(&empty).expect("a folder elsewhere");
    run_command(&["mklink", "/J"], &[&src, &empty]);
    let link = src.to_str().expect("a Unicode folder");
    let mut down: Vec<&str> = paths::ancestors(link).map(|(folder, _)| folder).collect();
    down.reverse();
    for leads in ["to a folder", "to nothing"] {
        note();
        assert_eq!(known.look(), Seen::Different, "{leads}");
        assert_eq!(noted(), down, "{leads}");
        note();
        assert_eq!(known.refused(), Err(DocumentError::Conflict), "{leads}");
        assert_eq!(noted(), down, "{leads}");
        note();
        assert!(!gone(&known.path), "nobody knows, {leads}");
        assert_eq!(noted(), down, "{leads}");
        note();
        assert!(!is_folder(&known.path), "nobody knows, {leads}");
        assert_eq!(noted(), down, "{leads}");
        let _ = std::fs::remove_dir(&empty);
    }
    std::fs::remove_dir(&src).expect("the junction");
}

/// A link with the file's own name is no file that a tab opens, whatever it leads to.
#[test]
fn a_link_in_the_place_of_the_file_is_refused() {
    let known = Known::new();
    std::fs::remove_file(&known.path).expect("the file of the test");
    run_command(&["mklink", "/J"], &[Path::new(&known.path), &known.src()]);
    assert_eq!(known.look(), Seen::Different);
    assert_eq!(known.refused(), Err(DocumentError::Unsupported));
    std::fs::remove_dir(&known.path).expect("the junction");
}

/// While its writer keeps the file to itself, nothing is said of it.
#[test]
fn a_file_held_by_its_writer_does_not_settle() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let known = Known::new();
    let mut alone = std::fs::OpenOptions::new();
    let held = alone.write(true).share_mode(0).open(&known.path);
    let held = held.expect("the file, for its writer alone");
    assert!(matches!(known.read_again(), Reading::Unsettled));
    drop(held);
    assert_eq!(known.refused(), Ok("alpha\n".to_owned()));
}
