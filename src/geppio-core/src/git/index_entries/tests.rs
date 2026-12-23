//! The reader of an index and the index written from it, on indexes Git made and on ones made to
//! break each rule.
use super::super::index::ordinary;
use super::super::index::tests::{
    SHA1_MANY_FILES, SHA1_UNCHECKED, SHA1_V2, SHA256_UNCHECKED, SHA256_V2, SHA256_V3_UNCHECKED,
    SHA256_V4_UNCHECKED, bytes, resum,
};
use super::super::limits::NODES;
use super::*;

const SHA1: ObjectFormat = ObjectFormat::Sha1;
const SHA256: ObjectFormat = ObjectFormat::Sha256;
/// Every index above, with its format.
const REAL: [(&str, ObjectFormat); 7] = [
    (SHA256_V2, SHA256),
    (SHA256_UNCHECKED, SHA256),
    (SHA256_V3_UNCHECKED, SHA256),
    (SHA256_V4_UNCHECKED, SHA256),
    (SHA1_V2, SHA1),
    (SHA1_UNCHECKED, SHA1),
    (SHA1_MANY_FILES, SHA1),
];
const REFUSED: Result<(), GitFailure> = Err(GitFailure::unsupported());

/// An entry to make an index of: its name, mode, stage and marks.
type Made<'a> = (&'a str, u32, u16, u16);
type Extension<'a> = (&'a [u8; 4], &'a [u8]);

/// How version 4 writes how much of the name before it an entry leaves out.
fn dropping(mut count: usize) -> Vec<u8> {
    let mut out = vec![(count & 0x7f) as u8];
    while count > 0x7f {
        count = (count >> 7) - 1;
        out.insert(0, (count & 0x7f) as u8 | 0x80);
    }
    out
}

/// An index of `version` with `entries` and `extensions`, as Git writes one.
fn made(
    format: ObjectFormat,
    version: u32,
    entries: &[Made<'_>],
    extensions: &[Extension<'_>],
) -> Vec<u8> {
    let mut out = b"DIRC".to_vec();
    out.extend(version.to_be_bytes());
    out.extend(u32::try_from(entries.len()).unwrap().to_be_bytes());
    let mut before = "";
    for (name, mode, stage, marks) in entries {
        let start = out.len();
        out.extend((1..=24).map(|byte| byte ^ 0x5a));
        out.extend(mode.to_be_bytes());
        out.extend([7; 12]);
        out.extend(vec![0xab; format.bytes()]);
        let length = u16::try_from(name.len().min(0xfff)).unwrap();
        let extended = if *marks == 0 { 0 } else { EXTENDED };
        out.extend((length | stage << 12 | extended).to_be_bytes());
        if *marks != 0 {
            out.extend(marks.to_be_bytes());
        }
        if version == 4 {
            let pairs = before.bytes().zip(name.bytes());
            let shared = pairs.take_while(|(a, b)| a == b).count();
            out.extend(dropping(before.len() - shared));
            out.extend(&name.as_bytes()[shared..]);
            out.push(0);
            before = name;
        } else {
            out.extend(name.as_bytes());
            out.resize(start + (out.len() - start + 1).next_multiple_of(8), 0);
        }
    }
    for (name, data) in extensions {
        out.extend(*name);
        out.extend(u32::try_from(data.len()).unwrap().to_be_bytes());
        out.extend(*data);
    }
    out.extend(vec![0; format.bytes()]);
    resum(&mut out, format);
    out
}

/// The index without its cache of trees, and that cache.
fn parted(index: &[u8], format: ObjectFormat) -> (Vec<u8>, Vec<u8>) {
    let end = index.len() - format.bytes();
    let at = (12..end).rfind(|&at| {
        let length = u32::try_from(end.saturating_sub(at + 8)).unwrap();
        index[at..].starts_with(&[&b"TREE"[..], &length.to_be_bytes()].concat())
    });
    let at = at.expect("a cache of trees");
    let mut without = [&index[..at], &vec![0; format.bytes()]].concat();
    resum(&mut without, format);
    (without, index[at + 8..end].to_vec())
}

fn plain(name: &str) -> Made<'_> {
    (name, 0o100_644, 0, 0)
}

fn read_all(bytes: &[u8], format: ObjectFormat) -> Result<Entries<'_>, GitFailure> {
    entries(bytes, format, NODES)
}

