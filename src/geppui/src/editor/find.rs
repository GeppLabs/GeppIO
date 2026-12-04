//! Find and replace over the document text literal or regular
//! expression search with Match Case and Match Whole Word, a capped match list, and replace
//! strings with `$1` captures in regular expression mode.
//!
//! Literal text goes through `regex::escape`; matching ignores case unless Match Case;
//! whole words follow the word separators. A size limit bounds every compiled
//! expression, and an invalid one reports an error (the widget shows "No results" with an
//! outlined input). Expressions use the `regex` crate's syntax: lookarounds and
//! backreferences are not available.
use std::ops::Range;

use regex::{Regex, RegexBuilder};

use super::search::is_whole_word;

/// Matches listed (and highlighted) at most; find operations still reach the
/// rest of the text.
pub const MATCHES_LIMIT: usize = 19_999;
/// Compiled size limit of a search expression, bytes.
const SIZE_LIMIT: usize = 1 << 20;

/// The find widget's toggles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FindOptions {
    pub match_case: bool,
    pub whole_word: bool,
    pub regex: bool,
}

/// A compiled search.
#[derive(Clone, Debug)]
pub struct Matcher {
    regex: Regex,
    whole_word: bool,
    regex_mode: bool,
}

fn next_char(text: &str, at: usize) -> usize {
    at + text[at.min(text.len())..]
        .chars()
        .next()
        .map_or(1, char::len_utf8)
}

impl Matcher {
    /// The search for `query`: `None` when it is empty, an error when the expression is
    /// invalid (or too large).
    pub fn new(query: &str, options: FindOptions) -> Result<Option<Self>, String> {
        if query.is_empty() {
            return Ok(None);
        }
        let pattern = if options.regex {
            query.to_owned()
        } else {
            regex::escape(query)
        };
        let regex = RegexBuilder::new(&pattern)
            .case_insensitive(!options.match_case)
            .multi_line(true)
            .size_limit(SIZE_LIMIT)
            .dfa_size_limit(SIZE_LIMIT)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Some(Self {
            regex,
            whole_word: options.whole_word,
            regex_mode: options.regex,
        }))
    }

    /// The first match starting at or after `from`.
    pub fn find_from(&self, text: &str, from: usize) -> Option<Range<usize>> {
        let mut at = from;
        while at <= text.len() {
            let found = self.regex.find_at(text, at)?.range();
            if !self.whole_word || is_whole_word(text, found.clone()) {
                return Some(found);
            }
            at = next_char(text, found.start);
        }
        None
    }

    /// The matches in text order, at most `limit`, and whether more exist.
    pub fn find_all(&self, text: &str, limit: usize) -> (Vec<Range<usize>>, bool) {
        let mut out = Vec::new();
        let mut at = 0;
        while at <= text.len()
            && let Some(found) = self.find_from(text, at)
        {
            if out.len() == limit {
                return (out, true);
            }
            at = if found.is_empty() {
                next_char(text, found.end)
            } else {
                found.end
            };
            out.push(found);
        }
        (out, false)
    }

    /// The text that replaces `found`: `replace` as typed, or in regular expression mode
    /// with `$0`–`$99`, `$&` and `$$`, and `\n`, `\t` and `\\` expanded. With
    /// `preserve` (the "AB" toggle) a replace string without group references takes the
    /// match's case ([`preserve_case`]).
    pub fn replacement(
        &self,
        text: &str,
        found: Range<usize>,
        replace: &str,
        preserve: bool,
    ) -> String {
        if !self.regex_mode {
            return if preserve {
                preserve_case(&text[found], replace)
            } else {
                replace.to_owned()
            };
        }
        if preserve && is_static_replace(replace) {
            let value = expand_replace(replace, |_| None, 0);
            return preserve_case(&text[found], &value);
        }
        match self.regex.captures_at(text, found.start) {
            Some(captures) => expand_replace(
                replace,
                |i| captures.get(i).map(|g| g.as_str()),
                captures.len(),
            ),
            None => replace.to_owned(),
        }
    }
}

