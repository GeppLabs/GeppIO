//! Search text: literal, single-line matching without normalization.
//!
//! - The query is escaped (`regex::escape`) and matched case-sensitively, or with `(?i)`,
//!   which uses Unicode simple case folding as the `giu` flags do:
//!   `Valor`, `valor` and `VALOR` match each other, `á` never matches `a`.
//! - CR, LF and CRLF each end a line; the decoded text starts after a
//!   UTF-8 BOM, so the BOM never counts.
//! - Lines count from 1 and columns are UTF-16 units from 1.
//! - The snippet is at most 240 UTF-16 units of the match's line, centred on the match
//!   and never splitting a surrogate pair; the highlight offsets are UTF-16 units within it.

use super::{SEARCH_LIMITS, valid_query};

/// One occurrence (`SearchMatch` without its id and file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
    /// The matched text's length in UTF-16 units.
    pub length: usize,
    pub snippet: String,
    pub highlight_start: usize,
    pub highlight_end: usize,
}

/// The compiled literal matcher of one query.
#[derive(Clone, Debug)]
pub struct Matcher {
    regex: regex::Regex,
}

impl Matcher {
    /// `None` for an invalid query (nothing matches).
    pub fn new(query: &str, match_case: bool) -> Option<Self> {
        if !valid_query(query) {
            return None;
        }
        let pattern = if match_case {
            regex::escape(query)
        } else {
            format!("(?i){}", regex::escape(query))
        };
        regex::Regex::new(&pattern).ok().map(|regex| Self { regex })
    }

    /// The first occurrence at or after byte `from`, as a byte range.
    pub fn find_at(&self, text: &str, from: usize) -> Option<(usize, usize)> {
        self.regex.find_at(text, from).map(|m| (m.start(), m.end()))
    }

    /// Whether `text` contains the query anywhere.
    pub fn is_match(&self, text: &str) -> bool {
        self.regex.is_match(text)
    }
}

/// The occurrences of `query` in `text` in order.
pub fn search_text<'t>(text: &'t str, query: &str, match_case: bool) -> Occurrences<'t> {
    Occurrences::new(text, Matcher::new(query, match_case), SEARCH_LIMITS.snippet)
}

/// Where the next line break starts and ends (`/\r\n|[\r\n]/`).
fn find_break(text: &str, from: usize) -> Option<(usize, usize)> {
    let at = from + text[from..].find(['\r', '\n'])?;
    let end = if text[at..].starts_with("\r\n") {
        at + 2
    } else {
        at + 1
    };
    Some((at, end))
}

/// An iterator over the occurrences; each step costs the match plus at most a snippet's
/// worth of characters (the UTF-16 offsets are counted incrementally).
pub struct Occurrences<'t> {
    text: &'t str,
    matcher: Option<Matcher>,
    snippet: usize,
    /// Next search position (bytes).
    from: usize,
    line: usize,
    line_start: (usize, usize),
    next_break: Option<(usize, usize)>,
    /// The current line's end (bytes, UTF-16), once computed.
    line_end: Option<(usize, usize)>,
    /// A running (bytes, UTF-16) offset, only ever moved forward.
    cursor: (usize, usize),
}

impl<'t> Occurrences<'t> {
    /// The occurrences of an already compiled query, with snippets of `snippet` units.
    pub fn with(text: &'t str, matcher: Matcher, snippet: usize) -> Self {
        Self::new(text, Some(matcher), snippet)
    }

    fn new(text: &'t str, matcher: Option<Matcher>, snippet: usize) -> Self {
        Self {
            text,
            matcher,
            snippet,
            from: 0,
            line: 1,
            line_start: (0, 0),
            next_break: find_break(text, 0),
            line_end: None,
            cursor: (0, 0),
        }
    }

    /// The UTF-16 offset of byte `at` (never behind the cursor).
    fn advance(&mut self, at: usize) -> usize {
        let (b, u) = self.cursor;
        let units = self.text[b..at].encode_utf16().count();
        self.cursor = (at, u + units);
        self.cursor.1
    }
}

