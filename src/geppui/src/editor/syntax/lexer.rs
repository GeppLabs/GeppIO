//! A byte cursor over one line shared by the tokenizers. Offsets are bytes of the line;
//! every byte at or above 0x80 counts as a word character, so runs never split a character.
use super::{Token, TokenKind};

pub(super) struct Lexer<'a> {
    pub s: &'a str,
    pub b: &'a [u8],
    pub i: usize,
    pub out: &'a mut Vec<Token>,
}

pub(super) fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c >= 0x80
}

pub(super) fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

impl<'a> Lexer<'a> {
    pub fn new(s: &'a str, out: &'a mut Vec<Token>) -> Self {
        Self {
            s,
            b: s.as_bytes(),
            i: 0,
            out,
        }
    }

    /// A lexer over `self.s[..end]` from `start` writing to the same tokens.
    pub fn sub<'b>(&'b mut self, start: usize, end: usize) -> Lexer<'b> {
        Lexer {
            s: &self.s[..end],
            b: &self.b[..end],
            i: start,
            out: self.out,
        }
    }

    pub fn len(&self) -> usize {
        self.b.len()
    }
    pub fn eof(&self) -> bool {
        self.i >= self.b.len()
    }
    pub fn peek(&self) -> u8 {
        self.at(self.i)
    }
    pub fn peek_at(&self, k: usize) -> u8 {
        self.at(self.i + k)
    }
    pub fn at(&self, i: usize) -> u8 {
        self.b.get(i).copied().unwrap_or(0)
    }
    pub fn starts_with(&self, pattern: &str) -> bool {
        self.b[self.i.min(self.b.len())..].starts_with(pattern.as_bytes())
    }
    /// Where `pattern` next starts at or after `from`.
    pub fn find(&self, from: usize, pattern: &str) -> Option<usize> {
        self.s
            .get(from.min(self.s.len())..)?
            .find(pattern)
            .map(|at| from + at)
    }

    /// Records `start..end` as `kind`, joining an adjacent token of the same kind.
    pub fn push(&mut self, start: usize, end: usize, kind: TokenKind) {
        if end <= start {
            return;
        }
        if let Some(last) = self.out.last_mut()
            && last.kind == kind
            && last.end as usize == start
        {
            last.end = end as u32;
            return;
        }
        self.out.push(Token {
            start: start as u32,
            end: end as u32,
            kind,
        });
    }
    /// Records `self.i..end` as `kind` and moves to `end`.
    pub fn emit(&mut self, end: usize, kind: TokenKind) {
        let end = end.min(self.b.len());
        self.push(self.i, end, kind);
        self.i = end;
    }
    /// Records the rest of the line as `kind`.
    pub fn rest(&mut self, kind: TokenKind) {
        self.emit(self.b.len(), kind);
    }

    pub fn skip_spaces(&mut self) {
        while matches!(self.peek(), b' ' | b'\t') {
            self.i += 1;
        }
    }
    /// The first non-space byte at or after `from` and where it is.
    pub fn next_non_space(&self, from: usize) -> (usize, u8) {
        let mut j = from;
        while matches!(self.at(j), b' ' | b'\t') {
            j += 1;
        }
        (j, self.at(j))
    }
    /// The last non-space byte before `before` (0 when none).
    pub fn prev_non_space(&self, before: usize) -> u8 {
        self.b[..before.min(self.b.len())]
            .iter()
            .rev()
            .copied()
            .find(|&c| c != b' ' && c != b'\t')
            .unwrap_or(0)
    }
    /// The end of the identifier starting at `from`.
    pub fn ident_end(&self, from: usize) -> usize {
        let mut j = from;
        while is_ident(self.at(j)) {
            j += 1;
        }
        j
    }
    /// The end of a run of identifier bytes and the extra bytes in `also` (`-`, `$`, …).
    pub fn word_end(&self, from: usize, also: &[u8]) -> usize {
        let mut j = from;
        while j < self.b.len() && (is_ident(self.b[j]) || also.contains(&self.b[j])) {
            j += 1;
        }
        j
    }
    /// The end of a number starting at `from`: radix prefixes, digit separators, a fraction,
    /// an exponent and any suffix letters (`1_000`, `0xff`, `1.5e-3`, `10n`, `2u8`, `12px`).
    pub fn number_end(&self, from: usize) -> usize {
        let mut j = from;
        if self.at(j) == b'.' {
            j += 1;
        }
        loop {
            let c = self.at(j);
            if c.is_ascii_alphanumeric() || c == b'_' {
                if matches!(c, b'e' | b'E')
                    && matches!(self.at(j + 1), b'+' | b'-')
                    && self.at(j + 2).is_ascii_digit()
                    && !self.b[from..j].starts_with(b"0x")
                {
                    j += 2;
                    continue;
                }
                j += 1;
            } else if c == b'.' && self.at(j + 1).is_ascii_digit() {
                j += 1;
            } else {
                break;
            }
        }
        j
    }

    /// Scans a quoted string body from `self.i` (just after the opening quote) to the closing
    /// `quote`, recording escapes (`\x`) as [`TokenKind::Escape`] when `escapes`. Returns
    /// whether it closed on this line; on success `self.i` is after the quote.
    pub fn string_body(&mut self, quote: u8, escapes: bool, mut seg: usize) -> bool {
        while !self.eof() {
            let c = self.peek();
            if c == quote {
                self.i += 1;
                self.push(seg, self.i, TokenKind::String);
                return true;
            }
            if escapes && c == b'\\' {
                self.push(seg, self.i, TokenKind::String);
                let start = self.i;
                self.i += 1;
                self.escape_tail();
                self.push(start, self.i, TokenKind::Escape);
                seg = self.i;
                continue;
            }
            self.i += 1;
        }
        self.push(seg, self.i, TokenKind::String);
        false
    }

    /// After a backslash: the rest of an escape (`n`, `x41`, `u{1F600}`, `u0041`, octal).
    pub fn escape_tail(&mut self) {
        match self.peek() {
            0 => {}
            b'x' => {
                self.i += 1;
                let mut k = 0;
                while k < 2 && self.peek().is_ascii_hexdigit() {
                    self.i += 1;
                    k += 1;
                }
            }
            b'u' if self.peek_at(1) == b'{' => {
                self.i += 2;
                while self.peek().is_ascii_hexdigit() {
                    self.i += 1;
                }
                if self.peek() == b'}' {
                    self.i += 1;
                }
            }
            b'u' => {
                self.i += 1;
                let mut k = 0;
                while k < 4 && self.peek().is_ascii_hexdigit() {
                    self.i += 1;
                    k += 1;
                }
            }
            c if c >= 0x80 => {
                // A whole multi-byte character.
                let len = self.s[self.i..].chars().next().map_or(1, char::len_utf8);
                self.i += len;
            }
            _ => self.i += 1,
        }
    }

    /// One punctuation or operator character as [`TokenKind::Operator`].
    pub fn operator(&mut self) {
        let start = self.i;
        let len = self.s[self.i..].chars().next().map_or(1, char::len_utf8);
        self.i += len;
        self.push(start, self.i, TokenKind::Operator);
    }
    /// One character of plain text.
    pub fn skip_char(&mut self) {
        let len = self.s[self.i..].chars().next().map_or(1, char::len_utf8);
        self.i += len;
    }
}
