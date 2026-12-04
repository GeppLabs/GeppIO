//! Markdown: headings, emphasis and strong emphasis, inline code, fenced code blocks (the
//! JavaScript, TypeScript, JSON, CSS, Rust, PowerShell, YAML and TOML ones highlighted in
//! their language), links and images, block quotes, list markers, rules, escapes, entities
//! and HTML comments across lines.
//!
//! State: `mode` 1 inside an HTML comment. Inside a fence `host` is 1, `host_aux` holds the
//! fence character (1 backtick, 2 tilde) and length (`<< 2`), `embed` the fence language and
//! the other fields belong to its tokenizer.
use super::lexer::Lexer;
use super::{Language, LineState, TokenKind as K, run};

const COMMENT: u8 = 1;
const FENCE: u8 = 1;

/// Fence languages highlighted inside the block (their state needs no `host` fields).
fn embeddable(language: Language) -> bool {
    !matches!(
        language,
        Language::PlainText | Language::Html | Language::Markdown
    )
}

pub(super) fn line(lx: &mut Lexer, st: LineState) -> LineState {
    let (indent, first) = lx.next_non_space(0);
    if st.host == FENCE {
        let ch = if st.host_aux & 3 == 1 { b'`' } else { b'~' };
        let need = usize::from(st.host_aux >> 2);
        let mut j = indent;
        while lx.at(j) == ch {
            j += 1;
        }
        if indent <= 3 && j - indent >= need && lx.s[j..].trim().is_empty() {
            lx.rest(K::Code);
            return LineState::default();
        }
        let language = Language::from_code(st.embed);
        if !embeddable(language) {
            lx.rest(K::Code);
            return st;
        }
        let inner = LineState {
            host: 0,
            host_aux: 0,
            embed: 0,
            ..st
        };
        let after = run(language, lx, inner);
        return LineState {
            host: FENCE,
            host_aux: st.host_aux,
            embed: st.embed,
            ..after
        };
    }
    let mut st = st;
    if st.mode == COMMENT {
        match lx.find(0, "-->") {
            Some(at) => {
                lx.emit(at + 3, K::Comment);
                st.mode = 0;
            }
            None => {
                lx.rest(K::Comment);
                return st;
            }
        }
    } else if indent <= 3 {
        // Block constructs at the line start.
        let run_of = |c: u8| {
            let mut j = indent;
            while lx.at(j) == c {
                j += 1;
            }
            j - indent
        };
        if matches!(first, b'`' | b'~') && run_of(first) >= 3 {
            let len = run_of(first);
            let info = lx.s[indent + len..].trim();
            if first == b'~' || !info.contains('`') {
                let language = Language::from_id(info.split_whitespace().next().unwrap_or(""));
                lx.rest(K::Code);
                return LineState {
                    host: FENCE,
                    host_aux: (if first == b'`' { 1 } else { 2 }) | ((len.min(63) as u8) << 2),
                    embed: if embeddable(language) {
                        language.code()
                    } else {
                        0
                    },
                    ..LineState::default()
                };
            }
        }
        if first == b'#' {
            let n = run_of(b'#');
            if n <= 6 && matches!(lx.at(indent + n), b' ' | b'\t' | 0) {
                lx.rest(K::Heading);
                return st;
            }
        }
        let trimmed = lx.s.trim();
        if trimmed.len() >= 3 && trimmed.bytes().all(|b| b == b'=') {
            lx.rest(K::Heading);
            return st;
        }
        if trimmed.len() >= 3 {
            let mark = trimmed.as_bytes()[0];
            if matches!(mark, b'-' | b'*' | b'_')
                && trimmed.bytes().all(|b| b == mark || b == b' ')
                && trimmed.bytes().filter(|&b| b == mark).count() >= 3
            {
                lx.rest(K::Meta);
                return st;
            }
        }
        lx.i = indent;
        while lx.peek() == b'>' {
            lx.emit(lx.i + 1, K::Keyword);
            lx.skip_spaces();
        }
        let c = lx.peek();
        if matches!(c, b'-' | b'*' | b'+') && matches!(lx.peek_at(1), b' ' | b'\t') {
            lx.emit(lx.i + 1, K::Keyword);
        } else if c.is_ascii_digit() {
            let mut j = lx.i;
            while lx.at(j).is_ascii_digit() {
                j += 1;
            }
            if matches!(lx.at(j), b'.' | b')') && matches!(lx.at(j + 1), b' ' | b'\t') {
                lx.emit(j + 1, K::Keyword);
            }
        }
    }
    inline(lx, st)
}