impl Iterator for Occurrences<'_> {
    type Item = Position;

    fn next(&mut self) -> Option<Position> {
        let text = self.text;
        let (start, end) = self.matcher.as_ref()?.find_at(text, self.from)?;
        self.from = if end > start {
            end
        } else {
            start + text[start..].chars().next().map_or(1, char::len_utf8)
        };
        while let Some((_, after)) = self.next_break.filter(|(at, _)| *at < start) {
            self.line += 1;
            let u = self.advance(after);
            self.line_start = (after, u);
            self.next_break = find_break(text, after);
            self.line_end = None;
        }
        let line_end_b = self.next_break.map_or(text.len(), |(at, _)| at);
        let line_end_u = match self.line_end {
            Some((_, u)) => u,
            None => {
                let u =
                    self.line_start.1 + text[self.line_start.0..line_end_b].encode_utf16().count();
                self.line_end = Some((line_end_b, u));
                u
            }
        };
        let offset = self.advance(start) as i64;
        let length = text[start..end].encode_utf16().count() as i64;
        let window = self.snippet as i64;
        let line_start_u = self.line_start.1 as i64;
        let context = ((window - length) / 2).max(0);
        let mut left = line_start_u.max((offset - context).min(line_end_u as i64 - window));
        // `left` never passes the match: walk back from it, then step over a pair split.
        let mut left_b = start;
        let mut cur = offset;
        while cur > left {
            let c = text[..left_b].chars().next_back()?;
            cur -= c.len_utf16() as i64;
            left_b -= c.len_utf8();
        }
        if cur < left {
            let c = text[left_b..].chars().next()?;
            cur += c.len_utf16() as i64;
            left_b += c.len_utf8();
        }
        left = cur;
        let right = (line_end_u as i64).min(left + window);
        let mut right_b = left_b;
        let mut cur = left;
        while cur < right {
            let c = text[right_b..].chars().next()?;
            cur += c.len_utf16() as i64;
            right_b += c.len_utf8();
        }
        if cur > right {
            let c = text[..right_b].chars().next_back()?;
            cur -= c.len_utf16() as i64;
            right_b -= c.len_utf8();
        }
        let right = cur;
        Some(Position {
            line: self.line,
            column: (offset - line_start_u + 1) as usize,
            length: length as usize,
            snippet: text[left_b..right_b].to_owned(),
            highlight_start: (offset - left) as usize,
            highlight_end: ((offset + length).min(right) - left) as usize,
        })
    }
}

