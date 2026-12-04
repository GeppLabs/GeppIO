//! The editor's text: one LF-only string with every line start indexed in UTF-8 bytes and in
//! UTF-16 units. Suited to documents up to a few MiB: an edit moves the tail of the string
//! once and shifts the later line starts, and every lookup is a binary search.
//!
//! Offsets are UTF-8 byte offsets; UTF-16 offsets exist for platform text input and for
//! hosts whose formats count UTF-16 units. No GPUI type appears here.
use std::{borrow::Cow, ops::Range};

/// A line and a byte column, both 0-based.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Point {
    pub line: usize,
    pub column: usize,
}

impl Point {
    pub const fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

/// `text` with CRLF and CR line breaks turned into LF.
pub fn normalize(text: &str) -> Cow<'_, str> {
    if !text.contains('\r') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\r') {
        out.push_str(&rest[..at]);
        out.push('\n');
        rest = &rest[at + 1..];
        if let Some(tail) = rest.strip_prefix('\n') {
            rest = tail;
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// UTF-16 units of `text`: one per character plus one per four-byte character.
pub fn utf16_len(text: &str) -> usize {
    text.bytes()
        .map(|b| usize::from(b & 0xc0 != 0x80) + usize::from(b >= 0xf0))
        .sum()
}

/// An LF-only text with indexed lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextBuffer {
    text: String,
    /// Byte offset of each line's first character; `starts[0] == 0`.
    starts: Vec<usize>,
    /// UTF-16 offset of each line's first character.
    starts16: Vec<usize>,
}

impl Default for TextBuffer {
    fn default() -> Self {
        Self::new("")
    }
}

impl TextBuffer {
    /// A buffer holding `text` with its line breaks normalized to LF.
    pub fn new(text: &str) -> Self {
        let text = normalize(text).into_owned();
        let mut starts = vec![0];
        let mut starts16 = vec![0];
        let mut units = 0;
        for (at, c) in text.char_indices() {
            units += c.len_utf16();
            if c == '\n' {
                starts.push(at + 1);
                starts16.push(units);
            }
        }
        Self {
            text,
            starts,
            starts16,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn len(&self) -> usize {
        self.text.len()
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    /// The whole text in UTF-16 units.
    pub fn len_utf16(&self) -> usize {
        let last = self.starts.len() - 1;
        self.starts16[last] + utf16_len(&self.text[self.starts[last]..])
    }
    /// Lines, counting the empty line after a final LF; at least one.
    pub fn line_count(&self) -> usize {
        self.starts.len()
    }
    pub fn line_start(&self, line: usize) -> usize {
        self.starts[line.min(self.starts.len() - 1)]
    }
    /// The end of `line` before its LF.
    pub fn line_end(&self, line: usize) -> usize {
        let line = line.min(self.starts.len() - 1);
        self.starts
            .get(line + 1)
            .map_or(self.text.len(), |next| next - 1)
    }
    pub fn line_len(&self, line: usize) -> usize {
        self.line_end(line) - self.line_start(line)
    }
    /// The text of `line` without its LF.
    pub fn line(&self, line: usize) -> &str {
        &self.text[self.line_start(line)..self.line_end(line)]
    }
    /// The line holding `offset` (an offset at an LF belongs to the line it ends).
    pub fn line_of(&self, offset: usize) -> usize {
        self.starts
            .partition_point(|&s| s <= offset)
            .saturating_sub(1)
    }
    pub fn point(&self, offset: usize) -> Point {
        let offset = self.clip(offset);
        let line = self.line_of(offset);
        Point::new(line, offset - self.starts[line])
    }
    /// The offset of `point`, clamped to its line and rounded down to a character.
    pub fn offset(&self, point: Point) -> usize {
        let line = point.line.min(self.starts.len() - 1);
        self.clip(self.starts[line] + point.column.min(self.line_len(line)))
    }
    /// `offset` clamped to the text and rounded down to a character boundary.
    pub fn clip(&self, offset: usize) -> usize {
        let mut offset = offset.min(self.text.len());
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }
    /// A forward, clipped range from two offsets in any order.
    pub fn span(&self, a: usize, b: usize) -> Range<usize> {
        let (a, b) = (self.clip(a), self.clip(b));
        a.min(b)..a.max(b)
    }
    pub fn slice(&self, range: Range<usize>) -> &str {
        let range = self.span(range.start, range.end);
        &self.text[range]
    }
    /// The character boundary before `offset` (0 at the start).
    pub fn prev_char(&self, offset: usize) -> usize {
        let offset = self.clip(offset);
        self.text[..offset]
            .char_indices()
            .next_back()
            .map_or(0, |(at, _)| at)
    }
    /// The character boundary after `offset` (the length at the end).
    pub fn next_char(&self, offset: usize) -> usize {
        let offset = self.clip(offset);
        self.text[offset..]
            .chars()
            .next()
            .map_or(self.text.len(), |c| offset + c.len_utf8())
    }
    pub fn char_at(&self, offset: usize) -> Option<char> {
        self.text[self.clip(offset)..].chars().next()
    }
    pub fn char_before(&self, offset: usize) -> Option<char> {
        self.text[..self.clip(offset)].chars().next_back()
    }

    /// The UTF-16 offset of `offset`.
    pub fn to_utf16(&self, offset: usize) -> usize {
        let offset = self.clip(offset);
        let line = self.line_of(offset);
        self.starts16[line] + utf16_len(&self.text[self.starts[line]..offset])
    }
    /// The byte offset of UTF-16 offset `units`; inside a surrogate pair, the pair's start;
    /// past the end, the end.
    pub fn from_utf16(&self, units: usize) -> usize {
        let line = self
            .starts16
            .partition_point(|&s| s <= units)
            .saturating_sub(1);
        let mut count = self.starts16[line];
        let start = self.starts[line];
        for (at, c) in self.text[start..self.line_end(line)].char_indices() {
            if count + c.len_utf16() > units {
                return start + at;
            }
            count += c.len_utf16();
        }
        self.line_end(line)
    }

    /// Replaces `range` (clipped) with `insert` (its line breaks normalized) and returns the
    /// range the inserted text occupies.
    pub fn replace(&mut self, range: Range<usize>, insert: &str) -> Range<usize> {
        let Range { start, end } = self.span(range.start, range.end);
        let insert = normalize(insert);
        let line = self.line_of(start);
        let start16 = self.starts16[line] + utf16_len(&self.text[self.starts[line]..start]);
        let removed16 = utf16_len(&self.text[start..end]);
        // Lines starting inside (start, end] disappear; the inserted LFs start new ones.
        let lo = self.starts.partition_point(|&s| s <= start);
        let hi = self.starts.partition_point(|&s| s <= end);
        let mut new_starts = Vec::new();
        let mut new16 = Vec::new();
        let mut units = start16;
        for (at, c) in insert.char_indices() {
            units += c.len_utf16();
            if c == '\n' {
                new_starts.push(start + at + 1);
                new16.push(units);
            }
        }
        let inserted16 = units - start16;
        let added = new_starts.len();
        self.text.replace_range(start..end, &insert);
        self.starts.splice(lo..hi, new_starts);
        self.starts16.splice(lo..hi, new16);
        let removed = end - start;
        for s in &mut self.starts[lo + added..] {
            *s = *s + insert.len() - removed;
        }
        for s in &mut self.starts16[lo + added..] {
            *s = *s + inserted16 - removed16;
        }
        start..start + insert.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_index(buffer: &TextBuffer) {
        let fresh = TextBuffer::new(buffer.text());
        assert_eq!(buffer, &fresh, "incremental index drifted");
    }

    #[test]
    fn lines_points_and_utf16_offsets() {
        let b = TextBuffer::new("a\r\nb😀\rc\n");
        assert_eq!(b.text(), "a\nb😀\nc\n");
        assert_eq!(b.line_count(), 4);
        assert_eq!(b.line(1), "b😀");
        assert_eq!(b.line(3), "");
        assert_eq!(b.point(3), Point::new(1, 1));
        assert_eq!(
            b.offset(Point::new(1, 3)),
            3,
            "inside the emoji rounds down"
        );
        assert_eq!(b.offset(Point::new(9, 9)), b.len());
        // "a\n" = 2 units, "b" = 1, emoji = 2.
        assert_eq!(b.to_utf16(7), 5);
        assert_eq!(b.from_utf16(5), 7);
        assert_eq!(b.from_utf16(4), 3, "inside a surrogate pair");
        assert_eq!(b.from_utf16(99), b.len());
        assert_eq!(b.len_utf16(), 8);
        assert_eq!(b.line_of(1), 0, "the LF belongs to its line");
        assert_eq!(b.prev_char(7), 3);
        assert_eq!(b.next_char(3), 7);
        assert_eq!(utf16_len("é😀x"), 4);
    }

    #[test]
    fn replacements_keep_the_index_exact() {
        let mut b = TextBuffer::new("one\ntwo\nthree");
        assert_eq!(b.replace(2..6, "X\r\nY"), 2..5);
        assert_eq!(b.text(), "onX\nYo\nthree");
        check_index(&b);
        b.replace(0..b.len(), "");
        check_index(&b);
        b.replace(0..0, "😀\n\n中\n");
        check_index(&b);
        b.replace(5..6, "é");
        check_index(&b);
        let len = b.len();
        b.replace(len..len, "\nend");
        check_index(&b);
        assert_eq!(b.line(b.line_count() - 1), "end");
        // Out-of-order and in-character ranges are clipped and ordered.
        let (from, to) = (3, 1);
        b.replace(from..to, "");
        check_index(&b);
    }
}
