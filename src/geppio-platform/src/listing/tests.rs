#![cfg(windows)]
use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::os::windows::fs::{FileTimesExt as _, OpenOptionsExt as _};
use std::path::Path;

use super::windows::{FileStatInformation, first_batch_refused, refused};
use super::*;
use crate::identity::{DIRECTORY, REPARSE_POINT, file_identity, file_status, name_surrogate};
use crate::tests::{Scratch, set_offline};

/// What a file system may answer instead of the truth.
type Lie = fn(FileStatInformation) -> FileStatInformation;

/// The statuses of a folder's entries, by name.
type Entries = BTreeMap<String, Status>;

/// The reparse tag of a symbolic link.
const SYMBOLIC_LINK: u32 = 0xA000_000C;

fn identity(path: &str) -> Identity {
    file_identity(path).expect("an object")
}

/// A listing of the folder at `path`, which is the folder it expects.
fn open(path: &str) -> FolderListing {
    list_folder(path, identity(path)).expect("this volume lists a folder by its handle")
}

/// The next name of `listing`, as text.
fn named(listing: &mut FolderListing) -> Option<String> {
    let name = listing.next_name()?.expect("a name");
    Some(String::from_utf16(name).expect("text"))
}

/// The status of the entry last named, which is there.
fn told(listing: &mut FolderListing) -> Status {
    listing.status().expect("a status").expect("an entry")
}

/// Every entry of `listing` not named yet; none is named twice.
fn rest(listing: &mut FolderListing) -> Entries {
    let mut entries = Entries::new();
    while let Some(name) = named(listing) {
        let status = told(listing);
        assert!(entries.insert(name.clone(), status).is_none(), "{name}");
    }
    entries
}

/// The status of each entry of the folder at `path`, opened as itself one at a time, with the
/// names of the standard library.
fn by_opens(path: &str) -> Entries {
    let entry = |entry: std::io::Result<fs::DirEntry>| {
        let entry = entry.expect("an entry");
        let path = entry.path();
        let status = file_status(path.to_str().expect("Unicode"));
        let name = entry.file_name().into_string().expect("text");
        (name, status.expect("a status").expect("an object"))
    };
    fs::read_dir(path).expect("a folder").map(entry).collect()
}

fn write(path: impl AsRef<Path>) {
    fs::write(path, b"text").expect("a file of the test");
}

/// Files in `folder`, numbered up to `count`.
fn files(folder: &str, count: usize) {
    for i in 0..count {
        write(Path::new(folder).join(format!("f{i:05}.txt")));
    }
}

#[test]
fn a_listing_gives_the_statuses_that_opens_give() {
    let scratch = Scratch::new("list");
    let folder = scratch.folder();
    // More than two batches of 64 KiB: an entry takes 128 bytes here.
    files(&folder, 1_100);
    // The first entry, the one that is compared, is a folder with an index of its own.
    fs::create_dir(scratch.path("0folder")).unwrap();
    files(&scratch.path("0folder"), 300);
    fs::create_dir(scratch.path("folder")).unwrap();
    write(scratch.path(r"folder\inside.txt"));
    let hidden = fs::File::options()
        .write(true)
        .create_new(true)
        .attributes(0x2)
        .open(scratch.path("hidden.txt"));
    drop(hidden.unwrap());
    write(scratch.path("fixed.txt"));
    let mut fixed = fs::metadata(scratch.path("fixed.txt"))
        .unwrap()
        .permissions();
    fixed.set_readonly(true);
    fs::set_permissions(scratch.path("fixed.txt"), fixed.clone()).unwrap();
    write(scratch.path("n"));
    let longest = "n".repeat(255);
    write(scratch.path(&longest));
    write(scratch.path("a\u{e7}\u{e3}o \u{4e2d} \u{1f600}.txt"));

    let mut listing = open(&folder);
    let entries = rest(&mut listing);
    assert_eq!(entries.len(), 1_107);
    assert!(entries.contains_key(&longest));
    assert_eq!(entries, by_opens(&folder), "every value of every entry");
    assert_eq!(listing.opened(), 1, "the first entry alone, to compare");
    // Nothing of a batch is left for the reader of the next answer.
    assert!(listing.inner.batch.bytes().iter().all(|byte| *byte == 0));
    assert!(listing.next_name().is_none(), "the end is the end");
    assert_eq!(listing.status(), Err(QueryFailed::Other), "of no entry");

    #[allow(clippy::permissions_set_readonly_false)]
    fixed.set_readonly(false);
    fs::set_permissions(scratch.path("fixed.txt"), fixed).unwrap();
}

