//! A folder of the list: what an inspection gives, what it refuses, and the bounds that a folder
//! of a file has too.

use super::*;

/// The refusal of the inspection itself, for a path or an object it does not take.
const REFUSED: Unlisted = Unlisted::Inspection(ExplorerError::Unsupported);

/// What is there now answers, never what a path or an entry says.
#[test]
fn an_inspection_gives_the_folder_that_is_there_now_and_nothing_else() {
    let path = r"C:\work\app";
    let chain = "7:11:11000/7:6:1000/7:5:1000";
    let disk = |kind| Disk { path, chain, kind };
    let found = Inspected::inspect(path, &mut disk(StatKind::Directory)).unwrap();
    assert_eq!(found.folder().path(), path);
    assert_eq!(found.folder().chain(), chain);
    // Another folder has taken the place of an entry's.
    let mut later = Disk {
        chain: "7:21:21000/7:6:1000/7:5:1000",
        ..disk(StatKind::Directory)
    };
    let now = Inspected::inspect(found.folder().path(), &mut later).unwrap();
    assert_ne!(now.folder().identity(), found.folder().identity());
    for kind in [StatKind::File, StatKind::Link, StatKind::Other] {
        let refused = Inspected::inspect(path, &mut disk(kind));
        assert_eq!(refused, Err(REFUSED), "{kind:?}");
        // What is above it is there, and a folder.
        let above = Inspected::inspect(r"C:\work", &mut disk(kind));
        assert!(above.is_ok(), "{kind:?}");
    }
    let nothing = Inspected::inspect(r"C:\work\web", &mut disk(StatKind::Directory));
    let gone = Unlisted::Inspection(ExplorerError::Unavailable);
    assert_eq!(nothing, Err(gone));
}

/// `C:\` and a folder name of each length, inside one another, of characters that take one
/// UTF-16 unit and three bytes.
fn path_of(names: &[usize]) -> String {
    let names: Vec<String> = names
        .iter()
        .map(|&units| "\u{20ac}".repeat(units))
        .collect();
    format!(r"C:\{}", names.join(r"\"))
}

#[test]
fn a_folder_past_the_bounds_is_not_listed() {
    let own = "7:11:11000";
    let at = |path: &str| inspected(path, &chain(path, own)).map(drop);
    let past = |bound| Err(Unlisted::Bounds(bound));
    // The longest path, the longest name and the longest chain, and one more of each.
    let longest = path_of(&[255, 255, 255, 253]);
    assert_eq!(units(&longest), PATH_UNITS);
    assert_eq!(at(&longest), Ok(()));
    assert_eq!(at(&path_of(&[255, 255, 255, 254])), past(Invalid::Path));
    assert_eq!(at(&path_of(&[1; CHAIN - 1])), Ok(()));
    assert_eq!(at(&path_of(&[1; CHAIN])), past(Invalid::Chain));
    let no_name = path_of(&[256]);
    assert_eq!(at(&no_name), Err(REFUSED));
    assert_eq!(Folder::new(&no_name, own), Err(Invalid::Path));
    // Units and not characters: 508 characters of two units each, in four names, and a last one.
    let wide = |last: &str| {
        let names = "\u{1f5bc}".repeat(127);
        format!(r"C:\{names}\{names}\{names}\{names}\a{last}")
    };
    assert_eq!(units(&wide("")), 1024);
    assert_eq!(at(&wide("")), Ok(()));
    assert_eq!(at(&wide("a")), past(Invalid::Path));
}

/// What a file can say and no inspection finds: a folder is refused by both.
#[test]
fn a_folder_of_a_file_is_one_an_inspection_could_have_found() {
    let own = "7:11:11000";
    // What no folder of the Explorer has: each one alone, in the folder or above it.
    for path in [
        "",
        "app",
        "C:",
        r"C:\work\",
        r"C:\work\..\app",
        "C:/work",
        r"\\server\share\app",
        r"\\?\C:\work",
        r"C:\work\app:stream",
        r"C:\work:stream\app",
        r"C:\work\app ",
        r"C:\work\app.",
        r"C:\work\con",
        r"C:\WORK~1\app",
        "C:\\work\\a\u{1}",
        "C:\\work\\a\u{7f}",
    ] {
        assert_eq!(Folder::new(path, own), Err(Invalid::Path), "{path:?}");
        assert_eq!(inspected(path, own), Err(REFUSED), "{path:?}");
    }
    let with = |chain: &str| Folder::new(r"C:\app", chain).map(drop);
    let volume = "18446744073709551615";
    let last = format!("{volume}:18446744073709551614:0/{volume}:5:1000");
    assert_eq!(with(&last), Ok(()));
    for chain in [
        "",
        "7:11:11000",
        "7:11:11000/7:6:1000/7:5:1000",
        "7:11:11000/",
        "7:11/7:5:1000",
        "7:11:11000:1/7:5:1000",
        "07:11:11000/7:5:1000",
        "+7:11:11000/7:5:1000",
        "18446744073709551616:11:11000/18446744073709551616:5:1000",
        "7:18446744073709551616:0/7:5:1000",
        "7:11:11000/7:5:x",
    ] {
        assert_eq!(with(chain), Err(Invalid::Chain), "{chain:?}");
    }
}

/// Two folders with one chain would pass for one, trust included.
#[test]
fn a_chain_that_cannot_tell_folders_apart_is_not_listed() {
    let with = |path: &str, chain: &str| inspected(path, chain).map(drop);
    let not_told = Err(Unlisted::Bounds(Invalid::Chain));
    for none in [0, u64::MAX] {
        for refused in [
            format!("7:{none}:0/7:2:0/7:1:0"),
            format!("7:3:0/7:{none}:0/7:1:0"),
        ] {
            assert_eq!(with(r"E:\a\b", &refused), not_told, "{refused}");
        }
        // The drive above a folder is told from another by its serial number. A drive that is the
        // project itself is one of those folders.
        let drive = format!("7:3:0/7:2:0/7:{none}:0");
        assert_eq!(with(r"E:\a\b", &drive), Ok(()), "{drive}");
        assert_eq!(with(r"E:\", &format!("7:{none}:0")), not_told, "{none}");
    }
    // A volume without a serial number, and folders of two volumes.
    for refused in [
        "0:3:0/0:2:0/0:1:0",
        "7:3:0/7:2:0/8:1:0",
        "7:3:0/8:2:0/7:1:0",
        "8:3:0/7:2:0/7:1:0",
    ] {
        assert_eq!(with(r"E:\a\b", refused), not_told, "{refused}");
    }
    assert_eq!(with(r"E:\", "0:1:0"), not_told);
    assert_eq!(with(r"E:\", "7:1:0"), Ok(()));
    assert_eq!(with(r"E:\a\b", "7:3:0/7:2:0/7:1:0"), Ok(()));
}
