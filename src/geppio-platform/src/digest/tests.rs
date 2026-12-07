use super::*;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The examples of the Secure Hash Standard (FIPS 180-4): the empty message, "abc", the
/// 448-bit message and one million "a".
#[cfg(windows)]
#[test]
fn the_standard_examples() {
    let cases: [(&[u8], &str); 3] = [
        (
            b"",
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            b"abc",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
    ];
    for (message, expected) in cases {
        assert_eq!(sha256(message).map(|d| hex(&d)).as_deref(), Some(expected));
    }
    let million = vec![b'a'; 1_000_000];
    assert_eq!(
        sha256(&million).map(|d| hex(&d)).as_deref(),
        Some("cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0")
    );
}

#[cfg(not(windows))]
#[test]
fn off_windows_there_is_no_digest() {
    assert_eq!(sha256(b"abc"), None);
}