#[test]
fn an_empty_folder_names_nothing_and_naming_opens_nothing() {
    let scratch = Scratch::new("list-empty");
    fs::create_dir(scratch.path("empty")).unwrap();
    let mut empty = open(&scratch.path("empty"));
    assert_eq!(
        empty.status(),
        Err(QueryFailed::Other),
        "no entry named yet"
    );
    assert!(empty.next_name().is_none());
    // Whoever lists decides which names to ask about: until then none is opened.
    let mut listing = open(&scratch.folder());
    assert_eq!(named(&mut listing).as_deref(), Some("empty"));
    assert!(named(&mut listing).is_none());
    assert_eq!(listing.opened(), 0);
}

#[test]
fn a_link_and_a_junction_answer_for_themselves() {
    let mut scratch = Scratch::new("list-links");
    write(scratch.path("a.txt"));
    fs::create_dir(scratch.path("target")).unwrap();
    // The junction is named first: it says nothing of how the volume answers.
    assert!(scratch.junction("0junction", "target"), "mklink /J");
    let link = std::os::windows::fs::symlink_file(scratch.path("a.txt"), scratch.path("link.txt"));
    if link.is_err() {
        // Past the capture of the tests' output, so it shows although the test passes.
        let _ = writeln!(
            std::io::stderr(),
            "the symbolic link was not checked (no right to make one here)"
        );
    }
    let links: &[(&str, &str)] = &[("0junction", "target"), ("link.txt", "a.txt")];
    let links = &links[..if link.is_ok() { 2 } else { 1 }];

    let mut listing = open(&scratch.folder());
    let entries = rest(&mut listing);
    assert_eq!(entries, by_opens(&scratch.folder()));
    for (link, target) in links {
        let status = entries[*link];
        assert!(status.stamp.attributes & REPARSE_POINT != 0, "{link}");
        assert!(name_surrogate(status.reparse_tag), "{link}");
        let target = entries[*target].stamp.identity;
        assert_ne!(status.stamp.identity, target, "{link} was followed");
    }
    assert_eq!(listing.opened(), links.len() + 1, "each link, and a.txt");
    if link.is_ok() {
        fs::remove_file(scratch.path("link.txt")).unwrap();
    }
}

#[test]
fn what_is_not_plainly_on_the_volume_is_left_to_an_open() {
    let scratch = Scratch::new("list-offline");
    let folder = scratch.path("folder");
    fs::create_dir(&folder).unwrap();
    files(&folder, 4);
    // The first is opened for being so, the second to compare, the last for being so.
    set_offline(&scratch.plain(r"folder\f00000.txt"));
    set_offline(&scratch.plain(r"folder\f00003.txt"));
    let mut listing = open(&folder);
    assert_eq!(rest(&mut listing), by_opens(&folder));
    assert_eq!(listing.opened(), 3);
    // A folder that is so may have to be filled by its program: it is not listed here.
    set_offline(&scratch.plain("folder"));
    let refused = list_folder(&folder, identity(&folder)).err();
    assert_eq!(refused, Some(ListRefusal::Unsupported));
}

