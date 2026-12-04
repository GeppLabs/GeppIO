//! TOML: comments, table headers (`[table]`, `[[array]]`), keys (bare, quoted and dotted),
//! basic and literal strings (multi-line ones across lines), escapes, numbers and dates,
//! booleans, arrays across lines and inline tables.
//!
//! State: `mode` (normal, multi-line basic string, multi-line literal string), `depth` the
//! arrays open across lines.
use super::lexer::Lexer;
use super::{LineState, TokenKind as K};

const NORMAL: u8 = 0;
const BASIC: u8 = 1;
const LITERAL: u8 = 2;

fn is_bare(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
}

pub(super) fn line(lx: &mut Lexer, mut st: LineState) -> LineState {
    match st.mode {
        BASIC => {
            if !multi_basic(lx, 0) {
                return st;
            }
            st.mode = NORMAL;
        }
        LITERAL => match lx.find(0, "'''") {
            Some(at) => {
                lx.emit(at + 3, K::String);
                st.mode = NORMAL;
            }
            None => {
                lx.rest(K::String);
                return st;
            }
        },
        _ => {}
    }
    // A table header starts a line outside any array.
    let (indent, first) = lx.next_non_space(lx.i);
    if lx.i == 0 && first == b'[' && st.depth == 0 {
        let double = lx.at(indent + 1) == b'[';
        let open = indent + if double { 2 } else { 1 };
        lx.i = indent;
        lx.emit(open, K::Operator);
        let close = lx.find(open, "]").unwrap_or(lx.len());
        lx.emit(close, K::Tag);
    }
    // Keys come first on a line and after `{` or `,` inside an inline table.
    let mut key_position = st.depth == 0;
    loop {
        lx.skip_spaces();
        if lx.eof() {
            return st;
        }
        let start = lx.i;
        let c = lx.peek();
        match c {
            b'#' => {
                lx.rest(K::Comment);
                return st;
            }
            b'=' => {
                lx.operator();
                key_position = false;
            }
            b'"' if lx.starts_with("\"\"\"") => {
                lx.i += 3;
                if !multi_basic(lx, start) {
                    st.mode = BASIC;
                    return st;
                }
            }
            b'\'' if lx.starts_with("'''") => match lx.find(start + 3, "'''") {
                Some(at) => lx.emit(at + 3, K::String),
                None => {
                    lx.rest(K::String);
                    st.mode = LITERAL;
                    return st;
                }
            },
            b'"' | b'\'' => {
                lx.i += 1;
                let closed = lx.string_body(c, c == b'"', start);
                if closed && key_position && key_follows(lx, lx.i) {
                    retag(lx, start, K::Property);
                }
            }
            b'[' => {
                st.depth = st.depth.saturating_add(1);
                lx.operator();
            }
            b']' => {
                st.depth = st.depth.saturating_sub(1);
                lx.operator();
            }
            b'{' | b',' => {
                lx.operator();
                key_position = true;
            }
            b'.' if key_position => lx.operator(),
            c if is_bare(c) || c == b'+' => {
                let mut end = start + 1;
                while is_bare(lx.at(end))
                    || (matches!(lx.at(end), b':' | b'.' | b'+')
                        && !(key_position && lx.at(end) == b'.'))
                    || (lx.at(end) == b' ' && is_date_time_gap(lx, end))
                {
                    end += 1;
                }
                let word = &lx.s[start..end];
                let kind = if key_position && key_follows(lx, end) {
                    K::Property
                } else if word == "true" || word == "false" {
                    K::Constant
                } else if word
                    .bytes()
                    .next()
                    .is_some_and(|b| b.is_ascii_digit() || b == b'+' || b == b'-')
                    || matches!(word.trim_start_matches(['+', '-']), "inf" | "nan")
                {
                    K::Number
                } else {
                    K::Property
                };
                lx.emit(end, kind);
            }
            _ => lx.operator(),
        }
    }
}

/// A multi-line basic string body from `lx.i` recorded from `start`; false at the line end.
fn multi_basic(lx: &mut Lexer, start: usize) -> bool {
    let mut seg = start;
    while !lx.eof() {
        if lx.starts_with("\"\"\"") {
            lx.i += 3;
            while lx.peek() == b'"' {
                lx.i += 1;
            }
            lx.push(seg, lx.i, K::String);
            return true;
        }
        if lx.peek() == b'\\' {
            lx.push(seg, lx.i, K::String);
            let at = lx.i;
            lx.i += 1;
            lx.escape_tail();
            lx.push(at, lx.i, K::Escape);
            seg = lx.i;
            continue;
        }
        lx.skip_char();
    }
    lx.push(seg, lx.i, K::String);
    false
}

/// The next non-space byte after `at` is `=` or a `.` of a dotted key.
fn key_follows(lx: &Lexer, at: usize) -> bool {
    matches!(lx.next_non_space(at).1, b'=' | b'.')
}

/// A space between a date and a time (`1979-05-27 07:32:00`).
fn is_date_time_gap(lx: &Lexer, at: usize) -> bool {
    at >= 10
        && lx.at(at - 3) == b'-'
        && lx.at(at - 1).is_ascii_digit()
        && lx.at(at + 1).is_ascii_digit()
        && lx.at(at + 3) == b':'
}

/// Turns the tokens recorded since `start` into one `kind` token.
fn retag(lx: &mut Lexer, start: usize, kind: K) {
    while lx.out.last().is_some_and(|t| t.start as usize >= start) {
        lx.out.pop();
    }
    let end = lx.i;
    lx.push(start, end, kind);
}
