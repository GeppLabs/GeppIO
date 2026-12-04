//! YAML: comments, document markers, keys (plain or quoted, before `: `), plain values
//! (strings, numbers, booleans and null), quoted strings across lines, block scalars (`|`,
//! `>`), anchors, aliases, tags and flow collections.
//!
//! State: `mode` (normal, block scalar, double-quoted, single-quoted), `aux` the indentation
//! of the line that opened a block scalar, `depth` the open flow collections.
use super::lexer::Lexer;
use super::{LineState, TokenKind as K};

const NORMAL: u8 = 0;
const BLOCK: u8 = 1;
const DOUBLE: u8 = 2;
const SINGLE: u8 = 3;

fn blank(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | 0)
}

pub(super) fn line(lx: &mut Lexer, mut st: LineState) -> LineState {
    let (indent, first) = lx.next_non_space(0);
    match st.mode {
        BLOCK => {
            if first == 0 {
                return st;
            }
            if indent > usize::from(st.aux) {
                lx.rest(K::String);
                return st;
            }
            st.mode = NORMAL;
        }
        DOUBLE => {
            if !lx.string_body(b'"', true, 0) {
                return st;
            }
            st.mode = NORMAL;
        }
        SINGLE => {
            if !single(lx, 0) {
                return st;
            }
            st.mode = NORMAL;
        }
        _ => {}
    }
    if lx.i == 0 && (lx.starts_with("---") || lx.starts_with("...")) && blank(lx.at(3)) {
        lx.emit(3, K::Meta);
    }
    loop {
        lx.skip_spaces();
        if lx.eof() {
            return st;
        }
        let start = lx.i;
        let c = lx.peek();
        let next = lx.peek_at(1);
        match c {
            b'#' if start == 0 || matches!(lx.at(start - 1), b' ' | b'\t') => {
                lx.rest(K::Comment);
                return st;
            }
            b'-' | b'?' | b':' if blank(next) => lx.operator(),
            b'|' | b'>' if st.depth == 0 => {
                let mut j = start + 1;
                while matches!(lx.at(j), b'+' | b'-' | b'0'..=b'9') {
                    j += 1;
                }
                let rest = lx.s[j..].trim_start();
                if rest.is_empty() || rest.starts_with('#') {
                    lx.emit(j, K::Operator);
                    st.mode = BLOCK;
                    st.aux = indent.min(255) as u8;
                } else {
                    scalar(lx, &st);
                }
            }
            b'"' | b'\'' => {
                let close = closing_quote(lx, start + 1, c);
                let key = close.is_some_and(|at| {
                    let (j, after) = lx.next_non_space(at + 1);
                    after == b':' && blank(lx.at(j + 1))
                });
                if key {
                    lx.emit(close.unwrap_or(start) + 1, K::Property);
                } else if c == b'"' {
                    lx.i += 1;
                    if !lx.string_body(b'"', true, start) {
                        st.mode = DOUBLE;
                        return st;
                    }
                } else {
                    lx.i += 1;
                    if !single(lx, start) {
                        st.mode = SINGLE;
                        return st;
                    }
                }
            }
            b'&' | b'*' if !blank(next) => {
                let end = run_end(lx, start + 1);
                lx.emit(end, K::Variable);
            }
            b'!' => {
                let end = run_end(lx, start + 1);
                lx.emit(end, K::Type);
            }
            b'[' | b'{' => {
                st.depth = st.depth.saturating_add(1);
                lx.operator();
            }
            b']' | b'}' => {
                st.depth = st.depth.saturating_sub(1);
                lx.operator();
            }
            b',' if st.depth > 0 => lx.operator(),
            _ => scalar(lx, &st),
        }
    }
}

/// The end of a run of non-blank bytes (and outside flow punctuation).
fn run_end(lx: &Lexer, from: usize) -> usize {
    let mut j = from;
    while j < lx.len() && !matches!(lx.at(j), b' ' | b'\t' | b',' | b']' | b'}') {
        j += 1;
    }
    j
}

/// Where the quote closing a string that starts at `from` is on this line.
fn closing_quote(lx: &Lexer, from: usize, quote: u8) -> Option<usize> {
    let mut j = from;
    while j < lx.len() {
        let c = lx.at(j);
        if quote == b'"' && c == b'\\' {
            j += 2;
            continue;
        }
        if c == quote {
            if quote == b'\'' && lx.at(j + 1) == b'\'' {
                j += 2;
                continue;
            }
            return Some(j);
        }
        j += 1;
    }
    None
}

/// A single-quoted body from `lx.i` recorded from `start` (`''` escapes a quote).
fn single(lx: &mut Lexer, start: usize) -> bool {
    match closing_quote(lx, lx.i, b'\'') {
        Some(at) => {
            lx.i = start;
            lx.emit(at + 1, K::String);
            true
        }
        None => {
            lx.i = start;
            lx.rest(K::String);
            false
        }
    }
}

/// A plain scalar: a key before `: `, or a value up to a comment (or flow punctuation).
fn scalar(lx: &mut Lexer, st: &LineState) {
    let start = lx.i;
    let mut j = start;
    let mut key = false;
    while j < lx.len() {
        let b = lx.at(j);
        if b == b':' && blank(lx.at(j + 1)) {
            key = true;
            break;
        }
        if b == b'#' && j > start && matches!(lx.at(j - 1), b' ' | b'\t') {
            break;
        }
        if st.depth > 0 && matches!(b, b',' | b']' | b'}') {
            break;
        }
        j += 1;
    }
    let text = lx.s[start..j].trim_end();
    let end = start + text.len();
    if end == start {
        lx.skip_char();
        return;
    }
    let kind = if key {
        K::Property
    } else if is_constant(text) {
        K::Constant
    } else if is_number(text) {
        K::Number
    } else {
        K::String
    };
    lx.emit(end, kind);
}

fn is_constant(text: &str) -> bool {
    ["true", "false", "yes", "no", "on", "off", "null", "~"]
        .iter()
        .any(|c| text.eq_ignore_ascii_case(c))
}

fn is_number(text: &str) -> bool {
    let t = text.strip_prefix(['+', '-']).unwrap_or(text);
    if [".inf", ".nan"].iter().any(|c| t.eq_ignore_ascii_case(c)) {
        return true;
    }
    if let Some(hex) = t.strip_prefix("0x") {
        return !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit() || b == b'_');
    }
    if let Some(oct) = t.strip_prefix("0o") {
        return !oct.is_empty() && oct.bytes().all(|b| (b'0'..=b'7').contains(&b) || b == b'_');
    }
    let (mantissa, exponent) = match t.find(['e', 'E']) {
        Some(at) => (&t[..at], Some(&t[at + 1..])),
        None => (t, None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || b == b'_');
    let mantissa_ok = match mantissa.split_once('.') {
        Some((a, b)) => {
            (digits(a) || a.is_empty())
                && (digits(b) || b.is_empty())
                && !(a.is_empty() && b.is_empty())
        }
        None => digits(mantissa),
    };
    let exponent_ok = exponent.is_none_or(|e| digits(e.strip_prefix(['+', '-']).unwrap_or(e)));
    mantissa_ok && exponent_ok
}