#[test]
fn a_replaced_folder_is_refused() {
    let mut scratch = Scratch::new("list-replaced");
    let folder = scratch.path("folder");
    fs::create_dir(&folder).unwrap();
    let expected = identity(&folder);
    let refusal = |path: &str, expected| list_folder(path, expected).err();
    assert_eq!(refusal(&folder, expected), None);
    for other in [
        Identity {
            volume_serial: expected.volume_serial ^ 1,
            ..expected
        },
        Identity {
            file_index: expected.file_index + 1,
            ..expected
        },
        Identity {
            creation_time: expected.creation_time + 1,
            ..expected
        },
    ] {
        assert_eq!(refusal(&folder, other), Some(ListRefusal::Replaced));
    }
    // Another folder at its path.
    fs::rename(&folder, scratch.path("moved")).unwrap();
    fs::create_dir(&folder).unwrap();
    assert_eq!(refusal(&folder, expected), Some(ListRefusal::Replaced));
    assert_eq!(refusal(&scratch.path("moved"), expected), None);
    // A file, and a junction to the very folder that is expected.
    write(scratch.path("file"));
    assert!(scratch.junction("junction", "moved"), "mklink /J");
    for name in ["file", "junction"] {
        let path = scratch.path(name);
        for expected in [expected, identity(&path)] {
            let refused = refusal(&path, expected);
            assert_eq!(refused, Some(ListRefusal::NotAFolder), "{name}");
        }
    }
    for nothing in [scratch.path("missing"), format!("{folder}\0")] {
        let refused = refusal(&nothing, expected);
        assert_eq!(refused, Some(ListRefusal::Unavailable), "{nothing:?}");
    }
}

#[test]
fn a_listed_folder_can_be_renamed_and_deleted_meanwhile() {
    let scratch = Scratch::new("list-moved");
    let (folder, moved) = (scratch.path("folder"), scratch.path("moved"));
    fs::create_dir(&folder).unwrap();
    files(&folder, 1_000);
    let mut listing = open(&folder);
    let mut entries = Entries::new();
    let first = named(&mut listing).expect("an entry");
    entries.insert(first, told(&mut listing));
    // Renamed, and another folder with files of the same names in its place.
    fs::rename(&folder, &moved).expect("others may rename it");
    fs::create_dir(&folder).unwrap();
    files(&folder, 1_000);
    entries.extend(rest(&mut listing));
    assert_eq!(entries, by_opens(&moved), "the folder opened, not its path");
    let others = by_opens(&folder);
    assert!(entries.iter().all(|(name, status)| others[name] != *status));
    // Deleted: it ends.
    let mut listing = open(&moved);
    let first = named(&mut listing).expect("an entry");
    assert_eq!(told(&mut listing), entries[&first]);
    fs::remove_dir_all(&moved).expect("others may delete it");
    let mut left = 0;
    while let Some(Ok(_)) = listing.next_name() {
        left += 1;
        assert!(!matches!(listing.status(), Ok(Some(_))), "nothing is there");
    }
    assert!(left < 1_000);
    drop(listing);
    assert!(!Path::new(&moved).exists());
}

#[test]
fn an_entry_gone_before_its_status_is_none() {
    let scratch = Scratch::new("list-gone");
    for name in ["a", "b", "c", "d"] {
        write(scratch.path(name));
    }
    let mut listing = open(&scratch.folder());
    // The first, before anything is known of the volume.
    assert_eq!(named(&mut listing).as_deref(), Some("a"));
    fs::remove_file(scratch.path("a")).unwrap();
    assert_eq!(listing.status(), Ok(None));
    assert_eq!(named(&mut listing).as_deref(), Some("b"));
    let b = told(&mut listing);
    assert_eq!(file_status(&scratch.path("b")), Ok(Some(b)));
    assert_eq!(listing.opened(), 2, "a and b");
    // One that would be asked about by name.
    assert_eq!(named(&mut listing).as_deref(), Some("c"));
    fs::remove_file(scratch.path("c")).unwrap();
    assert_eq!(listing.status(), Ok(None));
    // One with another file in its place, which answers for itself.
    assert_eq!(named(&mut listing).as_deref(), Some("d"));
    let before = identity(&scratch.path("d"));
    write(scratch.path("e"));
    fs::rename(scratch.path("e"), scratch.path("d")).unwrap();
    let d = told(&mut listing);
    assert_ne!(d.stamp.identity.file_index, before.file_index);
    assert_eq!(file_status(&scratch.path("d")), Ok(Some(d)));
    assert_eq!(listing.opened(), 4, "c and d too, to be sure");
}

