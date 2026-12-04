//! Multi-cursor selection commands add the next occurrence (Ctrl+D),
//! select all occurrences (Ctrl+Shift+L), add a caret above or below (Ctrl+Alt+Up/Down), add
//! or remove a caret (Alt+Click) and keep only the primary selection (Escape).
use std::ops::Range;

use super::commands::vertical;
use super::search;
use super::state::{Commands, Selection};

/// At most this many selections from "select all occurrences".
pub const MAX_OCCURRENCES: usize = 10_000;

impl Commands<'_> {
    /// Ctrl+D. Empty selections first expand to the word at their caret. Then each press adds
    /// the next occurrence of the primary selection's text after the last added selection
    /// (wrapping). Returns the range to reveal, or `None` when nothing changed.
    pub fn add_next_occurrence(
        &mut self,
        match_case: bool,
        whole_word: bool,
    ) -> Option<Range<usize>> {
        let sels = self.cur.all().to_vec();
        if sels.iter().any(Selection::is_empty) {
            let expanded: Vec<Selection> = sels
                .iter()
                .map(|s| {
                    if s.is_empty() {
                        self.doc
                            .word_at(s.head)
                            .map_or(*s, |r| Selection::new(r.start, r.end))
                    } else {
                        *s
                    }
                })
                .collect();
            let reveal = expanded[0].range();
            return self.set_selections(expanded).then_some(reveal);
        }
        let text = self.doc.buffer.text();
        let needle = &text[sels[0].range()];
        let last = sels[sels.len() - 1];
        let found = search::find_next(text, needle, last.end(), match_case, whole_word)?;
        if sels.iter().any(|s| s.range() == found) {
            return None;
        }
        let mut next = sels;
        next.push(Selection::new(found.start, found.end));
        self.set_selections(next).then_some(found)
    }

    /// Ctrl+Shift+L: a selection on every occurrence of the primary selection's text (or of
    /// the word at an empty primary caret, matched as a whole word with its case), the one
    /// at the primary selection first.
    pub fn select_all_occurrences(&mut self, match_case: bool, whole_word: bool) -> bool {
        let primary = self.cur.primary();
        let (range, match_case, whole_word) = if primary.is_empty() {
            match self.doc.word_at(primary.head) {
                Some(r) => (r, true, true),
                None => return false,
            }
        } else {
            (primary.range(), match_case, whole_word)
        };
        let text = self.doc.buffer.text();
        let needle = &text[range.clone()];
        let matches = search::find_all(text, needle, match_case, whole_word, MAX_OCCURRENCES);
        if matches.is_empty() {
            return false;
        }
        let first = matches
            .iter()
            .position(|m| m.start <= range.start && range.start < m.end)
            .unwrap_or(0);
        let mut sels = Vec::with_capacity(matches.len());
        sels.push(Selection::new(matches[first].start, matches[first].end));
        sels.extend(
            matches
                .iter()
                .enumerate()
                .filter(|&(i, _)| i != first)
                .map(|(_, m)| Selection::new(m.start, m.end)),
        );
        self.set_selections(sels)
    }

    /// Ctrl+Alt+Up/Down: a new selection one line above (below) each selection, at the same
    /// visible columns. Returns the topmost (bottommost) new caret to reveal.
    pub fn add_cursor_vertical(&mut self, down: bool) -> Option<usize> {
        let b = &self.doc.buffer;
        let tab = self.doc.indent.size;
        let hidden = self.cur.folds.hidden(b);
        let lines = if down { 1 } else { -1 };
        let mut sels = self.cur.all().to_vec();
        let mut goals: Vec<Option<usize>> = (0..sels.len()).map(|i| self.cur.goal(i)).collect();
        let mut added = Vec::new();
        for (i, sel) in self.cur.all().iter().enumerate() {
            let row = hidden.row(b.line_of(sel.head)) as isize + lines;
            if row < 0 || row >= hidden.rows(b.line_count()) as isize {
                continue;
            }
            let (head, goal) = vertical(b, &hidden, sel.head, self.cur.goal(i), lines, tab);
            let anchor = if sel.is_empty() {
                head
            } else {
                vertical(b, &hidden, sel.anchor, None, lines, tab).0
            };
            added.push(Selection::new(anchor, head));
            goals.push(Some(goal));
        }
        let reveal = if down {
            added.iter().map(|s| s.head).max()
        } else {
            added.iter().map(|s| s.head).min()
        }?;
        sels.extend(added);
        self.set_selections_with_goals(sels, goals)
            .then_some(reveal)
    }

    /// Alt+Click at `offset`: removes the selection there when there are several, else adds
    /// a caret.
    pub fn toggle_caret(&mut self, offset: usize) -> bool {
        let offset = self.doc.buffer.clip(offset);
        let sels = self.cur.all().to_vec();
        if sels.len() > 1
            && let Some(i) = sels
                .iter()
                .position(|s| s.start() <= offset && offset <= s.end())
        {
            let mut rest = sels;
            rest.remove(i);
            return self.set_selections(rest);
        }
        let mut next = sels;
        next.push(Selection::caret(offset));
        self.set_selections(next)
    }

    /// Escape with several selections: keeps the primary one.
    pub fn keep_primary(&mut self) -> bool {
        let primary = self.cur.primary();
        self.set_selections(vec![primary])
    }
}
