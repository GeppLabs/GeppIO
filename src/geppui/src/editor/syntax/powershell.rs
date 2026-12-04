//! PowerShell: `#` and `<# #>` comments, single- and double-quoted strings across lines
//! (with backtick escapes and variables inside double quotes), here-strings, variables,
//! keywords, cmdlet names (`Verb-Noun`), comparison operators, parameters, type literals and
//! numbers. Keywords and operators ignore case.
//!
//! State: `mode` (code, block comment, double-quoted, single-quoted, here-strings).
use super::lexer::{Lexer, is_ident_start};
use super::{LineState, TokenKind as K};

const CODE: u8 = 0;
const BLOCK: u8 = 1;
const DOUBLE: u8 = 2;
const SINGLE: u8 = 3;
const HERE_DOUBLE: u8 = 4;
const HERE_SINGLE: u8 = 5;

const KEYWORDS: &[&str] = &[
    "begin",
    "break",
    "catch",
    "class",
    "configuration",
    "continue",
    "data",
    "define",
    "do",
    "dynamicparam",
    "else",
    "elseif",
    "end",
    "enum",
    "exit",
    "filter",
    "finally",
    "for",
    "foreach",
    "from",
    "function",
    "hidden",
    "if",
    "in",
    "inlinescript",
    "parallel",
    "param",
    "process",
    "return",
    "sequence",
    "static",
    "switch",
    "throw",
    "trap",
    "try",
    "until",
    "using",
    "var",
    "while",
    "workflow",
];

const OPERATORS: &[&str] = &[
    "eq",
    "ne",
    "gt",
    "ge",
    "lt",
    "le",
    "like",
    "notlike",
    "match",
    "notmatch",
    "contains",
    "notcontains",
    "in",
    "notin",
    "replace",
    "and",
    "or",
    "not",
    "xor",
    "band",
    "bor",
    "bnot",
    "bxor",
    "shl",
    "shr",
    "is",
    "isnot",
    "as",
    "split",
    "join",
    "f",
    "ceq",
    "cne",
    "cgt",
    "cge",
    "clt",
    "cle",
    "ieq",
    "ine",
    "clike",
    "cmatch",
    "creplace",
    "csplit",
];

