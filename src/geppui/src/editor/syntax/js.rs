//! JavaScript and TypeScript (with JSX basics): comments, strings with escapes, template
//! literals with nested `${…}` across lines, regular expression literals where an
//! expression may start, numbers, keywords, types (capitalized identifiers and TypeScript's
//! primitives), calls, properties, decorators and JSX tags with their attributes.
//!
//! State: `mode` (code, block comment, template, continued string, JSX tag), `depth` open
//! `${` levels, `aux` braces open in the innermost level, `stack` the outer levels' braces
//! (4 bits each).
use super::lexer::{Lexer, is_ident_start};
use super::{LineState, TokenKind as K};

const CODE: u8 = 0;
const BLOCK: u8 = 1;
const TEMPLATE: u8 = 2;
const SINGLE: u8 = 3;
const DOUBLE: u8 = 4;
const JSX: u8 = 5;

const KEYWORDS: &[&str] = &[
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "constructor",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "finally",
    "for",
    "from",
    "function",
    "get",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "of",
    "return",
    "set",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

const TS_KEYWORDS: &[&str] = &[
    "abstract",
    "accessor",
    "as",
    "asserts",
    "declare",
    "enum",
    "global",
    "implements",
    "infer",
    "interface",
    "is",
    "keyof",
    "module",
    "namespace",
    "out",
    "override",
    "package",
    "private",
    "protected",
    "public",
    "readonly",
    "require",
    "satisfies",
    "type",
    "unique",
];

const TS_TYPES: &[&str] = &[
    "any", "bigint", "boolean", "never", "number", "object", "string", "symbol", "unknown",
];

const CONSTANTS: &[&str] = &["true", "false", "null", "undefined", "NaN", "Infinity"];

/// Keywords after which an expression (a regex, a JSX element) may start.
const EXPRESSION_KEYWORDS: &[&str] = &[
    "return",
    "typeof",
    "instanceof",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "throw",
    "case",
    "do",
    "else",
    "yield",
    "await",
    "default",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Prev {
    /// An expression may start here.
    Expression,
    /// A value just ended (an operator follows).
    Value,
}

pub(super) fn line(lx: &mut Lexer, mut st: LineState, ts: bool) -> LineState {
    let mut prev = Prev::Expression;
    loop {
        match st.mode {
            BLOCK => match lx.find(lx.i, "*/") {
                Some(at) => {
                    lx.emit(at + 2, K::Comment);
                    st.mode = CODE;
                }
                None => {
                    lx.rest(K::Comment);
                    return st;
                }
            },
            SINGLE | DOUBLE => {
                let quote = if st.mode == SINGLE { b'\'' } else { b'"' };
                let seg = lx.i;
                if lx.string_body(quote, true, seg) {
                    st.mode = CODE;
                    prev = Prev::Value;
                } else {
                    if !continues(lx.s) {
                        st.mode = CODE;
                    }
                    return st;
                }
            }
            TEMPLATE => {
                if !template(lx, &mut st) {
                    return st;
                }
                prev = Prev::Value;
            }
            JSX => {
                jsx_tag(lx, &mut st, ts);
                if st.mode == JSX {
                    return st;
                }
                prev = Prev::Value;
            }
            _ => {
                lx.skip_spaces();
                if lx.eof() {
                    return st;
                }
                token(lx, &mut st, &mut prev, ts);
            }
        }
    }
}

/// A string continues on the next line after an odd run of trailing backslashes.
fn continues(line: &str) -> bool {
    line.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1
}

/// Template text up to its end (back to code), a `${` (into code) or the line end (false).
fn template(lx: &mut Lexer, st: &mut LineState) -> bool {
    let mut seg = lx.i;
    while !lx.eof() {
        match lx.peek() {
            b'`' => {
                lx.i += 1;
                lx.push(seg, lx.i, K::String);
                st.mode = CODE;
                return true;
            }
            b'\\' => {
                lx.push(seg, lx.i, K::String);
                let start = lx.i;
                lx.i += 1;
                lx.escape_tail();
                lx.push(start, lx.i, K::Escape);
                seg = lx.i;
            }
            b'$' if lx.peek_at(1) == b'{' => {
                lx.push(seg, lx.i, K::String);
                let start = lx.i;
                lx.i += 2;
                lx.push(start, lx.i, K::Operator);
                if st.depth < 8 {
                    st.stack = (st.stack << 4) | u32::from(st.aux.min(15));
                    st.depth += 1;
                }
                st.aux = 0;
                st.mode = CODE;
                return true;
            }
            _ => lx.i += 1,
        }
    }
    lx.push(seg, lx.i, K::String);
    false
}

fn token(lx: &mut Lexer, st: &mut LineState, prev: &mut Prev, ts: bool) {
    let start = lx.i;
    let c = lx.peek();
    let next = lx.peek_at(1);
    match c {
        b'/' if next == b'/' => lx.rest(K::Comment),
        b'/' if next == b'*' => match lx.find(start + 2, "*/") {
            Some(at) => lx.emit(at + 2, K::Comment),
            None => {
                lx.rest(K::Comment);
                st.mode = BLOCK;
            }
        },
        b'\'' | b'"' => {
            lx.i += 1;
            if !lx.string_body(c, true, start) && continues(lx.s) {
                st.mode = if c == b'\'' { SINGLE } else { DOUBLE };
            }
            *prev = Prev::Value;
        }
        b'`' => {
            lx.i += 1;
            lx.push(start, lx.i, K::String);
            st.mode = TEMPLATE;
        }
        b'0'..=b'9' => {
            let end = lx.number_end(start);
            lx.emit(end, K::Number);
            *prev = Prev::Value;
        }
        b'.' if next.is_ascii_digit() => {
            let end = lx.number_end(start);
            lx.emit(end, K::Number);
            *prev = Prev::Value;
        }
        b'@' if is_ident_start(next) => {
            let end = lx.ident_end(start + 1);
            lx.emit(end, K::Meta);
            *prev = Prev::Expression;
        }
        b'#' if is_ident_start(next) => {
            let end = lx.ident_end(start + 1);
            lx.emit(end, K::Property);
            *prev = Prev::Value;
        }
        c if is_ident_start(c) || c == b'$' => identifier(lx, prev, ts),
        b'/' if *prev == Prev::Expression && regex(lx) => *prev = Prev::Value,
        b'<' if next == b'/' && (is_ident_start(lx.peek_at(2)) || lx.peek_at(2) == b'>') => {
            // A JSX closing tag.
            lx.emit(start + 2, K::Operator);
            let end = lx.word_end(lx.i, b".-:");
            lx.emit(end, K::Tag);
            lx.skip_spaces();
            if lx.peek() == b'>' {
                lx.operator();
            }
            *prev = Prev::Value;
        }
        b'<' if *prev == Prev::Expression && (is_ident_start(next) || next == b'>') => {
            lx.emit(start + 1, K::Operator);
            let end = lx.word_end(lx.i, b".-:");
            lx.emit(end, K::Tag);
            st.mode = JSX;
        }
        b'{' => {
            if st.depth > 0 {
                st.aux = st.aux.saturating_add(1);
            }
            lx.operator();
            *prev = Prev::Expression;
        }
        b'}' => {
            lx.operator();
            if st.depth > 0 {
                if st.aux == 0 {
                    st.depth -= 1;
                    st.aux = (st.stack & 0xf) as u8;
                    st.stack >>= 4;
                    st.mode = TEMPLATE;
                } else {
                    st.aux -= 1;
                }
            }
            *prev = Prev::Value;
        }
        b')' | b']' => {
            lx.operator();
            *prev = Prev::Value;
        }
        _ => {
            lx.operator();
            *prev = Prev::Expression;
        }
    }
}

fn identifier(lx: &mut Lexer, prev: &mut Prev, ts: bool) {
    let start = lx.i;
    let end = lx.word_end(start, b"$");
    let word = &lx.s[start..end];
    let spread = start >= 3 && &lx.b[start - 3..start] == b"...";
    let after_dot = !spread && lx.prev_non_space(start) == b'.';
    let (_, next) = lx.next_non_space(end);
    let keyword = !after_dot
        && (KEYWORDS.contains(&word)
            || (ts && (TS_KEYWORDS.contains(&word) || TS_TYPES.contains(&word)))
            || CONSTANTS.contains(&word));
    let kind = if keyword {
        Some(if CONSTANTS.contains(&word) {
            K::Constant
        } else if TS_TYPES.contains(&word) {
            K::Type
        } else {
            K::Keyword
        })
    } else if next == b'(' {
        Some(K::Function)
    } else if after_dot {
        Some(K::Property)
    } else if word.as_bytes()[0].is_ascii_uppercase() {
        Some(K::Type)
    } else {
        None
    };
    lx.i = end;
    if let Some(kind) = kind {
        lx.push(start, end, kind);
    }
    *prev = if keyword && EXPRESSION_KEYWORDS.contains(&word) {
        Prev::Expression
    } else {
        Prev::Value
    };
}

/// A regular expression literal from the `/` at `lx.i` to its flags, on this line only.
fn regex(lx: &mut Lexer) -> bool {
    let mut j = lx.i + 1;
    let mut class = false;
    loop {
        if j >= lx.len() {
            return false;
        }
        match lx.at(j) {
            b'\\' => j += 2,
            b'[' => {
                class = true;
                j += 1;
            }
            b']' => {
                class = false;
                j += 1;
            }
            b'/' if !class => break,
            _ => j += 1,
        }
    }
    j += 1;
    while lx.at(j).is_ascii_alphabetic() {
        j += 1;
    }
    lx.emit(j, K::Regex);
    true
}

/// The `}` closing the `{` at `open` on this line, skipping quoted text.
fn matching_brace(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut j = open;
    while j < b.len() {
        match b[j] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(j);
                }
            }
            q @ (b'\'' | b'"' | b'`') => {
                j += 1;
                while j < b.len() && b[j] != q {
                    if b[j] == b'\\' {
                        j += 1;
                    }
                    j += 1;
                }
            }
            _ => {}
        }
        j += 1;
    }
    None
}

/// Attributes of a JSX tag up to its `>` or `/>` (back to code) or the line end.
fn jsx_tag(lx: &mut Lexer, st: &mut LineState, ts: bool) {
    loop {
        lx.skip_spaces();
        if lx.eof() {
            return;
        }
        match lx.peek() {
            b'/' if lx.peek_at(1) == b'>' => {
                lx.emit(lx.i + 2, K::Operator);
                st.mode = CODE;
                return;
            }
            b'>' => {
                lx.operator();
                st.mode = CODE;
                return;
            }
            q @ (b'"' | b'\'') => {
                let start = lx.i;
                lx.i += 1;
                lx.string_body(q, false, start);
            }
            b'{' => {
                let Some(close) = matching_brace(lx.b, lx.i) else {
                    st.mode = CODE;
                    return;
                };
                lx.operator();
                {
                    let mut inner = lx.sub(lx.i, close);
                    line(&mut inner, LineState::default(), ts);
                }
                lx.i = close;
                lx.operator();
            }
            c if is_ident_start(c) => {
                let end = lx.word_end(lx.i, b"-:");
                lx.emit(end, K::Attribute);
            }
            _ => lx.operator(),
        }
    }
}
