use super::*;
use crate::fixtures::found_file;

const TOOL: &str = r"C:\Tools\tool.exe";
const LINK: &str = r"C:\Links\tool.exe";
const BATCH: &str = r"C:\Tools\tool.cmd";
const SCRIPT: &str = r"C:\Tools\lib\tool.js";

fn new(path: &str, shape: Shape, files: Vec<FoundFile>) -> Result<Found, Invalid> {
    Found::new(path.to_owned(), shape, files)
}

/// The program found at its own path, its file changed by `change`.
fn with(change: impl FnOnce(&mut FoundFile)) -> Result<Found, Invalid> {
    let mut file = found_file(Part::Program, TOOL);
    change(&mut file);
    new(TOOL, Shape::File, vec![file])
}

#[test]
fn each_shape_has_its_own_files_in_their_order() {
    let (program, script, batch) = (Part::Program, Part::Script, Part::Batch);
    let whole = [
        (Shape::File, TOOL, vec![program]),
        (Shape::Link, LINK, vec![program]),
        (Shape::Script, BATCH, vec![program, script, batch]),
        (Shape::Starter, BATCH, vec![program, batch]),
    ];
    let files = |parts: &[Part]| {
        let file = |part: &Part| {
            let path = match part {
                Part::Program => TOOL,
                Part::Script => SCRIPT,
                Part::Batch => BATCH,
            };
            found_file(*part, path)
        };
        parts.iter().map(file).collect::<Vec<_>>()
    };
    assert_eq!(whole.each_ref().map(|(shape, ..)| *shape), Shape::ALL);
    for (shape, path, parts) in &whole {
        let found = new(path, *shape, files(parts)).unwrap();
        assert_eq!((found.path(), found.shape()), (*path, *shape));
        assert_eq!(found.files(), files(parts));
        // A place that is not the one of its files, or of a link that is no other one.
        for other in [TOOL, LINK, BATCH, SCRIPT] {
            let fits = other == *path || (*shape == Shape::Link && other != TOOL);
            let read = new(other, *shape, files(parts));
            assert_eq!(read.is_ok(), fits, "{shape:?} at {other}");
        }
        // One less, one more, and in another order.
        let mut reversed = parts.clone();
        reversed.reverse();
        let more = [parts.as_slice(), &[batch]].concat();
        for wrong in [&parts[1..], more.as_slice(), reversed.as_slice()] {
            if wrong != parts.as_slice() {
                let refused = new(path, *shape, files(wrong));
                assert_eq!(refused, Err(Invalid::Found), "{shape:?} {wrong:?}");
            }
        }
    }
}

/// A path that Windows would read as another one, or that has no file, is not one that was found.
#[test]
fn a_path_is_a_place_below_a_drive() {
    let fits = format!(r"C:\{}\{}", "a".repeat(128), "b".repeat(127));
    let longer = format!("{fits}b");
    assert_eq!(fits.len(), PATH_UNITS);
    // A link's place and its program's are two, so each is refused for its own form.
    let link = |at: &str, file: &str| new(at, Shape::Link, vec![found_file(Part::Program, file)]);
    assert!(link(&fits, TOOL).is_ok() && link(LINK, &fits).is_ok());
    for path in [
        "",
        "tool.exe",
        r"\Tools\tool.exe",
        r"C:tool.exe",
        r"C:\",
        "C:/",
        "C:",
        r"\\server\share\tool.exe",
        r"\\?\C:\Tools\tool.exe",
        r"\\.\pipe\tool",
        "C:/Tools/tool.exe",
        r"C:\Tools\..\tool.exe",
        r"C:\Tools\\tool.exe",
        r"C:\Tools\",
        r"C:\Tools\tool.exe:other",
        r"C:\Tools\tool.exe ",
        r"C:\Tools\tool.exe.",
        r"C:\Tools\nul",
        "C:\\Tools\\a\nb.exe",
        longer.as_str(),
    ] {
        assert_eq!(link(path, TOOL), Err(Invalid::Found), "{path:?}");
        assert_eq!(link(LINK, path), Err(Invalid::Found), "a file at {path:?}");
        let refused = folder(path, "7:11:12", &["*.jsonl"], 2);
        assert_eq!(refused, Err(Invalid::Found), "a folder at {path:?}");
    }
}