fn told(bytes: &[u8], format: ObjectFormat) -> Result<(), GitFailure> {
    read_all(bytes, format).map(drop)
}

/// Each entry as one line.
fn lines(entries: &Entries<'_>) -> Vec<String> {
    let line = |(entry, marks): (&Tracked, &u16)| {
        let Tracked {
            mode,
            name,
            stage,
            skipped,
        } = entry;
        format!("{mode} {stage} {marks:04x} {skipped} {name}")
    };
    entries
        .listed
        .iter()
        .zip(&entries.marks)
        .map(line)
        .collect()
}

/// What Git wrote is read, whatever its version, its checksum and its extensions; what is
/// written from it says the same, in version 2, or 3 with marks, with a checksum and no
/// extension but the cache of trees. An index of version 2 with nothing else comes out as it
/// was: the cache made of its entries is the one Git made.
#[test]
fn an_index_git_made_is_read_and_written() {
    let read = |hexed: &str, format| {
        let index = bytes(hexed);
        let entries = read_all(&index, format).unwrap();
        let written = entries.written();
        let again = read_all(&written, format).unwrap();
        assert_eq!(lines(&entries), lines(&again));
        let checksum = format.digest(&written[..written.len() - format.bytes()]);
        assert!(written.ends_with(&checksum));
        for (fixed, now) in entries.fixed.iter().zip(&again.fixed) {
            assert_eq!(fixed[..fixed.len() - 2], now[..now.len() - 2]);
        }
        (lines(&entries), written)
    };
    let two = ["100644 0 0000 false a.txt", "100644 0 0000 false b/c.txt"];
    for (index, format) in [(SHA256_V2, SHA256), (SHA1_V2, SHA1)] {
        assert_eq!(
            read(index, format),
            (two.map(str::to_owned).to_vec(), bytes(index))
        );
    }
    for (index, format) in [
        (SHA256_UNCHECKED, SHA256),
        (SHA1_UNCHECKED, SHA1),
        (SHA1_MANY_FILES, SHA1),
    ] {
        let (lines, written) = read(index, format);
        assert_eq!(lines, two);
        assert_eq!(written[7], 2);
    }
    let (lines, written) = read(SHA256_V3_UNCHECKED, SHA256);
    assert_eq!(lines, [two[0], "100644 0 2000 false b/c.txt"]);
    assert_eq!(written[7], 3);
    let (lines, written) = read(SHA256_V4_UNCHECKED, SHA256);
    assert_eq!(lines[2..], ["100644 0 0000 false b/d.txt"]);
    assert_eq!((lines.len(), written[7]), (3, 2));
}

/// Every version holds the same entries: conflicts, a submodule, a link, each mark, and names
/// around and past the length the flags can give.
#[test]
fn every_version_holds_the_same_entries() {
    let long = ["d"; 32].join("/") + &"e".repeat(200);
    let longer = format!("{}/x", "f".repeat(100)) + &"/g".repeat(30);
    let wide = ["\u{4e00}"; 8].map(|letter| letter.repeat(200)).join("/");
    let entries = [
        ("a", 0o100_755, 0, 0),
        ("b", 0o100_644, 1, 0),
        ("b", 0o100_644, 2, 0),
        ("b", 0o100_644, 3, SKIP),
        ("c/m", 0o160_000, 0, 0),
        ("c/\u{e9}\u{1f600}.txt", 0o120_000, 0, INTENDED),
        (&long, 0o100_644, 0, SKIP),
        (&longer, 0o100_644, 0, SKIP | INTENDED),
        // 4,807 bytes; the flags give 4,095.
        (&wide, 0o100_644, 0, 0),
    ];
    for format in ObjectFormat::ALL {
        let three = made(format, 3, &entries, &[]);
        let four = made(format, 4, &entries, &[]);
        let expected = [
            "100755 0 0000 false a".to_owned(),
            "100644 1 0000 false b".to_owned(),
            "100644 2 0000 false b".to_owned(),
            // Git shows a conflict, whatever its mark.
            "100644 3 4000 false b".to_owned(),
            "160000 0 0000 false c/m".to_owned(),
            "120000 0 2000 false c/\u{e9}\u{1f600}.txt".to_owned(),
            format!("100644 0 4000 true {long}"),
            format!("100644 0 6000 true {longer}"),
            format!("100644 0 0000 false {wide}"),
        ];
        for index in [&three, &four] {
            let entries = read_all(index, format).unwrap();
            assert_eq!(lines(&entries), expected);
            assert_eq!(parted(&entries.written(), format).0, three);
        }
    }
    // An entry Git was told to take for unchanged stays so.
    let mut index = made(SHA1, 2, &[plain("a")], &[]);
    index[12 + 60] |= 0x80;
    resum(&mut index, SHA1);
    let written = read_all(&index, SHA1).unwrap().written();
    assert_eq!(parted(&written, SHA1).0, index);
}

