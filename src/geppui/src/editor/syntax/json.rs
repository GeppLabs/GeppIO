//! JSON with comments: keys (a string followed by `:`), string values with escapes, numbers,
//! `true`/`false`/`null`, punctuation, and `//` and `/* */` comments. State: `mode` 1 inside a
//! block comment.
use super::lexer::Lexer;
use super::{LineState, TokenKind as K};

const BLOCK: u8 = 1;

pub(super) fn line(lx: &mut Lexer, mut st: LineState) -> LineState {
    loop {
        if st.mode == BLOCK {
            match lx.find(lx.i, "*/") {
                Some(at) => {
                    lx.emit(at + 2, K::Comment);
                    st.mode = 0;
                }
                None => {
                    lx.rest(K::Comment);
                    return st;
                }
            }
        }
        lx.skip_spaces();
        if lx.eof() {
            return st;
        }
        let start = lx.i;
        match lx.peek() {
            b'/' if lx.peek_at(1) == b'/' => lx.rest(K::Comment),
            b'/' if lx.peek_at(1) == b'*' => match lx.find(start + 2, "*/") {
                Some(at) => lx.emit(at + 2, K::Comment),
                None => {
                    lx.rest(K::Comment);
                    return LineState { mode: BLOCK, ..st };
                }
            },
            b'"' => {
                // Decide the kind first: a key is followed by a colon.
                let mut j = start + 1;
                while j < lx.len() && lx.at(j) != b'"' {
                    if lx.at(j) == b'\\' {
                        j += 1;
                    }
                    j += 1;
                }
                let (_, after) = lx.next_non_space(j + 1);
                if after == b':' {
                    lx.emit((j + 1).min(lx.len()), K::Property);
                } else {
                    lx.i += 1;
                    lx.string_body(b'"', true, start);
                }
            }
            b'-' | b'0'..=b'9' => {
                let end = lx.number_end(start + 1);
                lx.emit(end, K::Number);
            }
            c if c.is_ascii_alphabetic() => {
                let end = lx.ident_end(start);
                let word = &lx.s[start..end];
                if matches!(word, "true" | "false" | "null") {
                    lx.emit(end, K::Constant);
                } else {
                    lx.i = end;
                }
            }
            _ => lx.operator(),
        }
    }
}
