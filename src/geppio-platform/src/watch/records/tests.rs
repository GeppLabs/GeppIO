use super::{Changes, What, same_path};
use crate::wide::same_name;

/// One record: its action and its name in UTF-16 units.
type Record = (u32, Vec<u16>);

/// What the parser makes of the first `bytes` bytes of `words`.
fn read(words: &[u32], bytes: usize) -> Option<Changes> {
    let buffer: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
    super::read(&buffer, bytes)
}

fn record(action: u32, name: &str) -> Record {
    (action, name.encode_utf16().collect())
}

/// `records` as the system lays them out, with the count of bytes it reports.
fn laid_out(records: &[Record]) -> (Vec<u32>, usize) {
    let mut words = Vec::new();
    let mut bytes = 0;
    for (index, (action, name)) in records.iter().enumerate() {
        let start = words.len();
        words.extend([0, *action, u32::try_from(name.len() * 2).unwrap()]);
        for pair in name.chunks(2) {
            let [a, b] = pair[0].to_ne_bytes();
            let [c, d] = pair.get(1).copied().unwrap_or(0).to_ne_bytes();
            words.push(u32::from_ne_bytes([a, b, c, d]));
        }
        bytes = start * 4 + 12 + name.len() * 2;
        if index + 1 < records.len() {
            words[start] = u32::try_from((words.len() - start) * 4).unwrap();
        }
    }
    (words, bytes)
}

fn read_back(changes: Option<Changes>) -> Option<Vec<(What, String)>> {
    let changes = changes?;
    Some(
        changes
            .iter()
            .map(|change| (change.what, change.path.to_owned()))
            .collect(),
    )
}

/// Whether an answer with this one name is read.
fn is_read(name: &str) -> bool {
    let (words, bytes) = laid_out(&[record(1, name)]);
    read(&words, bytes).is_some()
}