/// Where the entries of `index` end, and each of its extensions.
fn ends(index: &[u8], format: ObjectFormat) -> Vec<usize> {
    let mut at = index.len() - format.bytes();
    let mut ends = vec![at];
    let extensions: &[&[u8; 4]] = &[b"TREE", b"UNTR", b"IEOT", b"EOIE", b"REUC", b"FSMN"];
    while let Some(start) = (12..at).rev().find(|&start| {
        let name = index[start..].first_chunk::<4>();
        let length = index.get(start + 4..start + 8);
        let length = length.map(|four| u32::from_be_bytes(four.try_into().unwrap()));
        name.is_some_and(|name| extensions.contains(&name))
            && length.is_some_and(|length| start + 8 + length as usize == at)
    }) {
        at = start;
        ends.push(at);
    }
    ends
}

/// Whether a status offers the write of `index`, read as `entries`: as the write's own gate
/// answers.
fn offered(entries: &Entries<'_>, index: &[u8], format: ObjectFormat) -> bool {
    let offered = entries.ordinary(&Names::of(entries.listed()));
    assert_eq!(offered, ordinary(Some(index), format).is_ok(), "{index:?}");
    offered
}

/// A status offers Stage and Unstage for the indexes that the write takes, and for no other:
/// not with another version, an entry in conflict or with a mark, one that is no file or has no
/// object, two names that are one on the disk, a checksum left out, or an extension beside the
/// cache of trees.
#[test]
fn a_status_offers_what_the_write_takes() {
    let file = 0o100_644;
    let files = [
        ("Src/a.rs", 0o100_755, 0, 0),
        plain("Src/b/c.rs"),
        plain("a"),
    ];
    // 4,095 bytes, the most the flags can give.
    let most = ["\u{4e00}"; 6].map(|letter| letter.repeat(227)).join("/") + "aaaa";
    assert_eq!(most.len(), 4_095);
    let longer = format!("{most}a");
    let with = |entry: Made<'static>| {
        let mut entries = files.to_vec();
        entries.push(entry);
        entries.sort_by_key(|entry| entry.0);
        entries
    };
    for format in ObjectFormat::ALL {
        let read = |index: &[u8]| offered(&read_all(index, format).unwrap(), index, format);
        let of = |entries: &[Made<'_>]| read(&made(format, 2, entries, &[]));
        assert!(of(&files) && of(&[]) && of(&[plain(&most)]));
        assert!(read(&made(format, 2, &files, &[(b"TREE", b"x")])));
        assert!(!of(&[plain(&longer)]));
        for (case, entry) in [
            ("in conflict", ("b", file, 2, 0)),
            ("a link", ("b", 0o120_000, 0, 0)),
            ("a submodule", ("b", 0o160_000, 0, 0)),
            ("another spelling", ("A", file, 0, 0)),
            ("another spelling of a folder", ("src", file, 0, 0)),
            ("a folder's name", ("Src/b", file, 0, 0)),
        ] {
            assert!(!of(&with(entry)), "{case}");
        }
        for marks in [SKIP, INTENDED] {
            let index = made(format, 3, &with(("b", file, 0, marks)), &[]);
            assert!(!read(&index), "{marks}");
        }
        assert!(!read(&made(format, 4, &files, &[])));
        assert!(!read(&made(format, 2, &files, &[(b"REUC", b"")])));
        let index = made(format, 2, &files, &[]);
        let end = index.len() - format.bytes();
        let changed = |at: std::ops::Range<usize>, byte: u8| {
            let mut index = index.clone();
            index[at].fill(byte);
            resum(&mut index, format);
            read(&index)
        };
        let object = 12 + DETAILS;
        assert!(changed(object..object + 1, 0), "the control");
        assert!(!changed(object..object + format.bytes(), 0), "no object");
        assert!(!changed(
            object + format.bytes()..object + format.bytes() + 1,
            0x80
        ));
        let mut unchecked = index.clone();
        unchecked[end..].fill(0);
        assert!(!read(&unchecked));
    }
}