/// The byte offset of UTF-16 offset `units` in `text` (clamped to the end; a split pair
/// rounds up).
pub fn utf16_to_byte(text: &str, units: usize) -> usize {
    let mut count = 0;
    for (i, c) in text.char_indices() {
        if count >= units {
            return i;
        }
        count += c.len_utf16();
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str, query: &str, case: bool) -> Vec<Position> {
        search_text(text, query, case).collect()
    }

    fn at(text: &str, query: &str, case: bool) -> Vec<(usize, usize, usize)> {
        all(text, query, case)
            .into_iter()
            .map(|p| (p.line, p.column, p.length))
            .collect()
    }

    #[test]
    fn case_folding_keeps_accents_and_source_spelling() {
        let text = "Acentuação: Valor, valor e VALOR.";
        assert_eq!(
            at(text, "valor", false),
            [(1, 13, 5), (1, 20, 5), (1, 28, 5)]
        );
        assert_eq!(at(text, "valor", true), [(1, 20, 5)]);
        assert_eq!(at(text, "ACENTUAÇÃO", false), [(1, 1, 10)]);
        // Accents are never folded away, and nothing is normalized.
        assert_eq!(at(text, "acentuacao", false), []);
        assert_eq!(at("e\u{301}", "é", false), []);
        // Unicode simple case folding beyond ASCII.
        assert_eq!(at("ΣΊΣΥΦΟΣ", "σίσυφος", false).len(), 1);
        // Metacharacters are literal.
        assert_eq!(at("a.b a*b (x) [y]", ".", true), [(1, 2, 1)]);
        assert_eq!(at("a.b a*b (x) [y]", "(x)", false), [(1, 9, 3)]);
        assert_eq!(at("abc", "a\u{1}", false), []);
    }

    #[test]
    fn cr_lf_and_crlf_each_end_a_line() {
        let text = "x\r\nvalor\nvalor\rvalor\r\n\r\nvalor";
        assert_eq!(
            at(text, "valor", true),
            [(2, 1, 5), (3, 1, 5), (4, 1, 5), (6, 1, 5)]
        );
        let p = all("ab valor cd\r\nzz", "valor", true).remove(0);
        assert_eq!(p.snippet, "ab valor cd");
        assert_eq!((p.highlight_start, p.highlight_end), (3, 8));
    }

    #[test]
    fn columns_count_utf16_units() {
        // "😀" is two UTF-16 units, "é" one.
        let p = all("😀é valor", "valor", true).remove(0);
        assert_eq!((p.line, p.column, p.length), (1, 5, 5));
        assert_eq!((p.highlight_start, p.highlight_end), (4, 9));
        assert_eq!(utf16_to_byte(&p.snippet, p.highlight_start), 7);
        let p = all("x😀y", "😀", true).remove(0);
        assert_eq!((p.column, p.length), (2, 2));
    }

    #[test]
    fn a_decoded_bom_never_counts() {
        // The codec strips one BOM before the search: the first column is 1.
        let decoded = crate::document::codec::decode(b"\xef\xbb\xbfvalor").unwrap();
        assert!(decoded.bom);
        assert_eq!(at(&decoded.text, "valor", true), [(1, 1, 5)]);
    }

    #[test]
    fn snippets_are_centred_and_bounded() {
        let line = format!("{}valor{}", "a".repeat(300), "b".repeat(300));
        let p = all(&line, "valor", true).remove(0);
        assert_eq!(p.snippet.encode_utf16().count(), 240);
        // context = floor((240 - 5) / 2) = 117 units before the match.
        assert_eq!(p.highlight_start, 117);
        assert_eq!(p.highlight_end, 122);
        assert_eq!(&p.snippet[117..122], "valor");
        // Near the line end the window keeps 240 units, ending at the line end.
        let line = format!("{}valor", "a".repeat(300));
        let p = all(&line, "valor", true).remove(0);
        assert_eq!(p.snippet.encode_utf16().count(), 240);
        assert_eq!((p.highlight_start, p.highlight_end), (235, 240));
        // A short line is the snippet.
        let p = all("  return valor * 2", "valor", true).remove(0);
        assert_eq!(p.snippet, "  return valor * 2");
        assert_eq!((p.column, p.highlight_start, p.highlight_end), (10, 9, 14));
    }

    #[test]
    fn snippets_never_split_a_surrogate_pair() {
        // The left edge would fall inside a pair: it moves past it.
        let line = format!(
            "{}{}valor{}",
            "a".repeat(10),
            "😀".repeat(100),
            "b".repeat(300)
        );
        let p = all(&line, "valor", true).remove(0);
        assert!(p.snippet.starts_with('😀'));
        let units = p.snippet.encode_utf16().count();
        assert!(units <= 240);
        assert_eq!(
            &p.snippet[utf16_to_byte(&p.snippet, p.highlight_start)
                ..utf16_to_byte(&p.snippet, p.highlight_end)],
            "valor"
        );
        // The right edge would fall inside a pair: it moves before it.
        let line = format!("valor{}", "😀".repeat(200));
        let p = all(&line, "valor", true).remove(0);
        assert_eq!(p.snippet.encode_utf16().count(), 239);
        assert_eq!((p.highlight_start, p.highlight_end), (0, 5));
    }

    #[test]
    fn many_matches_on_one_line_keep_their_columns() {
        let line = "valor ".repeat(500);
        let found = all(&line, "valor", true);
        assert_eq!(found.len(), 500);
        assert_eq!(found[499].column, 499 * 6 + 1);
        assert_eq!(found[499].snippet.encode_utf16().count(), 240);
    }
}