#[test]
fn a_file_with_two_links_says_so() {
    let scratch = Scratch::new("list-hard");
    // The first entry is opened: the others are not.
    for name in ["a", "b", "c"] {
        write(scratch.path(name));
    }
    fs::hard_link(scratch.path("b"), scratch.path("d")).expect("a second link");
    let mut listing = open(&scratch.folder());
    let entries = rest(&mut listing);
    assert_eq!(listing.opened(), 1);
    let links = |name: &str| entries[name].stamp.identity.links;
    assert_eq!(
        [links("a"), links("b"), links("c"), links("d")],
        [1, 2, 1, 2]
    );
    assert_eq!(entries["b"], entries["d"], "one file");
}

#[test]
fn a_creation_time_set_through_an_open_handle_is_seen() {
    let scratch = Scratch::new("list-created");
    for name in ["a", "b"] {
        write(scratch.path(name));
    }
    let old = identity(&scratch.path("b"));
    let mut handle = fs::File::options()
        .write(true)
        .open(scratch.path("b"))
        .unwrap();
    let years_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    handle
        .set_times(fs::FileTimes::new().set_created(years_ago))
        .unwrap();
    // The file grows too: its folder learns the new size when the handle closes, if not later.
    handle.write_all(&[b'x'; 1_000]).unwrap();
    let mut kept = fs::read_dir(scratch.folder()).expect("a folder");
    let kept = kept.find_map(|entry| entry.ok().filter(|entry| entry.file_name() == "b"));
    let kept = kept.expect("named").metadata().expect("as listed").len();
    assert_eq!(kept, 4, "the control: the folder's own value is late");
    let mut listing = open(&scratch.folder());
    let entries = rest(&mut listing);
    assert_eq!(listing.opened(), 1);
    let b = entries["b"];
    assert_ne!(b.stamp.identity.creation_time, old.creation_time);
    assert_eq!(b.size, 1_000);
    assert_eq!(file_status(&scratch.path("b")), Ok(Some(b)));
    drop(handle);
}

/// The entries of the folder at `path` when every answer about them is changed by `lie`, from
/// the first one on or after the first two, and how many of them were opened.
fn lied_to(path: &str, lie: Lie, from_the_first: bool) -> (Entries, usize) {
    let mut listing = open(path);
    let mut entries = Entries::new();
    if !from_the_first {
        for _ in 0..2 {
            let name = named(&mut listing).expect("an entry");
            entries.insert(name, told(&mut listing));
        }
        assert_eq!(listing.opened(), 1);
    }
    listing.inner.lie = Some(lie);
    entries.extend(rest(&mut listing));
    (entries, listing.opened())
}

/// [`lied_to`] about the first `count` entries alone: the others are answered as they are.
fn lied_to_the_first(path: &str, lie: Lie, count: usize) -> (Entries, usize) {
    let mut listing = open(path);
    let mut entries = Entries::new();
    listing.inner.lie = Some(lie);
    for _ in 0..count {
        let name = named(&mut listing).expect("an entry");
        entries.insert(name, told(&mut listing));
    }
    listing.inner.lie = None;
    entries.extend(rest(&mut listing));
    (entries, listing.opened())
}

