//! HTML: comments and tags across lines, attribute names and values, the doctype, entities,
//! and the contents of `<script>` and `<style>` through the JavaScript and CSS tokenizers.
//!
//! State: without an embedded language `mode` is the HTML mode, `aux` the element whose
//! contents follow the tag being read (script or style) and `depth` the quote of an
//! attribute value spanning lines. Inside a script or style `host` names it and the other
//! fields belong to the embedded tokenizer.
use super::lexer::{Lexer, is_ident_start};
use super::{Language, LineState, TokenKind as K, run};

const TEXT: u8 = 0;
const COMMENT: u8 = 1;
const TAG: u8 = 2;
const VALUE: u8 = 3;

const SCRIPT: u8 = 1;
const STYLE: u8 = 2;

pub(super) fn line(lx: &mut Lexer, mut st: LineState) -> LineState {
    loop {
        if st.host != 0 {
            let (close, language) = if st.host == SCRIPT {
                ("</script", Language::JavaScript)
            } else {
                ("</style", Language::Css)
            };
            let end = find_ci(lx, close).unwrap_or(lx.len());
            let inner = LineState { host: 0, ..st };
            let after = {
                let mut sub = lx.sub(lx.i, end);
                run(language, &mut sub, inner)
            };
            lx.i = end;
            if end == lx.len() {
                return LineState {
                    host: st.host,
                    ..after
                };
            }
            st = LineState::default();
            continue;
        }
        match st.mode {
            COMMENT => match lx.find(lx.i, "-->") {
                Some(at) => {
                    lx.emit(at + 3, K::Comment);
                    st.mode = TEXT;
                }
                None => {
                    lx.rest(K::Comment);
                    return st;
                }
            },
            TAG => {
                tag(lx, &mut st);
                if st.mode == TAG {
                    return st;
                }
            }
            VALUE => {
                let quote = st.depth;
                let start = lx.i;
                if lx.string_body(quote, false, start) {
                    st.mode = TAG;
                    st.depth = 0;
                } else {
                    return st;
                }
            }
            _ => {
                if lx.eof() {
                    return st;
                }
                text(lx, &mut st);
            }
        }
    }
}

/// Where `pattern` (lowercase ASCII) next starts, ignoring case.
fn find_ci(lx: &Lexer, pattern: &str) -> Option<usize> {
    let p = pattern.as_bytes();
    (lx.i..lx.len().saturating_sub(p.len() - 1))
        .find(|&j| lx.b[j..j + p.len()].eq_ignore_ascii_case(p))
}

fn text(lx: &mut Lexer, st: &mut LineState) {
    let start = lx.i;
    let c = lx.peek();
    let next = lx.peek_at(1);
    if lx.starts_with("<!--") {
        match lx.find(start + 4, "-->") {
            Some(at) => lx.emit(at + 3, K::Comment),
            None => {
                lx.rest(K::Comment);
                st.mode = COMMENT;
            }
        }
    } else if c == b'<' && next == b'!' {
        let end = lx.find(start, ">").map_or(lx.len(), |at| at + 1);
        lx.emit(end, K::Meta);
    } else if c == b'<' && next == b'/' && is_ident_start(lx.peek_at(2)) {
        lx.emit(start + 2, K::Operator);
        let end = lx.word_end(lx.i, b"-:");
        lx.emit(end, K::Tag);
        lx.skip_spaces();
        if lx.peek() == b'>' {
            lx.operator();
        }
    } else if c == b'<' && is_ident_start(next) {
        lx.emit(start + 1, K::Operator);
        let end = lx.word_end(lx.i, b"-:");
        let name = &lx.s[lx.i..end];
        st.aux = if name.eq_ignore_ascii_case("script") {
            SCRIPT
        } else if name.eq_ignore_ascii_case("style") {
            STYLE
        } else {
            0
        };
        lx.emit(end, K::Tag);
        st.mode = TAG;
    } else if c == b'&' {
        let end = lx.word_end(start + 1, b"#");
        if lx.at(end) == b';' && end > start + 1 {
            lx.emit(end + 1, K::Escape);
        } else {
            lx.i += 1;
        }
    } else {
        // Plain text up to the next tag or entity.
        let skip = lx.s[start..].chars().next().map_or(1, char::len_utf8);
        let rest = &lx.s[start + skip..];
        let end = rest
            .find(['<', '&'])
            .map_or(lx.len(), |at| start + skip + at);
        lx.i = end;
    }
}

/// Attributes up to the tag's end, then the element's contents (script or style).
fn tag(lx: &mut Lexer, st: &mut LineState) {
    loop {
        lx.skip_spaces();
        if lx.eof() {
            return;
        }
        match lx.peek() {
            b'/' if lx.peek_at(1) == b'>' => {
                lx.emit(lx.i + 2, K::Operator);
                *st = LineState::default();
                return;
            }
            b'>' => {
                lx.operator();
                let host = st.aux;
                *st = LineState {
                    host,
                    ..LineState::default()
                };
                return;
            }
            q @ (b'"' | b'\'') => {
                let start = lx.i;
                lx.i += 1;
                if !lx.string_body(q, false, start) {
                    st.mode = VALUE;
                    st.depth = q;
                    return;
                }
            }
            b'=' => lx.operator(),
            _ => {
                let start = lx.i;
                let mut end = start;
                while end < lx.len()
                    && !matches!(lx.at(end), b' ' | b'\t' | b'=' | b'>' | b'/' | b'"' | b'\'')
                {
                    end += 1;
                }
                if end == start {
                    lx.operator();
                } else {
                    let unquoted = lx.prev_non_space(start) == b'=';
                    lx.emit(end, if unquoted { K::String } else { K::Attribute });
                }
            }
        }
    }
}
