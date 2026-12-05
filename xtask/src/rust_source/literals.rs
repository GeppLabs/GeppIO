//! The text of the string literals in Rust source, escapes resolved: what a rule about the
//! sentences a program holds compares against.

use super::{block_comment, is_identifier_char, line_comment, quote, raw_string, string};

/// The value of every normal and raw string literal in `source`, in order, with the
/// 1-based line it starts on. Byte and C string literals (`b"…"`, `c"…"`) are left out;
/// comments are skipped.
pub fn literals_at(source: &str) -> Vec<(usize, String)> {
    let characters: Vec<char> = source.chars().collect();
    let mut sink = String::new();
    let mut found = Vec::new();
    let mut lines = Lines::default();
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        let next = characters.get(index + 1).copied();
        let prefixed = index > 0
            && matches!(characters[index - 1], 'b' | 'c')
            && (index == 1 || !is_identifier_char(characters[index - 2]));
        index = match (character, next) {
            ('/', Some('/')) => line_comment(&characters, index, &mut sink),
            ('/', Some('*')) => block_comment(&characters, index, &mut sink),
            ('"', _) => {
                let end = string(&characters, index + 1, &mut sink);
                if !prefixed {
                    let line = lines.at(&characters, index);
                    found.push((line, unescape(&characters[index + 1..end - 1])));
                }
                end
            }
            ('\'', _) => quote(&characters, index, &mut sink),
            ('r', _) if index == 0 || !is_identifier_char(characters[index - 1]) || prefixed => {
                match raw_string(&characters, index + 1, &mut sink) {
                    Some(end) => {
                        if !prefixed {
                            let line = lines.at(&characters, index);
                            found.push((line, raw_body(&characters, index + 1, end)));
                        }
                        end
                    }
                    None => index + 1,
                }
            }
            _ => index + 1,
        };
        sink.clear();
    }
    found
}

/// Counts lines forward as the scan moves on, so that finding every literal's line stays
/// linear in the length of the source.
#[derive(Default)]
struct Lines {
    scanned: usize,
    line: usize,
}

impl Lines {
    /// The 1-based line of `characters[index]`; `index` never moves backwards.
    fn at(&mut self, characters: &[char], index: usize) -> usize {
        let end = index.min(characters.len());
        self.line += characters[self.scanned.min(end)..end]
            .iter()
            .filter(|character| **character == '\n')
            .count();
        self.scanned = end;
        self.line + 1
    }
}

/// The body of the raw string whose hashes start at `hashes_start` and that ends before `end`.
fn raw_body(characters: &[char], hashes_start: usize, end: usize) -> String {
    let hashes = characters[hashes_start..]
        .iter()
        .take_while(|character| **character == '#')
        .count();
    characters[hashes_start + hashes + 1..end - 1 - hashes]
        .iter()
        .collect()
}

/// A normal string's body with its escapes resolved; an unknown escape is kept as written.
fn unescape(body: &[char]) -> String {
    let mut out = String::with_capacity(body.len());
    let mut index = 0;
    while index < body.len() {
        if body[index] != '\\' || index + 1 == body.len() {
            out.push(body[index]);
            index += 1;
            continue;
        }
        let escape = body[index + 1];
        index += 2;
        match escape {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '0' => out.push('\0'),
            '\\' | '\'' | '"' => out.push(escape),
            'x' => {
                let hex: String = body[index..(index + 2).min(body.len())].iter().collect();
                if let Some(value) = u8::from_str_radix(&hex, 16).ok().map(char::from) {
                    out.push(value);
                }
                index += 2;
            }
            'u' => {
                let close = body[index..].iter().position(|c| *c == '}');
                let hex: String = close
                    .map(|close| body[index + 1..index + close].iter().collect())
                    .unwrap_or_default();
                if let Some(value) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(value);
                }
                index += close.map_or(0, |close| close + 1);
            }
            '\n' | '\r' => {
                while index < body.len() && body[index].is_whitespace() {
                    index += 1;
                }
            }
            other => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    out
}