/// The attributes and the tag of what stands at a path decide before its identity does, and a
/// folder that another program fills lists by its path.
#[test]
fn what_is_opened_is_the_folder_or_the_right_refusal() {
    const OFFLINE: u32 = 0x1000;
    const CLOUD: u32 = 0x9000_001A;
    const JUNCTION: u32 = 0xA000_0003;
    let scratch = Scratch::new("list-refused");
    let folder = file_status(&scratch.folder()).unwrap().expect("a folder");
    let own = folder.stamp.identity;
    let other = Identity {
        file_index: own.file_index + 1,
        ..own
    };
    let with = |attributes: u32, tag: u32| {
        let mut found = folder;
        found.stamp.attributes |= attributes;
        found.reparse_tag = tag;
        found
    };
    let mut file = folder;
    file.stamp.attributes &= !DIRECTORY;
    let cloud = with(REPARSE_POINT, CLOUD);
    let junction = with(REPARSE_POINT, JUNCTION);
    let symbolic = with(REPARSE_POINT, SYMBOLIC_LINK);
    use ListRefusal::{NotAFolder, Replaced, Unsupported};
    for (what, found, expected, answer) in [
        ("the folder", folder, own, None),
        ("a cloud folder", cloud, own, Some(Unsupported)),
        ("offline", with(OFFLINE, 0), own, Some(Unsupported)),
        ("a junction in its place", junction, own, Some(NotAFolder)),
        ("another junction", junction, other, Some(NotAFolder)),
        ("a symbolic link", symbolic, own, Some(NotAFolder)),
        ("a file", file, own, Some(NotAFolder)),
        ("another folder", folder, other, Some(Replaced)),
        ("another cloud folder", cloud, other, Some(Replaced)),
    ] {
        assert_eq!(refused(found, expected), answer, "{what}");
    }
    let more_links = Identity { links: 9, ..own };
    assert_eq!(refused(folder, more_links), None, "links are not compared");
}

/// A real symbolic link is refused like a junction. Making one needs a right this machine may not
/// give: the test is ignored by default (run it with `--ignored` where the right is given) and
/// fails if it cannot make the link.
#[test]
#[ignore = "creates a symbolic link to a folder: needs the privilege to create symbolic links"]
fn a_symbolic_link_is_not_listed() {
    let scratch = Scratch::new("list-symbolic");
    let (target, link) = (scratch.path("target"), scratch.path("link"));
    fs::create_dir(&target).unwrap();
    std::os::windows::fs::symlink_dir(&target, &link).unwrap();
    let found = file_status(&link).unwrap().expect("the link itself");
    let listed = list_folder(&link, found.stamp.identity).err();
    fs::remove_dir(&link).unwrap();
    assert_eq!(found.reparse_tag, SYMBOLIC_LINK);
    assert_eq!(listed, Some(ListRefusal::NotAFolder));
}

/// A file system that does not know the question lists by its path; any other failure is one.
#[test]
fn only_an_unknown_question_lists_by_the_path() {
    for code in [1, 50, 87, 124] {
        assert_eq!(
            first_batch_refused(code),
            ListRefusal::Unsupported,
            "{code}"
        );
    }
    for code in [2, 3, 5, 6, 21, 32, 59] {
        assert_eq!(
            first_batch_refused(code),
            ListRefusal::Unavailable,
            "{code}"
        );
    }
}

/// A file system that goes on giving batches that name nothing is refused, not read for ever.
#[test]
fn batches_that_name_nothing_end_as_a_failure() {
    let scratch = Scratch::new("list-nameless");
    let listed = |again: usize| {
        let mut listing = open(&scratch.folder());
        listing.inner.again = again;
        let first = listing.next_name().map(|name| name.map(|_| ()));
        (first, listing.next_name().is_none())
    };
    // One that gives one entry at a time names nothing twice.
    for again in [0, 1] {
        assert_eq!(listed(again), (None, true), "{again} more");
    }
    for again in [2, 1_000] {
        assert_eq!(
            listed(again),
            (Some(Err(QueryFailed::Other)), true),
            "{again} more"
        );
    }
}

