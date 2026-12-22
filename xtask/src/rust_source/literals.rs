//! The one pass over Rust source that every rule reads: the code without its comments and
//! literals, and the text of its string literals, escapes resolved, for a rule about the
//! sentences a program holds or the path a macro reads.

use super::{
    block_comment, line_comment, name, push, quote, raw_name, raw_string, starts_identifier, string,
};

/// A normal or raw string literal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Literal {
    /// The byte offset of its opening quote in the code [`scan`] returns with it.
    pub offset: usize,
    /// The 1-based line it starts on.
    pub line: usize,
    /// Its text, escapes resolved.
    pub value: String,
    /// Written raw (`r"…"`, `r#"…"#`).
    pub raw: bool,
}

/// `source` without its comments and literals ([`super::strip`]), and its normal and raw
/// string literals in order. Byte and C string literals (`b"…"`, `c"…"`) are not among them.
pub fn scan(source: &str) -> (String, Vec<Literal>) {
    let characters: Vec<char> = source.chars().collect();
    let mut code = String::with_capacity(source.len());
    let mut literals = Vec::new();
    let mut lines = Lines::default();
    let mut index = 0;
    // Where the last name that is no string's prefix ends: a lifetime's, a raw identifier's or
    // a literal's suffix.
    let mut named = 0;
    while index < characters.len() {
        let character = characters[index];
        let next = characters.get(index + 1).copied();
        let prefixed = index > named
            && matches!(characters[index - 1], 'b' | 'c')
            && starts_identifier(&characters, index - 1);
        let offset = code.len();
        index = match (character, next) {
            ('/', Some('/')) => line_comment(&characters, index, &mut code),
            ('/', Some('*')) => block_comment(&characters, index, &mut code),
            ('"', _) => {
                let end = string(&characters, index + 1, &mut code);
                if !prefixed {
                    // A literal the source never closes ends with it.
                    let body = &characters[index + 1..(end - 1).min(characters.len())];
                    literals.push(Literal {
                        offset,
                        line: lines.at(&characters, index),
                        value: unescape(body),
                        raw: false,
                    });
                }
                named = name(&characters, end, &mut code);
                named
            }
            ('\'', _) => {
                let end = quote(&characters, index, &mut code);
                named = name(&characters, end, &mut code);
                // Only the quote was written: a lifetime, which may be a raw one (`'r#name`).
                if end == index + 1 && characters[end..named] == ['r'] {
                    named = raw_name(&characters, named, &mut code);
                }
                named
            }
            ('r', _) if starts_identifier(&characters, index) || prefixed => {
                match raw_string(&characters, index + 1, &mut code) {
                    Some(end) => {
                        if !prefixed {
                            literals.push(Literal {
                                offset,
                                line: lines.at(&characters, index),
                                value: raw_body(&characters, index + 1, end),
                                raw: true,
                            });
                        }
                        named = name(&characters, end, &mut code);
                        named
                    }
                    None => {
                        let end = push(&mut code, character, index);
                        named = raw_name(&characters, end, &mut code);
                        named
                    }
                }
            }
            _ => push(&mut code, character, index),
        };
    }
    (code, literals)
}

/// The value of every literal of [`scan`], with the line it starts on.
pub fn literals_at(source: &str) -> Vec<(usize, String)> {
    scan(source)
        .1
        .into_iter()
        .map(|literal| (literal.line, literal.value))
        .collect()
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
                let end = (index + 2).min(body.len());
                let value = hexadecimal(&body[index..end]);
                resolved(value, &body[index - 2..end], &mut out);
                index = end;
            }
            'u' => {
                let close = body[index..].iter().position(|c| *c == '}');
                let end = close.map_or(index, |close| index + close + 1);
                let value = hexadecimal(&body[index..end]);
                resolved(value, &body[index - 2..end], &mut out);
                index = end;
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

/// The character of an escape's hexadecimal digits: `2e`, or `{2e}` with any `_` among them.
fn hexadecimal(digits: &[char]) -> Option<char> {
    let digits: String = digits
        .iter()
        .filter(|digit| !matches!(digit, '{' | '}' | '_'))
        .collect();
    u32::from_str_radix(&digits, 16)
        .ok()
        .and_then(char::from_u32)
}

/// Writes what an escape stands for, or the escape as it is `written` when that is unknown.
fn resolved(value: Option<char>, written: &[char], out: &mut String) {
    match value {
        Some(value) => out.push(value),
        None => out.extend(written),
    }
}