/// An index cut anywhere, with one byte changed anywhere, or with one more, is refused or read,
/// and one that is read says the same once written, and is offered to the write as the write's
/// own gate says. With its own checksum left in, or zeros that say nothing, the cut ones are
/// never taken for whole.
#[test]
fn a_cut_or_changed_index_never_panics() {
    let (mut read, mut kinds) = (0, [0, 0]);
    let mut check = |index: &[u8], format| {
        let Ok(entries) = read_all(index, format) else {
            return false;
        };
        read += 1;
        kinds[usize::from(offered(&entries, index, format))] += 1;
        let written = entries.written();
        assert_eq!(lines(&entries), lines(&read_all(&written, format).unwrap()));
        true
    };
    for (hexed, format) in REAL {
        let index = bytes(hexed);
        assert!(check(&index, format));
        let end = index.len() - format.bytes();
        for cut in 0..index.len() {
            assert!(!check(&index[..cut], format), "{cut}: {hexed}");
        }
        // Where the entries end, and after each extension, an index without the rest ends too.
        let ends = ends(&index, format);
        for at in 0..end {
            let mut cut = [&index[..at], &vec![0; format.bytes()]].concat();
            assert_eq!(check(&cut, format), ends.contains(&at), "{at}: {hexed}");
            if at > 12 {
                resum(&mut cut, format);
                assert_eq!(check(&cut, format), ends.contains(&at), "{at}: {hexed}");
            }
        }
        for at in 0..end {
            for change in [1, 0x40, 0x80, 0xff] {
                let mut changed = index.clone();
                changed[at] ^= change;
                resum(&mut changed, format);
                check(&changed, format);
            }
            let mut longer = index.clone();
            longer.insert(at, 0);
            resum(&mut longer, format);
            check(&longer, format);
        }
    }
    assert!(
        read > 1_000,
        "{read}: the file details are free, so most changes there are read"
    );
    assert!(kinds.iter().all(|&kind| kind > 100), "{kinds:?}");
}