/// A name that is not one component is never asked about or opened: it would lead elsewhere.
#[test]
fn a_name_that_leads_elsewhere_has_no_status() {
    let scratch = Scratch::new("list-names");
    fs::create_dir(scratch.path("in")).unwrap();
    write(scratch.path(r"in\a.txt"));
    write(scratch.path("z.txt"));
    let mut listing = open(&scratch.folder());
    assert_eq!(named(&mut listing).as_deref(), Some("in"));
    for name in [r"in\a.txt", "in/a.txt", "z.txt:s", "z.txt\0", ".", "..", ""] {
        listing.inner.name = name.encode_utf16().collect();
        assert_eq!(listing.status(), Err(QueryFailed::Other), "{name:?}");
    }
    assert_eq!(listing.opened(), 0);
}

#[test]
fn an_answer_that_is_not_an_open_s_is_not_used() {
    let scratch = Scratch::new("list-lies");
    let folder = scratch.folder();
    files(&folder, 9);
    fs::create_dir(scratch.path("folder")).unwrap();
    let truth = by_opens(&folder);
    assert_eq!(truth.len(), 10);
    assert_eq!(lied_to(&folder, |found| found, true), (truth.clone(), 1));
    // Seen in each answer by itself: every entry after the first two is opened.
    let odd: [(&str, Lie); 5] = [
        ("another file", |mut found| {
            found.file_id += 1;
            found
        }),
        ("a link", |mut found| {
            found.file_attributes |= REPARSE_POINT;
            found
        }),
        ("not plainly on the volume", |mut found| {
            found.file_attributes |= 0x40_0000;
            found
        }),
        ("no right to wait on it", |mut found| {
            found.effective_access &= !0x10_0000;
            found
        }),
        ("no right at all", |mut found| {
            found.effective_access = 0;
            found
        }),
    ];
    for (what, lie) in odd {
        assert_eq!(lied_to(&folder, lie, true), (truth.clone(), 10), "{what}");
        assert_eq!(lied_to(&folder, lie, false), (truth.clone(), 9), "{what}");
    }
    // Seen only beside an open: the first entry shows it, and the whole folder goes by opens.
    let wrong: [(&str, Lie); 5] = [
        ("an attribute that nobody knows", |mut found| {
            found.file_attributes |= 0x4000_0000;
            found
        }),
        ("a late creation time", |mut found| {
            found.creation_time -= 1;
            found
        }),
        ("no links", |mut found| {
            found.number_of_links = 0;
            found
        }),
        ("a folder for a file", |mut found| {
            found.file_attributes ^= DIRECTORY;
            found
        }),
        ("another size and no links", |mut found| {
            found.end_of_file += 1;
            found.number_of_links = 0;
            found
        }),
    ];
    for (what, lie) in wrong {
        assert_eq!(lied_to(&folder, lie, true), (truth.clone(), 10), "{what}");
        let once = lied_to_the_first(&folder, lie, 1);
        assert_eq!(once, (truth.clone(), 10), "{what}, once");
        // The limit of it: a volume whose first answer was an open's is taken at its word from
        // there on. Whoever uses an entry inspects it again.
        let (later, opened) = lied_to(&folder, lie, false);
        assert_eq!(opened, 1, "{what}, later");
        assert_ne!(later, truth, "{what}, later");
    }
    // An entry its volume has no number for: nothing tells whether an answer is about it.
    let none: [(u64, Lie); 2] = [
        (0, |mut found| {
            found.file_id = 0;
            found
        }),
        (u64::MAX, |mut found| {
            found.file_id = u64::MAX;
            found
        }),
    ];
    for (none, lie) in none {
        let mut listing = open(&folder);
        for _ in 0..2 {
            named(&mut listing).expect("an entry");
            told(&mut listing);
        }
        let name = named(&mut listing).expect("an entry");
        listing.inner.file_index = none;
        listing.inner.lie = Some(lie);
        assert_eq!(told(&mut listing), truth[&name]);
        assert_eq!(listing.opened(), 2, "{none}");
    }
}

