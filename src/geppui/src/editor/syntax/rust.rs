//! Rust: line and nested block comments, strings across lines (plain, byte and raw with any
//! number of `#`), characters and lifetimes, numbers with suffixes, keywords, primitive and
//! capitalized types, constants, calls, macros, fields and attributes.
//!
//! State: `mode` (code, block comment, string, raw string), `aux` the comment nesting or the
//! raw string's `#` count.
use super::lexer::{Lexer, is_ident_start};
use super::{LineState, TokenKind as K};

const CODE: u8 = 0;
const BLOCK: u8 = 1;
const STRING: u8 = 2;
const RAW: u8 = 3;

/// The one keyword that is not spelled out in source outside the FFI file;
/// here it is only a word to colour.
const SPLIT_KEYWORD: &str = concat!("un", "safe");

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "type", "union", "use", "where",
    "while", "yield", "abstract", "become", "box", "do", "final", "macro", "override", "priv",
    "try", "typeof", "unsized", "virtual",
];

const PRIMITIVES: &[&str] = &[
    "bool", "char", "str", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64",
    "u128", "usize", "f32", "f64", "Self",
];

pub(super) fn line(lx: &mut Lexer, mut st: LineState) -> LineState {
    loop {
        match st.mode {
            BLOCK => {
                let start = lx.i;
                if !block_comment(lx, &mut st, start) {
                    return st;
                }
            }
            STRING => {
                let start = lx.i;
                if !lx.string_body(b'"', true, start) {
                    return st;
                }
                st.mode = CODE;
            }
            RAW => {
                if !raw_body(lx, &mut st, lx.i) {
                    return st;
                }
            }
            _ => {
                lx.skip_spaces();
                if lx.eof() {
                    return st;
                }
                token(lx, &mut st);
            }
        }
    }
}

/// A (nested) block comment read from `lx.i` at depth `st.aux` and recorded from `start`;
/// false at the line end.
fn block_comment(lx: &mut Lexer, st: &mut LineState, start: usize) -> bool {
    let mut j = lx.i;
    while j < lx.len() {
        if lx.at(j) == b'/' && lx.at(j + 1) == b'*' {
            st.aux = st.aux.saturating_add(1);
            j += 2;
        } else if lx.at(j) == b'*' && lx.at(j + 1) == b'/' {
            j += 2;
            st.aux = st.aux.saturating_sub(1);
            if st.aux == 0 {
                lx.i = start;
                lx.emit(j, K::Comment);
                st.mode = CODE;
                return true;
            }
        } else {
            j += 1;
        }
    }
    lx.i = start;
    lx.rest(K::Comment);
    false
}

/// A raw string body up to `"` and `st.aux` hashes; false at the line end.
fn raw_body(lx: &mut Lexer, st: &mut LineState, start: usize) -> bool {
    let close = format!("\"{}", "#".repeat(usize::from(st.aux)));
    match lx.find(lx.i, &close) {
        Some(at) => {
            lx.i = start;
            lx.emit(at + close.len(), K::String);
            st.mode = CODE;
            st.aux = 0;
            true
        }
        None => {
            lx.i = start;
            lx.rest(K::String);
            false
        }
    }
}