/// Bytes that a claim of the file would have to be taken for: each is refused at once.
#[test]
fn what_an_index_claims_is_not_taken_for_granted() {
    for format in ObjectFormat::ALL {
        let index = made(format, 2, &[plain("aaa"), plain("bbb")], &[(b"TREE", b"")]);
        assert_eq!(told(&index, format), Ok(()), "the control");
        let changed = |at: usize, bytes: &[u8]| {
            let mut index = index.clone();
            index[at..at + bytes.len()].copy_from_slice(bytes);
            resum(&mut index, format);
            told(&index, format)
        };
        // More entries than there are, and than its bytes can hold, whatever the limit.
        assert_eq!(changed(8, &[0, 0, 0, 3]), REFUSED);
        assert_eq!(changed(8, &[0xff; 4]), REFUSED);
        assert_eq!(entries(&index, format, 2).map(drop), Ok(()));
        assert_eq!(
            entries(&index, format, 1).map(drop),
            Err(GitFailure::limit())
        );
        // An extension longer than what follows it, or shorter.
        let length = index.len() - format.bytes() - 4;
        assert_eq!(changed(length, &[0, 0, 0, 1]), REFUSED);
        assert_eq!(changed(length, &[0xff; 4]), REFUSED);
        let longer = made(format, 2, &[plain("a")], &[(b"TREE", b"1234567")]);
        let length = longer.len() - format.bytes() - 7 - 4;
        for claimed in [0, 6, 8] {
            let mut longer = longer.clone();
            longer[length + 3] = claimed;
            resum(&mut longer, format);
            assert_eq!(told(&longer, format), REFUSED, "{claimed}");
        }
        // The length of a name in its flags, and what stands after it.
        let name = 12 + DETAILS + format.bytes() + 2;
        assert_eq!(changed(name - 1, &[4]), REFUSED);
        assert_eq!(changed(name - 1, &[2]), REFUSED);
        assert_eq!(changed(name + 3, &[1]), REFUSED);
        assert_eq!(changed(name + 4, &[1]), REFUSED);
        assert_eq!(changed(name, &[0xff]), REFUSED, "not UTF-8");
    }
    // An entry of version 4 that drops more than the name before it has: by one, and by a
    // number that goes on without end.
    let four = made(SHA1, 4, &[plain("aa"), plain("ab")], &[]);
    let at = 12 + 62 + 1 + 3 + 62;
    assert_eq!((four[at], told(&four, SHA1)), (1, Ok(())), "the control");
    let leaving = |bytes: &[u8]| {
        let mut index = [&four[..at], bytes, b"b\0", &[0; 20]].concat();
        resum(&mut index, SHA1);
        told(&index, SHA1)
    };
    assert_eq!(leaving(&[1]), Ok(()), "the control");
    // Ten bytes that give 2 to the power of 70 and one more: what is left of it in 64 bits is 1.
    let past = [0xfe, 0xfe, 0xfe, 0xfe, 0xfe, 0xfe, 0xfe, 0xfe, 0xff, 1];
    for bytes in [
        &[3][..],
        &[0x7f],
        &[0x80, 0],
        &past,
        &[0xff; 12],
        &[0x80; 4000],
    ] {
        assert_eq!(leaving(bytes), REFUSED, "{bytes:?}");
    }
    // Two bytes give a number too: 128 letters dropped, and one kept.
    let name = format!("a{}", "b".repeat(128));
    let mut long = made(SHA1, 4, &[plain(&name)], &[]);
    long.truncate(long.len() - 20);
    long[11] = 2;
    let entry = [&long[12..12 + 60], &[0, 2], &[0x80, 0], b"c\0", &[0; 20]].concat();
    long.extend(entry);
    resum(&mut long, SHA1);
    let read = read_all(&long, SHA1).unwrap();
    assert_eq!(read.listed[1].name, "ac");
}

