//! CSS: comments across lines, selectors (tags, classes, ids, pseudo-classes), at-rules,
//! properties, values (keywords, numbers with units, colours, functions, strings) and
//! `!important`. State: `mode` 1 inside a comment, `aux` the braces open, `depth` 1 inside a
//! declaration's value.
use super::lexer::{Lexer, is_ident};
use super::{LineState, TokenKind as K};

const COMMENT: u8 = 1;

fn is_css_ident(c: u8) -> bool {
    is_ident(c) || c == b'-'
}

pub(super) fn line(lx: &mut Lexer, mut st: LineState) -> LineState {
    loop {
        if st.mode == COMMENT {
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
        let in_block = st.aux > 0;
        let in_value = st.depth == 1;
        let c = lx.peek();
        let next = lx.peek_at(1);
        match c {
            b'/' if next == b'*' => match lx.find(start + 2, "*/") {
                Some(at) => lx.emit(at + 2, K::Comment),
                None => {
                    lx.rest(K::Comment);
                    st.mode = COMMENT;
                    return st;
                }
            },
            b'"' | b'\'' => {
                lx.i += 1;
                lx.string_body(c, true, start);
            }
            b'@' => {
                let end = lx.word_end(start + 1, b"-");
                lx.emit(end, K::Keyword);
            }
            b'{' => {
                st.aux = st.aux.saturating_add(1);
                st.depth = 0;
                lx.operator();
            }
            b'}' => {
                st.aux = st.aux.saturating_sub(1);
                st.depth = 0;
                lx.operator();
            }
            b';' => {
                st.depth = 0;
                lx.operator();
            }
            b':' if in_block && !in_value && next != b':' && !selector_ahead(lx) => {
                st.depth = 1;
                lx.operator();
            }
            b'!' if lx.s[start + 1..].trim_start().starts_with("important") => {
                let at = lx.find(start, "important").unwrap_or(start) + "important".len();
                lx.emit(at, K::Keyword);
            }
            b'#' if in_value => {
                let end = lx.word_end(start + 1, b"");
                lx.emit(end, K::Number);
            }
            b'#' | b'.' if !in_value && is_css_ident(next) => {
                let end = lx.word_end(start + 1, b"-");
                lx.emit(end, K::Tag);
            }
            b':' if !in_value => {
                // A pseudo-class or pseudo-element of a selector.
                let mut j = start + 1;
                if lx.at(j) == b':' {
                    j += 1;
                }
                let end = lx.word_end(j, b"-");
                lx.emit(end, K::Tag);
            }
            b'0'..=b'9' => {
                let end = number(lx, start);
                lx.emit(end, K::Number);
            }
            b'.' | b'-' | b'+'
                if in_value
                    && (next.is_ascii_digit()
                        || (next == b'.' && lx.peek_at(2).is_ascii_digit())) =>
            {
                let end = number(lx, start + 1);
                lx.emit(end, K::Number);
            }
            c if is_css_ident(c) => {
                let end = lx.word_end(start, b"-");
                let (_, after) = lx.next_non_space(end);
                let kind = if !in_block {
                    K::Tag
                } else if in_value {
                    if after == b'(' {
                        K::Function
                    } else {
                        K::Constant
                    }
                } else if after == b':' && !selector_ahead_from(lx, end) {
                    K::Attribute
                } else {
                    K::Tag
                };
                lx.emit(end, kind);
            }
            _ => lx.operator(),
        }
    }
}

/// A number with its unit or percent sign.
fn number(lx: &Lexer, from: usize) -> usize {
    let mut end = lx.number_end(from);
    if lx.at(end) == b'%' {
        end += 1;
    }
    end
}

/// The rest of the line opens a rule (`a:hover {`) rather than holding a declaration.
fn selector_ahead(lx: &Lexer) -> bool {
    selector_ahead_from(lx, lx.i)
}

fn selector_ahead_from(lx: &Lexer, from: usize) -> bool {
    let rest = &lx.s[from..];
    match (rest.find('{'), rest.find(';')) {
        (Some(brace), Some(semi)) => brace < semi,
        (Some(_), None) => true,
        _ => false,
    }
}