pub(super) fn line(lx: &mut Lexer, mut st: LineState) -> LineState {
    loop {
        match st.mode {
            BLOCK => match lx.find(lx.i, "#>") {
                Some(at) => {
                    lx.emit(at + 2, K::Comment);
                    st.mode = CODE;
                }
                None => {
                    lx.rest(K::Comment);
                    return st;
                }
            },
            DOUBLE => {
                if !double(lx, lx.i) {
                    return st;
                }
                st.mode = CODE;
            }
            SINGLE => {
                if !single(lx, lx.i) {
                    return st;
                }
                st.mode = CODE;
            }
            HERE_DOUBLE | HERE_SINGLE => {
                let close = if st.mode == HERE_DOUBLE { "\"@" } else { "'@" };
                if lx.i == 0 && lx.starts_with(close) {
                    lx.emit(2, K::String);
                    st.mode = CODE;
                } else {
                    if st.mode == HERE_DOUBLE {
                        double_text(lx, lx.len());
                    } else {
                        lx.rest(K::String);
                    }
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

/// Double-quoted text up to `end`: backtick escapes and embedded variables.
fn double_text(lx: &mut Lexer, end: usize) {
    let mut seg = lx.i;
    while lx.i < end {
        match lx.peek() {
            b'`' => {
                lx.push(seg, lx.i, K::String);
                let start = lx.i;
                lx.i += 1;
                if lx.i < end {
                    lx.skip_char();
                }
                lx.push(start, lx.i, K::Escape);
                seg = lx.i;
            }
            b'$' if is_ident_start(lx.peek_at(1)) || matches!(lx.peek_at(1), b'{' | b'(') => {
                lx.push(seg, lx.i, K::String);
                variable(lx);
                seg = lx.i;
            }
            _ => lx.skip_char(),
        }
    }
    lx.push(seg, lx.i, K::String);
}

/// A double-quoted string body (after the opening quote, recorded from `start`) to its
/// closing quote (`""` is an escaped quote); false at the line end.
fn double(lx: &mut Lexer, start: usize) -> bool {
    let mut j = lx.i;
    let close = loop {
        if j >= lx.len() {
            break None;
        }
        match lx.at(j) {
            b'`' => j += 2,
            b'"' if lx.at(j + 1) == b'"' => j += 2,
            b'"' => break Some(j),
            _ => j += 1,
        }
    };
    let end = close.unwrap_or(lx.len()).min(lx.len());
    if start < lx.i {
        lx.push(start, lx.i, K::String);
    }
    double_text(lx, end);
    if let Some(at) = close {
        lx.push(at, at + 1, K::String);
        lx.i = at + 1;
        true
    } else {
        false
    }
}

/// A single-quoted string body (`''` is an escaped quote); false at the line end.
fn single(lx: &mut Lexer, start: usize) -> bool {
    let mut j = lx.i;
    while j < lx.len() {
        if lx.at(j) == b'\'' {
            if lx.at(j + 1) == b'\'' {
                j += 2;
                continue;
            }
            lx.push(start, j + 1, K::String);
            lx.i = j + 1;
            return true;
        }
        j += 1;
    }
    lx.push(start, lx.len(), K::String);
    lx.i = lx.len();
    false
}

/// `$name`, `$env:Path`, `${any name}`, `$_`, `$true` (a constant) at `lx.i`.
fn variable(lx: &mut Lexer) {
    let start = lx.i;
    let next = lx.peek_at(1);
    if next == b'{' {
        let end = lx.find(start, "}").map_or(lx.len(), |at| at + 1);
        lx.emit(end, K::Variable);
        return;
    }
    if next == b'(' {
        // A subexpression: only its sigil is coloured.
        lx.emit(start + 1, K::Variable);
        return;
    }
    let mut end = lx.ident_end(start + 1);
    if lx.at(end) == b':' && is_ident_start(lx.at(end + 1)) {
        end = lx.ident_end(end + 1);
    }
    let name = &lx.s[start + 1..end];
    let kind = if ["true", "false", "null"]
        .iter()
        .any(|c| name.eq_ignore_ascii_case(c))
    {
        K::Constant
    } else {
        K::Variable
    };
    lx.emit(end.max(start + 1), kind);
}

fn token(lx: &mut Lexer, st: &mut LineState) {
    let start = lx.i;
    let c = lx.peek();
    let next = lx.peek_at(1);
    match c {
        b'<' if next == b'#' => match lx.find(start + 2, "#>") {
            Some(at) => lx.emit(at + 2, K::Comment),
            None => {
                lx.rest(K::Comment);
                st.mode = BLOCK;
            }
        },
        b'#' => lx.rest(K::Comment),
        b'@' if matches!(next, b'"' | b'\'') && lx.s[start + 2..].trim().is_empty() => {
            lx.rest(K::String);
            st.mode = if next == b'"' {
                HERE_DOUBLE
            } else {
                HERE_SINGLE
            };
        }
        b'"' => {
            lx.i += 1;
            if !double(lx, start) {
                st.mode = DOUBLE;
            }
        }
        b'\'' => {
            lx.i += 1;
            if !single(lx, start) {
                st.mode = SINGLE;
            }
        }
        b'$' => variable(lx),
        b'-' if next.is_ascii_alphabetic() => {
            let end = lx.word_end(start + 1, b"");
            let word = &lx.s[start + 1..end];
            let kind = if OPERATORS.iter().any(|o| word.eq_ignore_ascii_case(o)) {
                K::Keyword
            } else {
                K::Property
            };
            lx.emit(end, kind);
        }
        b'[' if is_ident_start(next) => {
            // A type literal: `[string]`, `[System.IO.File]`, `[int[]]`.
            let end = lx.word_end(start + 1, b".");
            lx.operator();
            if matches!(lx.at(end), b']' | b'[' | b',') {
                lx.emit(end, K::Type);
            }
        }
        b'0'..=b'9' => {
            let end = lx.number_end(start);
            lx.emit(end, K::Number);
        }
        c if is_ident_start(c) => {
            let end = lx.word_end(start, b"-");
            let word = &lx.s[start..end];
            let kind = if KEYWORDS.iter().any(|k| word.eq_ignore_ascii_case(k)) {
                Some(K::Keyword)
            } else if word.contains('-') && !word.ends_with('-') {
                Some(K::Function)
            } else if lx.prev_non_space(start) == b'.' {
                Some(K::Property)
            } else {
                None
            };
            lx.i = end;
            if let Some(kind) = kind {
                lx.push(start, end, kind);
            }
        }
        _ => lx.operator(),
    }
}