/// Expands a regular expression replace string `$$` is a
/// dollar, `$&` and `$0` the whole match, `$1`–`$99` a group (two digits when that group
/// exists), `\n` a line break, `\t` a tab and `\\` a backslash.
pub fn expand_replace<'a>(
    pattern: &str,
    group: impl Fn(usize) -> Option<&'a str>,
    groups: usize,
) -> String {
    let b = pattern.as_bytes();
    let mut out = String::with_capacity(pattern.len());
    let mut i = 0;
    while i < b.len() {
        let next = b.get(i + 1).copied();
        match (b[i], next) {
            (b'$', Some(b'$')) => {
                out.push('$');
                i += 2;
                continue;
            }
            (b'$', Some(b'&')) => {
                out.push_str(group(0).unwrap_or(""));
                i += 2;
                continue;
            }
            (b'$', Some(d @ b'0'..=b'9')) => {
                let first = usize::from(d - b'0');
                if let Some(&e @ b'0'..=b'9') = b.get(i + 2) {
                    let two = first * 10 + usize::from(e - b'0');
                    if two > 0 && two < groups {
                        out.push_str(group(two).unwrap_or(""));
                        i += 3;
                        continue;
                    }
                }
                if first < groups {
                    out.push_str(group(first).unwrap_or(""));
                    i += 2;
                    continue;
                }
            }
            (b'\\', Some(b'n')) => {
                out.push('\n');
                i += 2;
                continue;
            }
            (b'\\', Some(b't')) => {
                out.push('\t');
                i += 2;
                continue;
            }
            (b'\\', Some(b'\\')) => {
                out.push('\\');
                i += 2;
                continue;
            }
            _ => {}
        }
        let c = pattern[i..].chars().next().unwrap_or('\u{fffd}');
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Whether a regular expression replace string has no group references (`$&`, `$0`–`$99`),
/// so the "AB" toggle applies to it (a static replace pattern).
pub fn is_static_replace(pattern: &str) -> bool {
    let b = pattern.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'$' {
            match b.get(i + 1) {
                Some(b'$') => {
                    i += 2;
                    continue;
                }
                Some(b'&' | b'0'..=b'9') => return false,
                _ => {}
            }
        }
        i += 1;
    }
    true
}

/// `pattern` with the case of `matched`.
/// - Parts split by `-` (or `_`, not both) take each part's case when both have as many
///   parts.
/// - An all-uppercase match gives an uppercase pattern, an all-lowercase one a lowercase
///   pattern.
/// - Otherwise the first letter follows the match's first letter.
pub fn preserve_case(matched: &str, pattern: &str) -> String {
    if matched.is_empty() {
        return pattern.to_owned();
    }
    let splits = |c: char| {
        matched.contains(c)
            && pattern.contains(c)
            && matched.split(c).count() == pattern.split(c).count()
    };
    let (hyphens, underscores) = (splits('-'), splits('_'));
    let by = |c: char| {
        let parts: Vec<&str> = matched.split(c).collect();
        pattern
            .split(c)
            .enumerate()
            .map(|(i, part)| preserve_case(parts[i], part))
            .collect::<Vec<_>>()
            .join(&c.to_string())
    };
    if hyphens && !underscores {
        return by('-');
    }
    if underscores && !hyphens {
        return by('_');
    }
    if matched.to_uppercase() == matched {
        return pattern.to_uppercase();
    }
    if matched.to_lowercase() == matched {
        return pattern.to_lowercase();
    }
    let first: String = matched.chars().take(1).collect();
    let mut rest = pattern.chars();
    let Some(head) = rest.next() else {
        return String::new();
    };
    if first.to_lowercase() != first {
        head.to_uppercase().chain(rest).collect()
    } else if first.to_uppercase() != first {
        head.to_lowercase().chain(rest).collect()
    } else {
        pattern.to_owned()
    }
}

/// Entries an [`InputHistory`] keeps (the history limit).
pub const HISTORY_LIMIT: usize = 100;

/// Values typed in a find or replace input this session, oldest first, at most
/// [`HISTORY_LIMIT`] (kept in memory). Every
/// change restarts the inputs' navigation ([`HistoryCursor`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputHistory {
    items: Vec<String>,
    generation: u64,
}

/// One input's place in an [`InputHistory`] an index from
/// `-1` (before the first entry) to the entry count ("nowhere", after the last).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HistoryCursor {
    index: isize,
    generation: Option<u64>,
}