/// The entries' own rules: their order, what they may be and what they may be called.
#[test]
fn entries_out_of_order_or_out_of_the_ordinary_refuse() {
    let file = 0o100_644;
    let refused: [(&str, &[Made<'_>]); 22] = [
        ("out of order", &[plain("b"), plain("a")]),
        ("by its folder", &[plain("a/b"), plain("a-b")]),
        ("twice", &[plain("a"), plain("a")]),
        (
            "its conflict out of order",
            &[("a", file, 2, 0), ("a", file, 1, 0)],
        ),
        ("one side twice", &[("a", file, 2, 0), ("a", file, 2, 0)]),
        ("in conflict and not", &[plain("a"), ("a", file, 1, 0)]),
        ("not and in conflict", &[("a", file, 1, 0), plain("a")]),
        ("another mode", &[("a", 0o100_664, 0, 0)]),
        ("no mode", &[("a", 0, 0, 0)]),
        ("a folder", &[("a/", 0o040_000, 0, SKIP)]),
        ("an unknown mark", &[("a", file, 0, 0x8000)]),
        ("an unknown mark, beside one", &[("a", file, 0, SKIP | 1)]),
        ("no name", &[plain("")]),
        ("an empty part", &[plain("a//b")]),
        ("a folder's name", &[plain("a/")]),
        ("the root", &[plain("/a")]),
        ("up", &[plain("a/../b")]),
        ("metadata", &[plain("a/.git/b")]),
        ("a device", &[plain("nul.txt")]),
        ("a drive", &[plain("c:/a")]),
        ("a stream", &[plain("a.txt:x")]),
        ("a backslash", &[plain("a\\b")]),
    ];
    for (case, entries) in refused {
        for version in [3, 4] {
            for format in ObjectFormat::ALL {
                let index = made(format, version, entries, &[]);
                assert_eq!(told(&index, format), REFUSED, "{case}, version {version}");
            }
        }
    }
    let deep = |parts: usize| vec!["a"; parts].join("/");
    let long = |units: usize| "a".repeat(units);
    for (name, taken) in [
        (deep(32), true),
        (deep(33), false),
        (long(255), true),
        ("/".repeat(64 * 1024), false),
    ] {
        let index = made(SHA1, 2, &[plain(&name)], &[]);
        assert_eq!(told(&index, SHA1).is_ok(), taken, "{} letters", name.len());
    }
    // Marks need version 3.
    let mut two = made(SHA1, 3, &[("a", file, 0, SKIP)], &[]);
    assert_eq!(told(&two, SHA1), Ok(()));
    two[7] = 2;
    resum(&mut two, SHA1);
    assert_eq!(told(&two, SHA1), REFUSED);
}

/// The extensions Git may pass over are passed over and written no more; those it must
/// understand refuse, a split index's among them, but for the mark of a sparse one; none comes
/// twice, and there are not many.
#[test]
fn an_extension_git_must_understand_refuses() {
    let index = |extensions: &[Extension<'_>]| made(SHA1, 2, &[plain("a")], extensions);
    let bare = index(&[]);
    for name in [
        b"REUC", b"UNTR", b"FSMN", b"EOIE", b"IEOT", b"ZZZZ", b"Zzz\xff",
    ] {
        let index = index(&[(name, b"data")]);
        let written = read_all(&index, SHA1).unwrap().written();
        assert_eq!(parted(&written, SHA1).0, bare, "{name:?}");
        let twice = made(SHA1, 2, &[plain("a")], &[(name, b""), (name, b"")]);
        assert_eq!(told(&twice, SHA1), REFUSED, "{name:?}");
    }
    for name in [b"link", b"zzzz", b"tREE", b"\0\0\0\0", b"1AAA"] {
        assert_eq!(told(&index(&[(name, b"")]), SHA1), REFUSED, "{name:?}");
    }
    let many = |count: u8| {
        let names: Vec<[u8; 4]> = (0..count).map(|n| [b'Z', b'0', b'0', n]).collect();
        let extensions: Vec<Extension<'_>> = names.iter().map(|name| (name, &[][..])).collect();
        told(&index(&extensions), SHA1)
    };
    assert_eq!((many(32), many(33)), (Ok(()), REFUSED));
}

/// A sparse index's folder is told apart from a file, only where the index says it is sparse,
/// marked to be skipped and out of conflict; written, both stay.
#[test]
fn a_sparse_index_says_so() {
    let folder = 0o040_000;
    let index = |entries: &[Made<'_>], mark: &[Extension<'_>]| made(SHA256, 3, entries, mark);
    let sparse: &[Extension<'_>] = &[(b"sdir", b"")];
    let entries = [("a", 0o100_644, 0, 0), ("b/c/", folder, 0, SKIP)];
    let whole = index(&entries, sparse);
    let read = read_all(&whole, SHA256).unwrap();
    assert!(read.sparse());
    assert_eq!(lines(&read)[1], "040000 0 4000 true b/c/");
    assert_eq!(read.written(), whole);
    assert_eq!(told(&index(&entries, &[]), SHA256), REFUSED);
    assert_eq!(told(&index(&entries, &[(b"sdir", b"x")]), SHA256), REFUSED);
    for other in [
        ("b/c/", folder, 0, 0),
        ("b/c/", folder, 0, SKIP | INTENDED),
        ("b/c/", folder, 1, SKIP),
        ("b/c", folder, 0, SKIP),
        ("b/c/", 0o100_644, 0, SKIP),
        ("b//", folder, 0, SKIP),
        ("/", folder, 0, SKIP),
    ] {
        assert_eq!(told(&index(&[other], sparse), SHA256), REFUSED, "{other:?}");
    }
    let without = index(&[("a", 0o100_644, 0, SKIP)], sparse);
    assert!(read_all(&without, SHA256).unwrap().sparse());
}

/// All the names have a bound together, with the folders they are in, each folder once: at it
/// they are read, one byte past it is the limit. A small index of version 4 cannot pass it by
/// sharing letters, nor by a folder of many parts for each of its entries.
#[test]
fn names_past_the_bound_refuse() {
    let folder = "d".repeat(100);
    let names: Vec<String> = (0..100)
        .map(|n| format!("{folder}/{:02}/{n:03}", n / 10))
        .collect();
    let entries: Vec<Made<'_>> = names.iter().map(|name| plain(name)).collect();
    // Each name, the folder of all of them and the ten in it.
    let total = 100 * 107 + 100 + 10 * 103;
    for version in [2, 4] {
        let index = made(SHA1, version, &entries, &[]);
        let bounded = |names| read(&index, SHA1, NODES, names).map(drop);
        assert_eq!(bounded(total), Ok(()));
        assert_eq!(bounded(total - 1), Err(GitFailure::limit()), "{version}");
        assert_eq!(told(&index, SHA1), Ok(()));
    }
    // A folder of 1,400 bytes for each entry and thirty more below it.
    let shared = ["\u{4e00}"; 6].map(|letter| letter.repeat(78)).join("/");
    let deep = |n: usize| format!("{shared}/{n:05}{}", "/a".repeat(25));
    let names: Vec<String> = (0..1000).map(deep).collect();
    let entries: Vec<Made<'_>> = names.iter().map(|name| plain(name)).collect();
    let index = made(SHA1, 4, &entries, &[]);
    assert!(index.len() < 160_000, "{}", index.len());
    assert_eq!(told(&index, SHA1), Err(GitFailure::limit()));
}

/// The cache of trees is made of the entries: each folder with its number of entries, that of
/// the folders in it and the name of its tree, the shorter names first. One in which an entry
/// is in conflict or only intended has no tree, nor has any that holds it; one with the name of
/// an entry is not there. What the index brought in its place is not passed on, and a sparse
/// index gets none.
#[test]
fn the_cache_of_trees_is_made_of_the_entries() {
    let entries = [
        plain("a.txt"),
        ("bb-", 0o160_000, 0, 0),
        plain("bb/c/d.txt"),
        ("bb/e.txt", 0o100_755, 0, SKIP),
        ("bb0", 0o120_000, 0, 0),
        plain("f/g"),
    ];
    for format in ObjectFormat::ALL {
        // The content of a tree, and the tree's name.
        let tree = |rows: &[(&str, &str, &[u8])]| {
            let row = |(mode, name, object): &(&str, &str, &[u8])| {
                [mode.as_bytes(), b" ", name.as_bytes(), b"\0", object].concat()
            };
            let content: Vec<u8> = rows.iter().flat_map(row).collect();
            bytes(&format.object_name("tree", &content))
        };
        let object = vec![0xab; format.bytes()];
        let c = tree(&[("100644", "d.txt", &object)]);
        let b = tree(&[("40000", "c", &c), ("100755", "e.txt", &object)]);
        let f = tree(&[("100644", "g", &object)]);
        let root = tree(&[
            ("100644", "a.txt", &object),
            ("160000", "bb-", &object),
            ("40000", "bb", &b),
            ("120000", "bb0", &object),
            ("40000", "f", &f),
        ]);
        let cache = |index: &[u8]| {
            let written = read_all(index, format).unwrap().written();
            parted(&written, format).1
        };
        let held = |name: &str, counts: &str, object: &[u8]| {
            [name.as_bytes(), b"\0", counts.as_bytes(), b"\n", object].concat()
        };
        let expected = [
            held("", "6 2", &root),
            held("f", "1 0", &f),
            held("bb", "2 1", &b),
            held("c", "1 0", &c),
        ];
        let index = made(format, 3, &entries, &[]);
        assert_eq!(cache(&index), expected.concat());
        for brought in [&b"\0-1 0\n"[..], b"", b"lixo"] {
            let index = made(format, 3, &entries, &[(b"TREE", brought)]);
            assert_eq!(cache(&index), expected.concat());
        }
        let without = [
            held("", "-1 2", b""),
            held("f", "1 0", &f),
            held("bb", "-1 1", b""),
            held("c", "-1 0", b""),
        ];
        for (stage, marks) in [(0, INTENDED), (2, 0), (3, SKIP)] {
            let mut entries = entries;
            entries[2] = ("bb/c/d.txt", 0o100_644, stage, marks);
            let index = made(format, 3, &entries, &[]);
            assert_eq!(cache(&index), without.concat(), "{stage}, {marks}");
        }
        for stage in [0, 3] {
            let mut same = entries.to_vec();
            same.insert(1, ("bb", 0o100_644, stage, 0));
            let index = made(format, 3, &same, &[]);
            let expected = [held("", "-1 1", b""), held("f", "1 0", &f)];
            assert_eq!(cache(&index), expected.concat(), "{stage}");
        }
        let deeper = [&entries[..], &[plain("f/g/h")]].concat();
        let expected = [
            held("", "-1 2", b""),
            held("f", "-1 0", b""),
            held("bb", "2 1", &b),
            held("c", "1 0", &c),
        ];
        let index = made(format, 3, &deeper, &[]);
        assert_eq!(cache(&index), expected.concat());
        let sparse = made(format, 3, &entries, &[(b"TREE", b""), (b"sdir", b"")]);
        let written = read_all(&sparse, format).unwrap().written();
        assert_eq!(written, made(format, 3, &entries, &[(b"sdir", b"")]));
        let none = made(format, 2, &[], &[(b"TREE", b"lixo")]);
        let written = read_all(&none, format).unwrap().written();
        assert_eq!(written, made(format, 2, &[], &[]));
    }
}

/// An entry that says it has marks and has none is written without them, in version 2.
#[test]
fn an_entry_without_marks_loses_their_place() {
    for format in ObjectFormat::ALL {
        let mut index = made(format, 3, &[("a", 0o100_644, 0, SKIP)], &[]);
        let marks = 12 + DETAILS + format.bytes() + 2;
        assert_eq!(index[marks..marks + 2], SKIP.to_be_bytes());
        index[marks..marks + 2].fill(0);
        resum(&mut index, format);
        let written = read_all(&index, format).unwrap().written();
        let expected = made(format, 2, &[plain("a")], &[]);
        assert_eq!(parted(&written, format).0, expected);
    }
}

/// A submodule is marked in the index written, and nothing else is.
#[test]
fn only_a_submodule_is_closed() {
    let module = 0o160_000;
    let entries = [
        plain("a"),
        ("b", module, 1, 0),
        ("m", module, 0, 0),
        ("n", module, 0, 0),
    ];
    let index = made(SHA1, 2, &entries, &[]);
    let read = read_all(&index, SHA1).unwrap();
    let closing = |names: &[&str]| {
        let written = read.written_closing(names);
        written.map(|written| parted(&written, SHA1).0)
    };
    assert_eq!(closing(&[]), Some(index.clone()));
    for other in ["a", "b", "c", "M", ""] {
        assert_eq!(closing(&["m", other]), None, "{other}");
    }
    let closed = |marks| {
        let marked = [
            entries[0],
            entries[1],
            ("m", module, 0, SKIP),
            ("n", module, 0, marks),
        ];
        Some(made(SHA1, 3, &marked, &[]))
    };
    assert_eq!(closing(&["m"]), closed(0));
    assert_eq!(closing(&["n", "m"]), closed(SKIP));
}