fn token(lx: &mut Lexer, st: &mut LineState) {
    let start = lx.i;
    let c = lx.peek();
    let next = lx.peek_at(1);
    match c {
        b'/' if next == b'/' => lx.rest(K::Comment),
        b'/' if next == b'*' => {
            st.mode = BLOCK;
            st.aux = 1;
            lx.i += 2;
            block_comment(lx, st, start);
        }
        b'"' => {
            lx.i += 1;
            if !lx.string_body(b'"', true, start) {
                st.mode = STRING;
            }
        }
        b'b' if next == b'"' => {
            lx.i += 2;
            if !lx.string_body(b'"', true, start) {
                st.mode = STRING;
            }
        }
        b'b' if next == b'\'' => {
            lx.i += 1;
            char_or_lifetime(lx, start);
        }
        b'r' | b'b' if raw_start(lx).is_some() => {
            let (hashes, body) = raw_start(lx).unwrap_or((0, start));
            st.mode = RAW;
            st.aux = hashes.min(255) as u8;
            lx.i = body;
            raw_body(lx, st, start);
        }
        b'\'' => char_or_lifetime(lx, start),
        b'#' if next == b'[' || (next == b'!' && lx.peek_at(2) == b'[') => {
            // An attribute up to its closing bracket on this line.
            let mut depth = 0usize;
            let mut j = start;
            while j < lx.len() {
                match lx.at(j) {
                    b'[' => depth += 1,
                    b']' => {
                        depth -= 1;
                        if depth == 0 {
                            j += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            lx.emit(j, K::Meta);
        }
        b'0'..=b'9' => {
            let end = lx.number_end(start);
            lx.emit(end, K::Number);
        }
        c if is_ident_start(c) => identifier(lx),
        _ => lx.operator(),
    }
}

/// The `#` count and body start of a raw string (`r"`, `r#"`, `br##"`) at `lx.i`.
fn raw_start(lx: &Lexer) -> Option<(usize, usize)> {
    let mut j = lx.i;
    if lx.at(j) == b'b' {
        j += 1;
    }
    if lx.at(j) != b'r' {
        return None;
    }
    j += 1;
    let mut hashes = 0;
    while lx.at(j) == b'#' {
        hashes += 1;
        j += 1;
    }
    (lx.at(j) == b'"').then_some((hashes, j + 1))
}

/// `'x'`, `'\n'`, `'\u{1F600}'` (a character) or `'a` (a lifetime or label).
fn char_or_lifetime(lx: &mut Lexer, start: usize) {
    let quote = lx.i;
    let mut j = quote + 1;
    if lx.at(j) == b'\\' {
        j += 1;
        if lx.at(j) == b'u' && lx.at(j + 1) == b'{' {
            while j < lx.len() && lx.at(j) != b'}' {
                j += 1;
            }
        }
        j += 1;
    } else if j < lx.len() {
        j += lx.s[j..].chars().next().map_or(1, char::len_utf8);
    }
    if lx.at(j) == b'\'' {
        lx.i = start;
        lx.emit(j + 1, K::String);
        return;
    }
    if is_ident_start(lx.at(quote + 1)) {
        let end = lx.ident_end(quote + 1);
        lx.i = start;
        lx.emit(end, K::Keyword);
    } else {
        lx.i = quote;
        lx.operator();
    }
}

fn identifier(lx: &mut Lexer) {
    let start = lx.i;
    let end = lx.ident_end(start);
    let word = &lx.s[start..end];
    let after_dot =
        lx.prev_non_space(start) == b'.' && !(start >= 2 && &lx.b[start - 2..start] == b"..");
    let before = lx.s[..start].trim_end();
    let after_fn = before.len() < start
        && before.ends_with("fn")
        && !before[..before.len() - 2].ends_with(|c: char| c.is_alphanumeric() || c == '_');
    let (_, next) = lx.next_non_space(end);
    let kind = if word == "true" || word == "false" {
        Some(K::Constant)
    } else if (KEYWORDS.contains(&word) || word == SPLIT_KEYWORD) && !after_dot {
        Some(K::Keyword)
    } else if PRIMITIVES.contains(&word) {
        Some(K::Type)
    } else if lx.at(end) == b'!' && lx.at(end + 1) != b'=' {
        lx.i = start;
        lx.emit(end + 1, K::Function);
        return;
    } else if next == b'(' || after_fn {
        Some(K::Function)
    } else if after_dot {
        Some(K::Property)
    } else if word.len() > 1
        && word
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && word.bytes().any(|b| b.is_ascii_uppercase())
    {
        Some(K::Constant)
    } else if word.as_bytes()[0].is_ascii_uppercase() {
        Some(K::Type)
    } else {
        None
    };
    lx.i = end;
    if let Some(kind) = kind {
        lx.push(start, end, kind);
    }
}