/// The file system's own mark of a folder, which an answer by name may carry and an open's never
/// does, is no difference between the two, and no status has it.
#[test]
fn the_mark_a_volume_keeps_for_itself_is_no_attribute() {
    let scratch = Scratch::new("list-mark");
    let folder = scratch.folder();
    // The first entry, the one that is compared, is an empty folder.
    fs::create_dir(scratch.path("0folder")).unwrap();
    files(&folder, 3);
    fs::create_dir(scratch.path("folder")).unwrap();
    let marked: Lie = |mut found| {
        found.file_attributes |= 0x1000_0000;
        found
    };
    let truth = by_opens(&folder);
    assert_eq!(lied_to(&folder, |found| found, true), (truth.clone(), 1));
    assert_eq!(lied_to(&folder, marked, true), (truth.clone(), 1));
    assert_eq!(lied_to(&folder, marked, false), (truth, 1));
}

/// A program that writes to a file moves its size and its times between the two questions about
/// it: that says nothing of the volume, so the next ordinary entry is compared.
#[test]
fn a_file_written_between_the_two_questions_decides_nothing() {
    let scratch = Scratch::new("list-written");
    let folder = scratch.folder();
    files(&folder, 9);
    fs::create_dir(scratch.path("folder")).unwrap();
    let truth = by_opens(&folder);
    let writes: [(&str, Lie); 3] = [
        ("only the size", |mut found| {
            found.end_of_file += 1;
            found
        }),
        ("only the change time", |mut found| {
            found.change_time += 1;
            found
        }),
        ("only the last write", |mut found| {
            found.last_write_time += 1;
            found
        }),
    ];
    for (what, lie) in writes {
        // It never ends: every entry is opened, and each open holds.
        assert_eq!(lied_to(&folder, lie, true), (truth.clone(), 10), "{what}");
        // It was the first two: the third is compared, and the others are not opened.
        let twice = lied_to_the_first(&folder, lie, 2);
        assert_eq!(twice, (truth.clone(), 3), "{what}, twice");
    }
}

/// A file that nobody may open, until this is dropped: the test's folder can be removed then,
/// also after a failure.
struct Denied(String);

impl Denied {
    /// Everyone loses the right to wait on the file, which any open by path asks for.
    fn new(path: String) -> Self {
        let denied = Self(path);
        assert!(icacls(&denied.0, ["/deny", "*S-1-1-0:(S)"]), "icacls");
        denied
    }
}

impl Drop for Denied {
    fn drop(&mut self) {
        icacls(&self.0, ["/remove:d", "*S-1-1-0"]);
    }
}

/// Runs `icacls` on the file at `path`; whether it did what it was asked.
fn icacls(path: &str, change: [&str; 2]) -> bool {
    std::process::Command::new(crate::tests::system32("icacls.exe"))
        .arg(path)
        .args(change)
        .stdout(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// A file that no open can reach refuses here as it refuses an open, although the system
/// would tell its values by name.
#[test]
fn an_entry_that_may_not_be_opened_is_refused_as_by_an_open() {
    let scratch = Scratch::new("list-denied");
    for name in ["a", "b", "c"] {
        write(scratch.path(name));
    }
    let _denied = Denied::new(scratch.plain("b"));
    assert_eq!(
        file_status(&scratch.path("b")),
        Err(QueryFailed::Refused),
        "the control; a process that uses the right to back files up can open it"
    );
    let mut listing = open(&scratch.folder());
    let mut told = Vec::new();
    while let Some(name) = named(&mut listing) {
        told.push((name, listing.status().err()));
    }
    let expected = [("a", None), ("b", Some(QueryFailed::Refused)), ("c", None)];
    assert_eq!(
        told,
        expected.map(|(name, failed)| (name.to_owned(), failed))
    );
}