fn inline(lx: &mut Lexer, mut st: LineState) -> LineState {
    while !lx.eof() {
        let start = lx.i;
        let c = lx.peek();
        let next = lx.peek_at(1);
        match c {
            b'\\' if next.is_ascii_punctuation() => lx.emit(start + 2, K::Escape),
            b'`' => {
                let mut n = 0;
                while lx.at(start + n) == b'`' {
                    n += 1;
                }
                let fence = &lx.s[start..start + n];
                match lx.find(start + n, fence) {
                    Some(at) => lx.emit(at + n, K::Code),
                    None => lx.i = start + n,
                }
            }
            b'*' | b'_' => emphasis(lx),
            b'!' if next == b'[' => {
                if !link(lx, start, start + 1) {
                    lx.i = start + 2;
                }
            }
            b'[' => {
                if !link(lx, start, start) {
                    lx.i = start + 1;
                }
            }
            b'<' if lx.starts_with("<!--") => match lx.find(start + 4, "-->") {
                Some(at) => lx.emit(at + 3, K::Comment),
                None => {
                    lx.rest(K::Comment);
                    st.mode = COMMENT;
                    return st;
                }
            },
            b'<' if next.is_ascii_alphabetic() || next == b'/' => match lx.find(start, ">") {
                Some(at) => {
                    let inner = &lx.s[start + 1..at];
                    let kind = if inner.contains("://") || inner.contains('@') {
                        K::Link
                    } else {
                        K::Tag
                    };
                    lx.emit(at + 1, kind);
                }
                None => lx.i += 1,
            },
            b'&' => {
                let end = lx.word_end(start + 1, b"#");
                if end > start + 1 && lx.at(end) == b';' {
                    lx.emit(end + 1, K::Escape);
                } else {
                    lx.i += 1;
                }
            }
            _ => {
                let skip = lx.s[start..].chars().next().map_or(1, char::len_utf8);
                let rest = &lx.s[start + skip..];
                lx.i = rest
                    .find(['\\', '`', '*', '_', '!', '[', '<', '&'])
                    .map_or(lx.len(), |at| start + skip + at);
            }
        }
    }
    st
}

/// `*x*`, `_x_` (emphasis) and `**x**`, `__x__` (strong) closed on the same line.
fn emphasis(lx: &mut Lexer) {
    let start = lx.i;
    let c = lx.peek();
    let mut n = 0;
    while lx.at(start + n) == c {
        n += 1;
    }
    let alnum = |b: u8| b.is_ascii_alphanumeric() || b >= 0x80;
    let opens = !matches!(lx.at(start + n), b' ' | b'\t' | 0)
        && (c == b'*' || start == 0 || !alnum(lx.at(start - 1)));
    if opens {
        let mut j = start + n;
        while j < lx.len() {
            if lx.at(j) == c && !matches!(lx.at(j - 1), b' ' | b'\t') {
                let mut m = 0;
                while lx.at(j + m) == c {
                    m += 1;
                }
                if m >= n.min(2) && (c == b'*' || !alnum(lx.at(j + m))) {
                    let kind = if n >= 2 { K::Strong } else { K::Emphasis };
                    lx.emit(j + m.min(n), kind);
                    return;
                }
                j += m;
                continue;
            }
            j += 1;
        }
    }
    lx.i = start + n;
}

/// `[text](url)`, `[text][ref]` or a reference definition `[ref]: url`, from `start` (the
/// `!` of an image) with its `[` at `open`.
fn link(lx: &mut Lexer, start: usize, open: usize) -> bool {
    let Some(close) = lx.find(open + 1, "]") else {
        return false;
    };
    let end = match lx.at(close + 1) {
        b'(' => lx.find(close + 2, ")").map(|at| at + 1),
        b'[' => lx.find(close + 2, "]").map(|at| at + 1),
        b':' if start == lx.next_non_space(0).0 => {
            lx.emit(close + 2, K::Link);
            lx.rest(K::String);
            return true;
        }
        _ => None,
    };
    match end {
        Some(end) => {
            lx.i = start;
            lx.emit(end, K::Link);
            true
        }
        None => false,
    }
}