impl InputHistory {
    pub fn items(&self) -> &[String] {
        &self.items
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn has(&self, value: &str) -> bool {
        self.items.iter().any(|v| v == value)
    }
    /// Adds `value` as the newest entry (moving it when present).
    pub fn add(&mut self, value: &str) {
        self.items.retain(|v| v != value);
        self.items.push(value.to_owned());
        if self.items.len() > HISTORY_LIMIT {
            let extra = self.items.len() - HISTORY_LIMIT;
            self.items.drain(..extra);
        }
        self.generation += 1;
    }

    fn sync(&self, cursor: &mut HistoryCursor) {
        if cursor.generation != Some(self.generation) {
            cursor.generation = Some(self.generation);
            cursor.index = self.items.len() as isize;
        }
    }
    fn current(&self, cursor: &HistoryCursor) -> Option<String> {
        usize::try_from(cursor.index)
            .ok()
            .and_then(|i| self.items.get(i))
            .cloned()
    }
    fn next(&self, cursor: &mut HistoryCursor) -> Option<String> {
        cursor.index = (cursor.index + 1).min(self.items.len() as isize);
        self.current(cursor)
    }
    fn previous(&self, cursor: &mut HistoryCursor) -> Option<String> {
        if self.current(cursor).is_some() && cursor.index == 0 {
            return None;
        }
        cursor.index = (cursor.index - 1).max(-1);
        self.current(cursor)
    }
    fn first(&self, cursor: &mut HistoryCursor) -> Option<String> {
        cursor.index = 0;
        self.current(cursor)
    }
    fn current_value(&self, cursor: &mut HistoryCursor) -> Option<String> {
        self.sync(cursor);
        match self.current(cursor) {
            Some(v) => Some(v),
            None => {
                cursor.index = self.items.len() as isize - 1;
                let last = self.current(cursor);
                self.next(cursor);
                last
            }
        }
    }

    /// `addToHistory`: keeps a non-empty `value` unless it is the entry the input shows
    /// (or `always`).
    pub fn add_value(&mut self, cursor: &mut HistoryCursor, value: &str, always: bool) {
        if !value.is_empty() && (always || self.current_value(cursor).as_deref() != Some(value)) {
            self.add(value);
        }
    }

    /// Up (`showPreviousValue`): the entry before the shown one, or `None` to keep `value`.
    pub fn show_previous(&mut self, cursor: &mut HistoryCursor, value: &str) -> Option<String> {
        if !self.has(value) {
            self.add_value(cursor, value, false);
        }
        self.sync(cursor);
        let mut previous = self.previous(cursor).or_else(|| self.first(cursor));
        if previous.as_deref() == Some(value) {
            previous = self.previous(cursor).or_else(|| self.first(cursor));
        }
        previous
    }

    /// Down (`showNextValue`): the entry after the shown one, or an empty input past the last.
    pub fn show_next(&mut self, cursor: &mut HistoryCursor, value: &str) -> String {
        if !self.has(value) {
            self.add_value(cursor, value, false);
        }
        self.sync(cursor);
        let mut next = self.next(cursor);
        if next.as_deref() == Some(value) {
            next = self.next(cursor);
        }
        next.unwrap_or_default()
    }
}

/// `text` as a literal regular expression (a seed while Use Regular Expression is on).
pub fn escape(text: &str) -> String {
    regex::escape(text)
}

/// Ranges of `matches` lying inside one of `scope`'s ranges (Find in Selection).
pub fn within(matches: Vec<Range<usize>>, scope: &[Range<usize>]) -> Vec<Range<usize>> {
    matches
        .into_iter()
        .filter(|m| scope.iter().any(|s| s.start <= m.start && m.end <= s.end))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(match_case: bool, whole_word: bool, regex: bool) -> FindOptions {
        FindOptions {
            match_case,
            whole_word,
            regex,
        }
    }

    #[test]
    fn literal_and_regex_matching() {
        let text = "Foo foo food\nfoo.bar ($1)";
        let m = Matcher::new("foo", options(false, false, false))
            .unwrap()
            .unwrap();
        assert_eq!(m.find_all(text, 100).0.len(), 4);
        let m = Matcher::new("foo", options(true, true, false))
            .unwrap()
            .unwrap();
        assert_eq!(m.find_all(text, 100).0, vec![4..7, 13..16]);
        // Literal text is escaped; a regex is not.
        let m = Matcher::new("($1)", options(false, false, false))
            .unwrap()
            .unwrap();
        assert_eq!(m.find_all(text, 100).0, vec![21..25]);
        let m = Matcher::new("^foo", options(true, false, true))
            .unwrap()
            .unwrap();
        assert_eq!(m.find_all(text, 100).0, vec![13..16], "line anchors");
        assert!(Matcher::new("(", options(false, false, true)).is_err());
        assert!(
            Matcher::new("", options(false, false, true))
                .unwrap()
                .is_none()
        );
        // The cap reports more; empty matches still advance.
        let m = Matcher::new("o", options(false, false, false))
            .unwrap()
            .unwrap();
        assert_eq!(m.find_all(text, 3), (vec![1..2, 2..3, 5..6], true));
        let m = Matcher::new("x*", options(false, false, true))
            .unwrap()
            .unwrap();
        assert_eq!(m.find_all("ab", 10).0, vec![0..0, 1..1, 2..2]);
        assert_eq!(m.find_from(text, 26), None, "past the end");
    }

    #[test]
    fn replace_strings_expand_groups_in_regex_mode() {
        let text = "key = value";
        let m = Matcher::new(r"(\w+) = (\w+)", options(false, false, true))
            .unwrap()
            .unwrap();
        let found = m.find_from(text, 0).unwrap();
        assert_eq!(
            m.replacement(text, found.clone(), "$2: $1", false),
            "value: key"
        );
        assert_eq!(
            m.replacement(text, found.clone(), "[$&] $$1 $9", false),
            "[key = value] $1 $9"
        );
        assert_eq!(
            m.replacement(text, found.clone(), r"a\nb\t\\", false),
            "a\nb\t\\"
        );
        let literal = Matcher::new("key", options(false, false, false))
            .unwrap()
            .unwrap();
        assert_eq!(
            literal.replacement(text, 0..3, "$1\\n", false),
            "$1\\n",
            "literal mode"
        );
        assert_eq!(within(vec![0..1, 3..5, 8..9], &[2..6, 20..20]), vec![3..5]);
    }

    #[test]
    fn preserve_case_follows_part_cases() {
        assert_eq!(preserve_case("abc", "Def"), "def");
        assert_eq!(preserve_case("Abc", "Def"), "Def");
        assert_eq!(preserve_case("ABC", "Def"), "DEF");
        assert_eq!(preserve_case("abc", "DeF"), "def");
        assert_eq!(preserve_case("Abc", "DeF"), "DeF");
        assert_eq!(preserve_case("aBc", "DeF"), "deF");
        assert_eq!(preserve_case("Foo-Bar", "newfoo-newbar"), "Newfoo-Newbar");
        assert_eq!(preserve_case("FOO-BAR", "newfoo-newbar"), "NEWFOO-NEWBAR");
        assert_eq!(preserve_case("foo-Bar", "newfoo-newbar"), "newfoo-Newbar");
        assert_eq!(preserve_case("Foo_Bar", "newfoo_newbar"), "Newfoo_Newbar");
        assert_eq!(preserve_case("Foo-Bar", "newfoo_newbar"), "Newfoo_newbar");
        assert_eq!(
            preserve_case("Foo-Bar-Baz", "newfoo-newbar"),
            "Newfoo-newbar"
        );
        assert_eq!(
            preserve_case("Foo-Bar_Baz", "newfoo-newbar_newbaz"),
            "Newfoo-newbar_newbaz"
        );
        assert_eq!(preserve_case("", "Def"), "Def");
        assert_eq!(preserve_case("123", "def"), "DEF", "no letters: uppercase");
        // "valor" replaced by "quantia".
        assert_eq!(preserve_case("Valor", "quantia"), "Quantia");
        assert_eq!(preserve_case("VALOR", "quantia"), "QUANTIA");
        assert_eq!(preserve_case("água", "Quantia"), "quantia");
        // The matcher applies it to static replace strings only.
        let text = "Valor = valor";
        let literal = Matcher::new("valor", options(false, false, false))
            .unwrap()
            .unwrap();
        assert_eq!(literal.replacement(text, 0..5, "quantia", true), "Quantia");
        assert_eq!(literal.replacement(text, 0..5, "quantia", false), "quantia");
        let regex = Matcher::new("(v)alor", options(false, false, true))
            .unwrap()
            .unwrap();
        assert_eq!(regex.replacement(text, 0..5, "quantia", true), "Quantia");
        assert_eq!(
            regex.replacement(text, 0..5, "$1x", true),
            "Vx",
            "a group reference"
        );
        assert!(is_static_replace("a$$b\\n"));
        assert!(!is_static_replace("$&") && !is_static_replace("x$2"));
    }

    #[test]
    fn find_history_navigates_entries() {
        let mut history = InputHistory::default();
        let mut cursor = HistoryCursor::default();
        history.add("a");
        history.add("b");
        // Up from an empty input: the newest, then older; the oldest stays.
        assert_eq!(history.show_previous(&mut cursor, "").as_deref(), Some("b"));
        assert_eq!(
            history.show_previous(&mut cursor, "b").as_deref(),
            Some("a")
        );
        assert_eq!(
            history.show_previous(&mut cursor, "a").as_deref(),
            Some("a")
        );
        // Down: newer, then an empty input past the newest.
        assert_eq!(history.show_next(&mut cursor, "a"), "b");
        assert_eq!(history.show_next(&mut cursor, "b"), "");
        // A typed value is kept when navigating away from it.
        assert_eq!(
            history.show_previous(&mut cursor, "c").as_deref(),
            Some("b")
        );
        assert_eq!(history.items(), ["a", "b", "c"]);
        // Adding moves an entry to the end, keeps at most the limit and restarts navigation.
        history.add("a");
        assert_eq!(history.items(), ["b", "c", "a"]);
        assert_eq!(history.show_previous(&mut cursor, "").as_deref(), Some("a"));
        for i in 0..150 {
            history.add(&i.to_string());
        }
        assert_eq!(history.items().len(), HISTORY_LIMIT);
        assert_eq!(history.items()[0], "50");
        // The shown entry is not added again.
        let mut fresh = HistoryCursor::default();
        history.add_value(&mut fresh, "149", false);
        assert_eq!(history.items().len(), HISTORY_LIMIT);
        assert_eq!(history.items()[HISTORY_LIMIT - 1], "149");
    }
}
