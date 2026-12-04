//! Word and column rules of a code editor: character classes, words on a
//! line, word motions and deletions, and visible columns (tab stops, wide characters).
//! Columns here are byte offsets inside one line.

/// The default word separators.
pub const WORD_SEPARATORS: &str = "`~!@#$%^&*()-=+[{]}\\|;:'\",.<>/?";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CharClass {
    Regular,
    Separator,
    Whitespace,
}

/// Space and tab are whitespace, the separators above are separators, everything else is a
/// word character.
pub fn class(c: char) -> CharClass {
    if c == ' ' || c == '\t' {
        CharClass::Whitespace
    } else if WORD_SEPARATORS.contains(c) {
        CharClass::Separator
    } else {
        CharClass::Regular
    }
}

/// A word on a line: a run of word characters or a run of separators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word {
    pub start: usize,
    pub end: usize,
    pub kind: CharClass,
    /// The class next to the word on the side the search came from (before it for a
    /// previous word, after it for a next word).
    pub outer: CharClass,
}

fn prev(line: &str, at: usize) -> Option<(usize, char)> {
    line[..at].char_indices().next_back()
}

fn ends_word(kind: CharClass, c: CharClass) -> bool {
    c == CharClass::Whitespace
        || (kind == CharClass::Regular && c == CharClass::Separator)
        || (kind == CharClass::Separator && c == CharClass::Regular)
}

fn word_end(line: &str, kind: CharClass, start: usize) -> usize {
    line[start..]
        .char_indices()
        .find(|&(_, c)| ends_word(kind, class(c)))
        .map_or(line.len(), |(at, _)| start + at)
}

fn word_start(line: &str, kind: CharClass, end: usize) -> usize {
    let mut i = end;
    while let Some((at, c)) = prev(line, i) {
        if ends_word(kind, class(c)) {
            return i;
        }
        i = at;
    }
    0
}

/// The word before column `column` (it may extend past the column).
pub fn previous_word(line: &str, column: usize) -> Option<Word> {
    let mut kind: Option<CharClass> = None;
    let mut i = column.min(line.len());
    while let Some((at, c)) = prev(line, i) {
        let cls = class(c);
        match (cls, kind) {
            (CharClass::Regular, Some(CharClass::Separator))
            | (CharClass::Separator, Some(CharClass::Regular))
            | (CharClass::Whitespace, Some(_)) => {
                let k = kind.unwrap_or(cls);
                return Some(Word {
                    start: i,
                    end: word_end(line, k, i),
                    kind: k,
                    outer: cls,
                });
            }
            (CharClass::Whitespace, None) => {}
            _ => kind = Some(cls),
        }
        i = at;
    }
    kind.map(|k| Word {
        start: 0,
        end: word_end(line, k, 0),
        kind: k,
        outer: CharClass::Whitespace,
    })
}

/// The word after column `column` (it may start before the column).
pub fn next_word(line: &str, column: usize) -> Option<Word> {
    let mut kind: Option<CharClass> = None;
    let start = column.min(line.len());
    for (at, c) in line[start..].char_indices() {
        let i = start + at;
        let cls = class(c);
        match (cls, kind) {
            (CharClass::Regular, Some(CharClass::Separator))
            | (CharClass::Separator, Some(CharClass::Regular))
            | (CharClass::Whitespace, Some(_)) => {
                let k = kind.unwrap_or(cls);
                return Some(Word {
                    start: word_start(line, k, i),
                    end: i,
                    kind: k,
                    outer: cls,
                });
            }
            (CharClass::Whitespace, None) => {}
            _ => kind = Some(cls),
        }
    }
    kind.map(|k| Word {
        start: word_start(line, k, line.len()),
        end: line.len(),
        kind: k,
        outer: CharClass::Whitespace,
    })
}

fn single_separator(word: &Word) -> bool {
    word.kind == CharClass::Separator
        && word.end - word.start == 1
        && word.outer == CharClass::Regular
}

/// Ctrl+Left on one line (`cursorWordLeft`): the start of the previous word, skipping a
/// lone separator glued to a word (`foo.|bar` goes to `|foo.bar`).
pub fn word_left(line: &str, column: usize) -> usize {
    let mut word = previous_word(line, column);
    if let Some(w) = word.filter(single_separator) {
        word = previous_word(line, w.start);
    }
    word.map_or(0, |w| w.start)
}

/// Ctrl+Right on one line (`cursorWordEndRight`): the end of the next word, skipping a lone
/// separator glued to a word.
pub fn word_right(line: &str, column: usize) -> usize {
    let mut word = next_word(line, column);
    if let Some(w) = word.filter(single_separator) {
        word = next_word(line, w.end);
    }
    word.map_or(line.len(), |w| w.end)
}

/// Ctrl+Backspace on one line (`deleteWordLeft`): where the deletion starts, or `None` at
/// the line start. Two or more spaces before the caret delete only that whitespace.
pub fn delete_word_left(line: &str, column: usize) -> Option<usize> {
    if column == 0 {
        return None;
    }
    let before = &line[..column];
    let kept = before.trim_end_matches([' ', '\t']).len();
    if column - kept >= 2 {
        return Some(kept);
    }
    Some(previous_word(line, column).map_or(0, |w| w.start))
}

/// Ctrl+Delete on one line (`deleteWordRight`): where the deletion ends, or `None` at the
/// line end. Two or more spaces after the caret delete only that whitespace.
pub fn delete_word_right(line: &str, column: usize) -> Option<usize> {
    if column >= line.len() {
        return None;
    }
    let after = &line[column..];
    let space = after.len() - after.trim_start_matches([' ', '\t']).len();
    if space >= 2 {
        return Some(column + space);
    }
    Some(next_word(line, column).map_or(line.len(), |w| w.end))
}