#[test]
fn well_formed_records_are_read() {
    let longest = "n".repeat(255);
    let names = [
        (1, What::Added, "a"),
        (2, What::Removed, r"folder\file.txt"),
        (3, What::Modified, "a\u{e7}\u{e3}o \u{4e2d} \u{1f600}"),
        (4, What::RenamedFrom, "...odd.. "),
        (5, What::RenamedTo, longest.as_str()),
    ];
    let records: Vec<Record> = names.iter().map(|(a, _, name)| record(*a, name)).collect();
    let expected: Vec<(What, String)> = names
        .iter()
        .map(|(_, what, name)| (*what, (*name).to_owned()))
        .collect();
    let (mut words, bytes) = laid_out(&records);
    assert_eq!(read_back(read(&words, bytes)), Some(expected.clone()));
    // What the buffer holds after the count is left from an earlier answer: it is not read.
    words.extend([u32::MAX; 64]);
    assert_eq!(read_back(read(&words, bytes)), Some(expected));
    // The count may include the padding of the last name.
    let (words, bytes) = laid_out(&[record(1, "a")]);
    assert_eq!(bytes, 14);
    assert!(read(&words, 16).is_some());
    // More padding than a name needs, as long as no other record fits in it.
    let (mut words, bytes) = laid_out(&[record(1, "ab"), record(2, "abcd")]);
    words.splice(4..4, [0, 0]);
    words[0] += 8;
    let two = [(What::Added, "ab"), (What::Removed, "abcd")];
    let two = two.map(|(what, name)| (what, name.to_owned())).to_vec();
    assert_eq!(read_back(read(&words, bytes + 8)), Some(two));
    // The longest path there can be: 128 parts of 255 units, with their separators.
    let path = vec![longest.as_str(); 128].join(r"\");
    assert_eq!(path.len(), 32_767);
    assert!(is_read(&path));
}

#[test]
fn a_name_is_compared_without_regard_to_letter_case() {
    let path = "Folder\\A\u{c7}\u{c3}O.txt";
    assert!(same_path(path, path));
    #[cfg(windows)]
    assert!(same_path(path, "folder\\a\u{e7}\u{e3}o.TXT"));
    // Another name of the same length and one of another, the folder it is in, and a name that a terminator would cut short.
    assert!(!same_path(path, r"Folder\ACAO.txt"));
    assert!(!same_path(path, r"Folder\ACO.txt"));
    assert!(!same_path(path, "Folder"));
    assert!(!same_path(path, &format!("{path}\0")));
}

/// ASCII paths are compared without the system, and as it does: every pair of characters.
#[test]
fn ascii_paths_are_compared_as_the_system_does() {
    let text = |unit: u8| char::from(unit).to_string();
    for a in 0..128 {
        for b in 0..128 {
            let same = same_name(&[a.into()], &[b.into()]);
            assert_eq!(same_path(&text(a), &text(b)), same, "{a} and {b}");
        }
    }
    assert!(same_path(r"src\ui", r"src\ui") && !same_path(r"src\ui", r"src\u"));
}

#[test]
fn records_that_lie_are_lost() {
    // Two good records, 16 and 20 bytes long, and what one changed word makes of them.
    let (good, bytes) = laid_out(&[record(1, "ab"), record(2, "abcd")]);
    assert_eq!((good.len(), bytes), (9, 36));
    assert!(read(&good, bytes).is_some());
    for (word, value, lie) in [
        (0, 4, "a step into the record itself"),
        (0, 12, "a step into its name"),
        (0, 18, "a step that is not a multiple of 4"),
        (0, 28, "a step that leaves no room for a header"),
        (0, 36, "a step to the end"),
        (0, 400, "a step past the buffer"),
        (0, u32::MAX - 3, "a step backwards"),
        (0, 0, "a last record with more after it"),
        (1, 0, "no action"),
        (1, 6, "an action nobody knows"),
        (2, 0, "no name"),
        (2, 3, "half a unit"),
        (2, 6, "a name that reaches into the next record"),
        (2, u32::MAX - 1, "a name past the buffer"),
        (6, 10, "a name past the count"),
        (4, 24, "a second record that steps past the count"),
    ] {
        let mut words = good.clone();
        words[word] = value;
        assert!(read(&words, bytes).is_none(), "{lie}");
    }
    // A first record that steps over the second: that change would be passed over in silence.
    let three = [record(1, "ab"), record(2, "a"), record(1, "ef")];
    let (mut words, bytes) = laid_out(&three);
    assert!(read(&words, bytes).is_some());
    words[0] = 32;
    assert!(read(&words, bytes).is_none(), "a step over a record");
    // The same with the smallest record there is after one that says that it is the last.
    let (mut words, bytes) = laid_out(&three[..2]);
    assert_eq!(bytes, 16 + 14);
    words[0] = 0;
    assert!(
        read(&words, bytes).is_none(),
        "a small record after the last"
    );
    for (count, lie) in [
        (0, "nothing: more changed than the buffer holds"),
        (11, "less than a header"),
        (12, "a header alone"),
        (34, "a name cut short"),
        (40, "more than the buffer"),
        (usize::MAX, "a count without an end"),
    ] {
        assert!(read(&good, count).is_none(), "{lie}");
    }
    assert!(read(&[], 0).is_none());
}

#[test]
fn a_name_that_is_no_path_below_a_folder_is_lost() {
    for name in [
        "..",
        ".",
        r"..\outside.txt",
        r"folder\..\..\outside.txt",
        r"folder\.",
        r"\rooted.txt",
        r"\\server\share",
        r"folder\\file.txt",
        r"folder\",
        r"C:\file.txt",
        "file.txt:stream",
        "folder/file.txt",
        "cut\0short.txt",
        "file.txt\0",
        "two\nlines.txt",
    ] {
        assert!(!is_read(name), "{name:?}");
    }
    // Whatever is no name for a call of the system is none here either.
    for part in ["", ".", "..", "a/b", "a:b", "a\0b"] {
        let units: Vec<u16> = part.encode_utf16().collect();
        assert!(!crate::wide::bare(&units), "{part:?}");
        assert!(!is_read(&format!(r"folder\{part}")), "{part:?}");
    }
    // A name longer than a name can be, alone and below a folder, and a path longer than a path.
    let long = "n".repeat(256);
    assert!(!is_read(&long));
    assert!(!is_read(&format!(r"folder\{long}")));
    assert!(!is_read(&("n\\".repeat(16_384) + "n")));
    // Half of a surrogate pair is no text.
    for name in [[0x61, 0xD800], [0xDC00, 0x61], [0xDC00, 0xD800]] {
        let (words, bytes) = laid_out(&[(1, name.to_vec())]);
        assert!(read(&words, bytes).is_none(), "{name:x?}");
    }
    // One such name spoils the whole answer: the other change is not reported alone.
    let (words, bytes) = laid_out(&[record(1, "good.txt"), record(1, "..")]);
    assert!(read(&words, bytes).is_none());
}

#[test]
fn any_bytes_end_without_a_panic() {
    // A fixed sequence (xorshift), so a failure repeats.
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut random = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 32) as u32
    };
    let (good, bytes) = laid_out(&[
        record(1, r"folder\file.txt"),
        record(4, "from.txt"),
        record(5, "to.txt"),
    ]);
    let mut read_whole = 0;
    for _ in 0..50_000 {
        // Noise alone would fail at the first word: a good answer with a few small lies also
        // reaches the steps behind it.
        let mut words = good.clone();
        for _ in 0..random() % 4 {
            let at = random() as usize % words.len();
            words[at] = if random().is_multiple_of(2) {
                random() % 64
            } else {
                random()
            };
        }
        let count = match random() % 3 {
            0 => random() as usize % (words.len() * 4 + 8),
            _ => bytes,
        };
        if let Some(changes) = read(&words, count) {
            assert!(changes.iter().count() > 0);
            assert!(changes.iter().all(|change| !change.path.is_empty()));
            read_whole += 1;
        }
    }
    // The unchanged answers among them, at least, were read.
    assert!(read_whole > 0);
}
