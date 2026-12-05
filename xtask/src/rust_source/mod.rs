//! Rust source with comments and literals removed, so a rule about code never matches text
//! inside a comment or a string.
//!
//! Comments (`//`, nested `/* */`) become spaces. Every string literal (normal with escapes,
//! raw `r#"..."#`, with or without a `b` or `c` prefix) becomes `""` and every character
//! literal becomes `''`. The newlines a comment or literal spans are kept, so line numbers
//! stay true. Lifetimes and labels (`'a`) are kept as they are. [`literals_at`] gives the
//! values of the string literals instead.

mod literals;

pub use literals::literals_at;

pub fn strip(source: &str) -> String {
    let characters: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        let next = characters.get(index + 1).copied();
        index = match (character, next) {
            ('/', Some('/')) => line_comment(&characters, index, &mut out),
            ('/', Some('*')) => block_comment(&characters, index, &mut out),
            ('"', _) => string(&characters, index + 1, &mut out),
            ('\'', _) => quote(&characters, index, &mut out),
            ('r', _) if starts_identifier(&characters, index) => {
                match raw_string(&characters, index + 1, &mut out) {
                    Some(end) => end,
                    None => push(&mut out, character, index),
                }
            }
            ('b' | 'c', Some('r')) if starts_identifier(&characters, index) => {
                out.push(character);
                match raw_string(&characters, index + 2, &mut out) {
                    Some(end) => end,
                    None => index + 1,
                }
            }
            _ => push(&mut out, character, index),
        };
    }
    out
}

fn push(out: &mut String, character: char, index: usize) -> usize {
    out.push(character);
    index + 1
}

pub fn is_identifier_char(character: char) -> bool {
    character == '_' || character.is_alphanumeric()
}

/// Whether the character at `index` begins an identifier-like token.
fn starts_identifier(characters: &[char], index: usize) -> bool {
    index == 0 || !is_identifier_char(characters[index - 1])
}

/// Newlines inside `characters[from..to]`, written to `out`.
fn keep_newlines(characters: &[char], from: usize, to: usize, out: &mut String) {
    let end = to.min(characters.len());
    for character in &characters[from.min(end)..end] {
        if *character == '\n' {
            out.push('\n');
        }
    }
}

fn line_comment(characters: &[char], start: usize, out: &mut String) -> usize {
    let mut index = start;
    while index < characters.len() && characters[index] != '\n' {
        index += 1;
    }
    out.push(' ');
    index
}

fn block_comment(characters: &[char], start: usize, out: &mut String) -> usize {
    let mut depth = 0usize;
    let mut index = start;
    while index < characters.len() {
        let pair = (characters[index], characters.get(index + 1).copied());
        match pair {
            ('/', Some('*')) => {
                depth += 1;
                index += 2;
            }
            ('*', Some('/')) => {
                depth -= 1;
                index += 2;
                if depth == 0 {
                    break;
                }
            }
            _ => index += 1,
        }
    }
    out.push(' ');
    keep_newlines(characters, start, index, out);
    index
}

/// A normal string whose body starts at `body`; returns the index after its closing quote.
fn string(characters: &[char], body: usize, out: &mut String) -> usize {
    let mut index = body;
    while index < characters.len() {
        match characters[index] {
            '\\' => index += 2,
            '"' => break,
            _ => index += 1,
        }
    }
    out.push('"');
    keep_newlines(characters, body, index, out);
    out.push('"');
    index + 1
}

/// After an `r` at `hashes_start - 1`: `#`* then `"`. Returns `None` when this is not a raw
/// string (a raw identifier `r#name` or a plain `r`).
fn raw_string(characters: &[char], hashes_start: usize, out: &mut String) -> Option<usize> {
    let mut index = hashes_start;
    while characters.get(index) == Some(&'#') {
        index += 1;
    }
    if characters.get(index) != Some(&'"') {
        return None;
    }
    let hashes = index - hashes_start;
    let body = index + 1;
    let mut cursor = body;
    while cursor < characters.len() {
        let closes = characters[cursor] == '"'
            && (1..=hashes).all(|offset| characters.get(cursor + offset) == Some(&'#'));
        if closes {
            break;
        }
        cursor += 1;
    }
    out.push('"');
    keep_newlines(characters, body, cursor, out);
    out.push('"');
    Some(cursor + 1 + hashes)
}

/// A character literal (`'x'`, `'\n'`, `'\u{1F600}'`) or a lifetime or label (`'a`).
fn quote(characters: &[char], start: usize, out: &mut String) -> usize {
    match characters.get(start + 1) {
        Some('\\') => {
            let mut index = start + 3;
            while index < characters.len() && characters[index] != '\'' {
                if characters[index] == '\n' {
                    return push(out, '\'', start);
                }
                index += 1;
            }
            out.push_str("''");
            index + 1
        }
        Some(_) if characters.get(start + 2) == Some(&'\'') => {
            out.push_str("''");
            start + 3
        }
        _ => push(out, '\'', start),
    }
}

/// The 1-based line of byte offset `offset` in `text`.
pub fn line_of(text: &str, offset: usize) -> usize {
    text.as_bytes()[..offset.min(text.len())]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1
}

/// Byte offsets where the identifier `word` appears as a whole identifier.
pub fn find_word(text: &str, word: &str) -> Vec<usize> {
    text.match_indices(word)
        .filter(|(offset, _)| {
            let before = text[..*offset].chars().next_back();
            let after = text[offset + word.len()..].chars().next();
            !before.is_some_and(is_identifier_char) && !after.is_some_and(is_identifier_char)
        })
        .map(|(offset, _)| offset)
        .collect()
}

#[cfg(test)]
mod tests;
