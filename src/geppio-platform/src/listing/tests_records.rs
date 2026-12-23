use super::records::entry_from;

/// One entry: its name in UTF-16 units, its attributes and its index.
type Read = (Vec<u16>, u32, u64);

fn entry(name: &str, attributes: u32, file_index: u64) -> Read {
    (name.encode_utf16().collect(), attributes, file_index)
}

/// `entries` as the system lays them out: 104 bytes and the name each, the next one at a
/// multiple of 8 bytes. Every value that is not read is all ones.
fn laid_out(entries: &[Read]) -> Vec<u8> {
    let mut answer = Vec::new();
    for (index, (name, attributes, file_index)) in entries.iter().enumerate() {
        let start = answer.len();
        answer.resize(start + 104, 0xFF);
        let mut put = |at: usize, bytes: &[u8]| {
            answer[start + at..start + at + bytes.len()].copy_from_slice(bytes);
        };
        put(0, &0_u32.to_ne_bytes());
        put(56, &attributes.to_ne_bytes());
        let length = u32::try_from(name.len() * 2).unwrap();
        put(60, &length.to_ne_bytes());
        put(96, &file_index.to_ne_bytes());
        answer.extend(name.iter().flat_map(|unit| unit.to_ne_bytes()));
        if index + 1 < entries.len() {
            answer.resize(answer.len().next_multiple_of(8), 0xFF);
            let distance = u32::try_from(answer.len() - start).unwrap();
            answer[start..start + 4].copy_from_slice(&distance.to_ne_bytes());
        }
    }
    answer
}

/// Every entry of `answer`; `None` when one of its records is refused.
fn read_all(answer: &[u8]) -> Option<Vec<Read>> {
    let mut entries = Vec::new();
    let mut at = Some(0);
    while let Some(start) = at.take() {
        let Some((entry, next)) = entry_from(answer, start).ok()? else {
            break;
        };
        entries.push((entry.units().collect(), entry.attributes, entry.file_index));
        at = next;
    }
    Some(entries)
}

#[test]
fn well_formed_records_are_read() {
    let longest = "n".repeat(255);
    let entries = [
        entry("a", 0x20, 1),
        entry("ab", 0x10, 2),
        entry("a\u{b2} \u{20ac} \u{1f600}", 0x21, u64::MAX),
        entry(&longest, 0, 1 << 48),
        // Names that only begin as the two passed over.
        entry("...", 0x20, 5),
        entry(".git", 0x12, 6),
        entry(". ", 0x20, 7),
        // Half of a surrogate pair is no text; the name comes as it is, and its reader decides.
        (vec![0x61, 0xD800], 0x20, 8),
    ];
    assert_eq!(read_all(&laid_out(&entries)), Some(entries.to_vec()));
    // What the memory holds after the last record is not read.
    let mut answer = laid_out(&entries);
    answer.extend([0xFF; 256]);
    assert_eq!(read_all(&answer), Some(entries.to_vec()));
}

#[test]
fn the_folder_itself_and_the_one_above_are_passed_over() {
    let (itself, above) = (entry(".", 0x10, 1), entry("..", 0x10, 2));
    let file = entry("a.txt", 0x20, 3);
    for entries in [
        vec![itself.clone(), above.clone(), file.clone()],
        vec![file.clone(), itself.clone(), above.clone()],
        vec![itself.clone(), file.clone(), above.clone()],
    ] {
        assert_eq!(read_all(&laid_out(&entries)), Some(vec![file.clone()]));
    }
    assert_eq!(read_all(&laid_out(&[itself, above])), Some(vec![]));
}

#[test]
fn records_that_lie_are_refused() {
    // Two good records of 112 and 110 bytes, and what one changed number makes of them.
    let good = laid_out(&[entry("abc", 0x20, 1), entry("def", 0x20, 2)]);
    assert_eq!(good.len(), 222);
    assert_eq!(read_all(&good).map(|entries| entries.len()), Some(2));
    for (at, value, lie) in [
        (0, 8, "a step into the record itself"),
        (0, 104, "a step to its name"),
        (0, 109, "a step that is not a multiple of 8"),
        (0, 120, "a step past the start of the next record"),
        (0, 216, "a step that leaves no room for a record"),
        (0, 224, "a step past the end"),
        (0, u32::MAX - 7, "a step backwards"),
        (60, 0, "no name"),
        (60, 5, "half a unit"),
        (60, 10, "a name that reaches into the next record"),
        (60, u32::MAX - 1, "a name past the end"),
        (112, 8, "a second record that steps into itself"),
        (112, 112, "a second record that steps past the end"),
        (112 + 60, 0, "a second record with no name"),
        (112 + 60, 8, "a second record whose name passes the end"),
    ] {
        let mut answer = good.clone();
        answer[at..at + 4].copy_from_slice(&u32::to_ne_bytes(value));
        assert!(read_all(&answer).is_none(), "{lie}");
    }
    // Cut at any byte, it is refused.
    for length in 0..good.len() {
        assert!(read_all(&good[..length]).is_none(), "{length} bytes");
    }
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
    let entries = [
        entry(".", 0x10, 1),
        entry("..", 0x10, 2),
        entry("a.txt", 0x20, 3),
        entry("folder", 0x10, 4),
        entry("another.txt", 0x20, 5),
    ];
    let good = laid_out(&entries);
    // Where each record starts.
    let mut starts = vec![0];
    while let Some(distance) = good
        .get(starts[starts.len() - 1]..)
        .map(|record| u32::from_ne_bytes([record[0], record[1], record[2], record[3]]) as usize)
        && distance != 0
    {
        starts.push(starts[starts.len() - 1] + distance);
    }
    assert_eq!(starts.len(), entries.len());
    let numbers = [0, 56, 60, 96, 100];
    let mut read_whole = 0;
    for _ in 0..50_000 {
        // Noise alone would fail at the first number: a good answer with a few small lies also
        // reaches the steps behind it.
        let mut answer = good.clone();
        for _ in 0..random() % 4 {
            let record = starts[random() as usize % starts.len()];
            let at = record + numbers[random() as usize % numbers.len()];
            let value = if random().is_multiple_of(2) {
                random() % 256
            } else {
                random()
            };
            if let Some(bytes) = answer.get_mut(at..at + 4) {
                bytes.copy_from_slice(&value.to_ne_bytes());
            }
        }
        if random().is_multiple_of(4) {
            answer.truncate(random() as usize % answer.len());
        }
        if let Some(read) = read_all(&answer) {
            assert!(read.len() <= entries.len());
            assert!(read.iter().all(|(name, ..)| !name.is_empty()));
            read_whole += 1;
        }
    }
    // The unchanged answers among them, at least, were read.
    assert!(read_whole > 0);
}
