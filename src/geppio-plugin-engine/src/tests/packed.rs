//! The embedded module is packed: what it unpacks to is the pinned artefact, and a stream that is
//! damaged, or that holds something else, loads nothing.

use geppio_platform::engine::{LoadError, is_pinned};
use miniz_oxide::deflate::compress_to_vec;

use crate::EngineError;
use crate::calls::rewrite;
use crate::packed::{MODULE_BYTES, PACKED, load, unpack};

#[test]
fn the_packed_engine_unpacks_to_the_pinned_bytes() {
    let unpacked = unpack(PACKED).expect("unpacked");
    assert_eq!(unpacked.len(), MODULE_BYTES);
    assert_eq!(is_pinned(&unpacked), Ok(true));
    assert!(PACKED.len() < MODULE_BYTES / 2, "{} bytes", PACKED.len());
}

/// Why nothing is loaded from `packed`.
fn refused(packed: &[u8]) -> EngineError {
    load(packed).expect_err("a damaged module is refused")
}

/// The packed module with the byte at `at` changed.
fn changed(at: usize) -> Vec<u8> {
    let mut packed = PACKED.to_vec();
    packed[at] ^= 0xff;
    packed
}

#[test]
fn a_damaged_packed_engine_is_refused() {
    let last = PACKED.len() - 1;
    for cut in [0, 1, PACKED.len() / 2, last] {
        assert_eq!(refused(&PACKED[..cut]), EngineError::Unpack, "{cut} bytes");
    }
    for at in [0, PACKED.len() / 2, last] {
        let why = refused(&changed(at));
        let known = [
            EngineError::Unpack,
            EngineError::Module(LoadError::NotPinned),
        ];
        assert!(known.contains(&why), "byte {at}: {why:?}");
    }
    // The module is whole before what was added begins.
    let added = [PACKED, &[0]].concat();
    assert_eq!(refused(&added), EngineError::Unpack);
}

/// The length is the module's own: one byte more or less is refused before anything looks at what
/// the bytes are, and as many of something else are not the pinned module.
#[test]
fn only_what_is_as_long_as_the_module_is_looked_at() {
    let zeros = |length| compress_to_vec(&vec![0; length], 1);
    let not_pinned = EngineError::Module(LoadError::NotPinned);
    assert_eq!(refused(&zeros(MODULE_BYTES + 1)), EngineError::Unpack);
    assert_eq!(refused(&zeros(MODULE_BYTES - 1)), EngineError::Unpack);
    assert_eq!(refused(&zeros(MODULE_BYTES)), not_pinned);
}

/// Rewriting the calls loses nothing, on code or on any other bytes: here the module, and buffers
/// of every length and of many calls, whose distances lead to the first and the last place in
/// them, past those, and anywhere.
#[test]
fn the_calls_come_back_whatever_the_bytes_are() {
    let comes_back = |bytes: Vec<u8>| {
        let mut written = bytes.clone();
        rewrite(&mut written, false);
        let changed = written != bytes;
        rewrite(&mut written, true);
        assert!(written == bytes, "{} bytes", bytes.len());
        changed
    };
    assert!(comes_back(unpack(PACKED).expect("unpacked")));
    let mut state = 7u32;
    let mut random = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state >> 8
    };
    for length in 0..2_000usize {
        let mut bytes: Vec<u8> = (0..length).map(|_| random() as u8).collect();
        let size = length as i32;
        for call in bytes.as_chunks_mut::<5>().0 {
            let at = random() as i32 % (size + 2);
            let far = match random() % 8 {
                0 => -at,
                1 => -at - 1,
                2 => size - at,
                3 => size - at - 1,
                4 => i32::MIN + at,
                5 => i32::MAX - at,
                6 => size,
                _ => at - size / 2,
            };
            call[0] = 0xe8 | (random() & 1) as u8;
            call[1..].copy_from_slice(&far.to_le_bytes());
        }
        comes_back(bytes);
    }
}

/// Two calls of one place are the same bytes once rewritten: that is what packs better.
#[test]
fn a_call_is_written_as_the_place_it_leads_to() {
    let mut code = vec![0; 32];
    for (at, far) in [(2usize, 13i32), (9, 6), (20, -5)] {
        code[at] = 0xe8;
        code[at + 1..at + 5].copy_from_slice(&far.to_le_bytes());
    }
    rewrite(&mut code, false);
    for at in [2, 9, 20] {
        assert_eq!(code[at..at + 5], [0xe8, 0, 0, 0, 20], "at {at}");
    }
}