#[test]
fn an_identity_is_three_numbers_as_they_are_written() {
    let greatest = [u64::MAX.to_string().as_str(); 3].join(":");
    for identity in ["0:0:1", "7:11:133000000000000000", greatest.as_str()] {
        assert!(
            with(|file| file.identity = identity.to_owned()).is_ok(),
            "{identity}"
        );
    }
    let beyond = format!("7:11:{}0", u64::MAX);
    for identity in [
        "",
        // No file's.
        "0:0:0",
        "7:11",
        "7:11:12:13",
        "7::12",
        "7:11:",
        "07:11:12",
        "+7:11:12",
        "7: 11:12",
        "7:b:12",
        "-7:11:12",
        beyond.as_str(),
    ] {
        let refused = with(|file| file.identity = identity.to_owned());
        assert_eq!(refused, Err(Invalid::Found), "{identity:?}");
        let refused = folder(r"C:\Kept", identity, &["*"], 0);
        assert_eq!(refused, Err(Invalid::Found), "a folder: {identity:?}");
    }
}

/// A log or a failed test would tell the name of the account, which most paths have in them.
#[test]
fn what_was_found_tells_no_place_no_identity_and_no_name_of_itself() {
    let path = r"C:\Users\somebody\tool.exe";
    let found = new(path, Shape::File, vec![found_file(Part::Program, path)]).unwrap();
    let signer = found.files()[0].signer.clone().unwrap();
    let kept = folder(r"C:\Users\somebody\Kept", "7:11:12", &["*.jsonl"], 2).unwrap();
    let said = [
        format!("{found:?}"),
        format!("{signer:?}"),
        format!("{kept:?}"),
    ]
    .concat();
    for private in ["somebody", "7:11", "Acme"] {
        assert!(!said.contains(private), "{private}: {said}");
    }
    assert!(said.contains("signed: true") && said.contains("*.jsonl"));
}

#[test]
fn a_file_has_a_size_and_a_signer_that_can_be_shown() {
    assert!(with(|file| file.signer = None).is_ok());
    assert!(with(|file| file.size = PROGRAM_BYTES).is_ok());
    assert_eq!(
        with(|file| file.size = PROGRAM_BYTES + 1),
        Err(Invalid::Found)
    );
    let signed = |name: &str| {
        with(|file| {
            if let Some(signer) = &mut file.signer {
                signer.name = name.to_owned();
            }
        })
    };
    assert!(signed(&"\u{20ac}".repeat(SIGNER_UNITS)).is_ok());
    let longer = "x".repeat(SIGNER_UNITS + 1);
    for name in ["", " Acme", "Acme\nInc.", "Ac\u{202e}me", longer.as_str()] {
        assert_eq!(signed(name), Err(Invalid::Found), "{name:?}");
    }
}

fn folder(path: &str, identity: &str, files: &[&str], depth: u8) -> Result<Folder, Invalid> {
    let files = files.iter().map(|one| (*one).to_owned()).collect();
    Folder::new(path.to_owned(), identity.to_owned(), files, depth)
}

#[test]
fn a_folder_says_which_names_are_read_and_how_deep() {
    let kept = |files: &[&str], depth: u8| folder(r"C:\Kept", "7:11:12", files, depth);
    let whole = kept(&["*.jsonl", "state.json"], DEPTH).unwrap();
    assert_eq!((whole.path(), whole.identity()), (r"C:\Kept", "7:11:12"));
    assert_eq!(
        (whole.files(), whole.depth()),
        (&["*.jsonl".to_owned(), "state.json".to_owned()][..], 8)
    );
    let longest = "a".repeat(PATTERN_BYTES);
    for one in ["*", "a*b", "a_b-c.d", longest.as_str()] {
        assert!(kept(&[one], 0).is_ok(), "{one}");
    }
    let longer = "a".repeat(PATTERN_BYTES + 1);
    for one in [
        "",
        "**",
        "*.*",
        "..",
        "a..b",
        r"a\b",
        "a/b",
        "C:a",
        "a?",
        "a b",
        "\u{e9}",
        longer.as_str(),
    ] {
        assert_eq!(kept(&["*", one], 0), Err(Invalid::Found), "{one:?}");
    }
    assert!(kept(&["*"; PATTERNS], 0).is_ok());
    for count in [0, PATTERNS + 1] {
        assert_eq!(kept(&vec!["*"; count], 0), Err(Invalid::Found), "{count}");
    }
    assert_eq!(kept(&["*"], DEPTH + 1), Err(Invalid::Found));
}