/// The run of one class around `column` (double-click selection): the character after the
/// column decides, or the one before it at the line end.
pub fn word_at(line: &str, column: usize) -> (usize, usize) {
    let column = column.min(line.len());
    let probe = line[column..]
        .chars()
        .next()
        .or_else(|| line[..column].chars().next_back());
    let Some(c) = probe else {
        return (column, column);
    };
    let kind = class(c);
    let same = |c: char| class(c) == kind;
    let mut start = column;
    while let Some((at, c)) = prev(line, start) {
        if !same(c) {
            break;
        }
        start = at;
    }
    let end = line[column..]
        .char_indices()
        .find(|&(_, c)| !same(c))
        .map_or(line.len(), |(at, _)| column + at);
    (start, end)
}

/// Wide characters take two columns (including emoji).
pub fn is_wide(c: char) -> bool {
    let x = c as u32;
    (0x2e80..=0xd7af).contains(&x)
        || (0xf900..=0xfaff).contains(&x)
        || (0xff01..=0xff5e).contains(&x)
        || (0x1f1e6..=0x1f1ff).contains(&x)
        || matches!(x, 8986 | 8987 | 9200 | 9203 | 11088 | 11093)
        || (9728..=10175).contains(&x)
        || (127744..=128591).contains(&x)
        || (128640..=128764).contains(&x)
        || (128992..=129008).contains(&x)
        || (129280..=129535).contains(&x)
        || (129648..=129782).contains(&x)
}

/// The visible column after `c` at visible column `column`.
pub fn next_visible(c: char, column: usize, tab: usize) -> usize {
    if c == '\t' {
        (column / tab.max(1) + 1) * tab.max(1)
    } else if is_wide(c) {
        column + 2
    } else {
        column + 1
    }
}

/// The visible column of byte column `column` of `line`.
pub fn visible_column(line: &str, column: usize, tab: usize) -> usize {
    let column = column.min(line.len());
    if !line.as_bytes()[..column].contains(&b'\t') && line[..column].is_ascii() {
        return column;
    }
    line[..column]
        .chars()
        .fold(0, |v, c| next_visible(c, v, tab))
}

/// The byte column whose visible column is closest to `visible` (ties go left), or the line
/// end past it.
pub fn column_for_visible(line: &str, visible: usize, tab: usize) -> usize {
    // One column per byte: the common case, and the hot one on minified megabyte lines.
    if line.is_ascii() && !line.as_bytes().contains(&b'\t') {
        return visible.min(line.len());
    }
    let mut before = 0;
    for (at, c) in line.char_indices() {
        let after = next_visible(c, before, tab);
        if after >= visible {
            return if after - visible < visible - before {
                at + c.len_utf8()
            } else {
                at
            };
        }
        before = after;
    }
    line.len()
}

/// The visible columns of `line` (its displayed width in cells).
pub fn line_width(line: &str, tab: usize) -> usize {
    visible_column(line, line.len(), tab)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_motions_stop_at_word_boundaries() {
        let line = "foo.bar baz";
        assert_eq!(word_left(line, 7), 4);
        assert_eq!(
            word_left(line, 4),
            0,
            "a lone separator glued to a word is skipped"
        );
        assert_eq!(word_left(line, 8), 4);
        assert_eq!(word_left(line, 11), 8);
        assert_eq!(word_left("  x", 1), 0);
        assert_eq!(word_right(line, 0), 3);
        assert_eq!(word_right(line, 3), 7);
        assert_eq!(word_right(line, 7), 11);
        assert_eq!(word_right("a -> b", 1), 4, "a separator run is a word");
        assert_eq!(word_right("", 0), 0);
        assert_eq!(
            word_left("olá😀 mundo", 8),
            0,
            "non-ASCII characters are word characters"
        );
        assert_eq!(word_left("olá😀 mundo", 10), 9);
    }

    #[test]
    fn word_deletions_and_double_click() {
        assert_eq!(delete_word_left("foo bar", 7), Some(4));
        assert_eq!(
            delete_word_left("foo   ", 6),
            Some(3),
            "whitespace heuristics"
        );
        assert_eq!(delete_word_left("foo ", 4), Some(0));
        assert_eq!(delete_word_left("x", 0), None);
        assert_eq!(delete_word_right("foo bar", 0), Some(3));
        assert_eq!(delete_word_right("foo   bar", 3), Some(6));
        assert_eq!(delete_word_right("foo", 3), None);
        assert_eq!(word_at("let value = 1;", 6), (4, 9));
        assert_eq!(word_at("a  b", 1), (1, 3));
        assert_eq!(word_at("ab", 2), (0, 2));
        assert_eq!(word_at("", 0), (0, 0));
    }

    #[test]
    fn visible_columns_expand_tabs_and_wide_characters() {
        assert_eq!(visible_column("\tx", 1, 4), 4);
        assert_eq!(visible_column("ab\tx", 3, 4), 4);
        assert_eq!(visible_column("中a", 3, 4), 2);
        assert_eq!(visible_column("😀a", 4, 4), 2);
        assert_eq!(column_for_visible("\tx", 2, 4), 0, "ties go left");
        assert_eq!(column_for_visible("\tx", 3, 4), 1);
        assert_eq!(column_for_visible("abc", 9, 4), 3);
        assert_eq!(column_for_visible("中中", 3, 4), 3);
        assert_eq!(line_width("a\tb", 4), 5);
    }
}
