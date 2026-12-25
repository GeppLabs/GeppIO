//! The forms that texts of more than one format have: hexadecimal digits and random ids.

/// Whether `text` is exactly `digits` hexadecimal digits, in lowercase.
pub fn lower_hex(text: &str, digits: usize) -> bool {
    text.len() == digits && text.bytes().all(hexadecimal)
}

/// Whether `text` is a random UUID (version 4, of the variant of RFC 4122) in its one spelling:
/// lowercase, with its four hyphens.
pub fn uuid_v4(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            14 => byte == b'4',
            19 => matches!(byte, b'8' | b'9' | b'a' | b'b'),
            _ => hexadecimal(byte),
        })
}

fn hexadecimal(byte: u8) -> bool {
    matches!(byte, b'0'..=b'9' | b'a'..=b'f')
}
