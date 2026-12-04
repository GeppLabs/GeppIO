//! Selection, motion, typing, deletion, clipboard, undo and IME commands. Every command
//! applies to all of the view's selections (IME composition to the primary one only) and is
//! one change and one undo step.
use std::ops::Range;

use super::buffer::{Point, TextBuffer, normalize};
use super::folding::Hidden;
use super::history::{Edit, EditKind, Step, new_ranges};
use super::state::{
    ChangeKind, Clip, Commands, Composition, Cursors, Document, Editing, EditorChange, Motion,
    Position, Selection, map_offset,
};
use super::words;

/// One replacement of a command, in the text before it.
#[derive(Clone, Debug)]
pub(crate) struct Op {
    pub range: Range<usize>,
    pub text: String,
}

impl Op {
    pub fn new(range: Range<usize>, text: impl Into<String>) -> Self {
        Self {
            range,
            text: text.into(),
        }
    }
}

/// A position after a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pos {
    /// An offset of the text before, moved through the edits (sticking left or right).
    Old(usize, bool),
    /// This many bytes after the start of op `i`'s new text.
    New(usize, usize),
    /// This many bytes after the end of op `i`'s new text.
    End(usize, usize),
}

/// Where a selection goes after its op (see [`Commands::per_selection`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// A caret after the new text.
    End,
    /// A caret this far into the new text.
    At(usize),
    /// The selection itself, moved through the edits.
    Keep,
}

pub(crate) fn leading_whitespace(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

fn prev_indent_stop(column: usize, size: usize) -> usize {
    if column == 0 {
        0
    } else {
        column - 1 - (column - 1) % size.max(1)
    }
}

fn next_indent_stop(column: usize, size: usize) -> usize {
    column + size.max(1) - column % size.max(1)
}

/// A selection kept through edits: its start sticks left, its end right, a caret right.
pub(crate) fn keep(sel: Selection) -> (Pos, Pos) {
    if sel.is_empty() {
        (Pos::Old(sel.head, false), Pos::Old(sel.head, false))
    } else {
        let reversed = sel.reversed();
        (
            Pos::Old(sel.anchor, !reversed),
            Pos::Old(sel.head, reversed),
        )
    }
}

/// The target of `motion` from `sel` with sticky column `goal`, and the column to keep.
/// Motions skip `hidden` lines: vertical ones count displayed rows, and a horizontal one
/// that lands inside a fold goes to the fold's first line end (backward) or to the line
/// after it (forward).
fn target(
    b: &TextBuffer,
    hidden: &Hidden,
    sel: Selection,
    goal: Option<usize>,
    motion: Motion,
    extend: bool,
    tab: usize,
) -> (usize, Option<usize>) {
    let (at, goal) = raw_target(b, hidden, sel, goal, motion, extend, tab);
    let Some((first, last)) = hidden.run(b.line_of(at)) else {
        return (at, goal);
    };
    let backward = matches!(motion, Motion::Left | Motion::WordLeft);
    let at = if backward {
        b.line_end(first - 1)
    } else if last + 1 < b.line_count() {
        b.line_start(last + 1)
    } else {
        b.len()
    };
    (at, goal)
}

fn raw_target(
    b: &TextBuffer,
    hidden: &Hidden,
    sel: Selection,
    goal: Option<usize>,
    motion: Motion,
    extend: bool,
    tab: usize,
) -> (usize, Option<usize>) {
    match motion {
        Motion::Left if !extend && !sel.is_empty() => (sel.start(), None),
        Motion::Right if !extend && !sel.is_empty() => (sel.end(), None),
        Motion::Left => (b.prev_char(sel.head), None),
        Motion::Right => (b.next_char(sel.head), None),
        Motion::Up | Motion::Down | Motion::PageUp(_) | Motion::PageDown(_) => {
            let lines = match motion {
                Motion::Up => -1,
                Motion::Down => 1,
                Motion::PageUp(n) => -(n.max(1) as isize),
                Motion::PageDown(n) => n.max(1) as isize,
                _ => 0,
            };
            let from = if !extend && !sel.is_empty() {
                if lines < 0 { sel.start() } else { sel.end() }
            } else {
                sel.head
            };
            let (at, column) = vertical(b, hidden, from, goal, lines, tab);
            (at, Some(column))
        }
        Motion::WordLeft => {
            let mut p = b.point(sel.head);
            if p.column == 0 && p.line > 0 {
                p = Point::new(p.line - 1, b.line_len(p.line - 1));
            }
            (
                b.line_start(p.line) + words::word_left(b.line(p.line), p.column),
                None,
            )
        }
        Motion::WordRight => {
            let mut p = b.point(sel.head);
            if p.column == b.line_len(p.line) && p.line + 1 < b.line_count() {
                p = Point::new(p.line + 1, 0);
            }
            (
                b.line_start(p.line) + words::word_right(b.line(p.line), p.column),
                None,
            )
        }
        Motion::LineStart => {
            let p = b.point(sel.head);
            let line = b.line(p.line);
            let first = line.find(|c| c != ' ' && c != '\t').unwrap_or(0);
            (
                b.line_start(p.line) + if p.column == first { 0 } else { first },
                None,
            )
        }
        Motion::LineEnd => (b.line_end(b.line_of(sel.head)), None),
        Motion::DocStart => (0, None),
        Motion::DocEnd => (b.len(), None),
    }
}

/// `lines` displayed rows up or down from `from` at sticky column `goal` (folded lines do
/// not count): the offset (the document's start or end past its first or last row) and the
/// visible column kept.
pub(crate) fn vertical(
    b: &TextBuffer,
    hidden: &Hidden,
    from: usize,
    goal: Option<usize>,
    lines: isize,
    tab: usize,
) -> (usize, usize) {
    let p = b.point(from);
    let goal = goal.unwrap_or_else(|| words::visible_column(b.line(p.line), p.column, tab));
    let target = hidden.row(p.line) as isize + lines;
    if target < 0 {
        return (0, goal);
    }
    let target = target as usize;
    if target >= hidden.rows(b.line_count()) {
        return (b.len(), goal);
    }
    let target = hidden.line(target);
    let column = words::column_for_visible(b.line(target), goal, tab);
    (b.line_start(target) + column, goal)
}

impl Commands<'_> {
    pub fn buffer(&self) -> &TextBuffer {
        &self.doc.buffer
    }
    /// The primary selection.
    pub fn selection(&self) -> Selection {
        self.cur.primary()
    }
    /// The primary caret's displayed position.
    pub fn position(&self) -> Position {
        self.doc.position_of(self.cur.primary().head)
    }

    fn finish_composition(&mut self) {
        let after = self.cur.all().to_vec();
        self.doc.finish_composition(Some(after));
    }

    // ---- selections -------------------------------------------------------------------------

    /// One selection (clipped to characters); closes the typing run.
    pub fn set_selection(&mut self, anchor: usize, head: usize) -> bool {
        self.set_selections(vec![Selection::new(anchor, head)])
    }

    /// Several selections, the primary one first (overlapping ones merge).
    pub fn set_selections(&mut self, sels: Vec<Selection>) -> bool {
        let goals = vec![None; sels.len()];
        self.set_selections_with_goals(sels, goals)
    }

    /// Several selections with their sticky visible columns.
    pub(crate) fn set_selections_with_goals(
        &mut self,
        sels: Vec<Selection>,
        goals: Vec<Option<usize>>,
    ) -> bool {
        self.finish_composition();
        self.doc.history.close();
        let before = self.cur.all().to_vec();
        self.cur.set_with_goals(sels, goals, &self.doc.buffer);
        self.cur.all() != before.as_slice()
    }

    pub fn select_all(&mut self) -> bool {
        let len = self.doc.buffer.len();
        self.set_selection(0, len)
    }

    /// Moves every caret, extending its selection when `extend`. Returns whether any moved.
    pub fn move_caret(&mut self, motion: Motion, extend: bool) -> bool {
        self.finish_composition();
        let tab = self.doc.indent.size;
        let b = &self.doc.buffer;
        let hidden = self.cur.folds.hidden(b);
        let mut sels = Vec::with_capacity(self.cur.len());
        let mut goals = Vec::with_capacity(self.cur.len());
        for (i, &sel) in self.cur.all().iter().enumerate() {
            let (at, goal) = target(b, &hidden, sel, self.cur.goal(i), motion, extend, tab);
            sels.push(if extend {
                Selection::new(sel.anchor, at)
            } else {
                Selection::caret(at)
            });
            goals.push(goal);
        }
        let before = self.cur.all().to_vec();
        self.cur.set_with_goals(sels, goals, &self.doc.buffer);
        self.doc.history.close();
        self.cur.all() != before.as_slice()
    }

    // ---- the edit pipeline ------------------------------------------------------------------

    /// Applies ascending, disjoint `ops` as one change and one undo step of `kind`, then sets
    /// the selections to `after` (one pair per selection, the primary one first).
    pub(crate) fn apply_ops(
        &mut self,
        ops: Vec<Op>,
        after: Vec<(Pos, Pos)>,
        kind: EditKind,
    ) -> Option<EditorChange> {
        if self.doc.editing != Editing::Enabled {
            return None;
        }
        self.finish_composition();
        let b = &self.doc.buffer;
        let edits: Vec<Edit> = ops
            .into_iter()
            .map(|op| {
                let range = b.span(op.range.start, op.range.end);
                Edit {
                    old: b.slice(range.clone()).to_owned(),
                    new: normalize(&op.text).into_owned(),
                    range,
                }
            })
            .collect();
        debug_assert!(edits.windows(2).all(|w| w[0].range.end <= w[1].range.start));
        let posts = new_ranges(&edits);
        let resolve = |p: Pos| match p {
            Pos::Old(offset, left) => map_offset(
                edits
                    .iter()
                    .map(|e| (e.range.start, e.range.end, e.new.len())),
                offset,
                left,
            ),
            Pos::New(i, k) => posts.get(i).map_or(0, |r| r.start + k),
            Pos::End(i, k) => posts.get(i).map_or(0, |r| r.end + k),
        };
        let sels: Vec<Selection> = after
            .iter()
            .map(|&(a, h)| Selection::new(resolve(a), resolve(h)))
            .collect();
        let edits: Vec<Edit> = edits.into_iter().filter(|e| e.old != e.new).collect();
        if edits.is_empty() {
            self.cur.set(sels, &self.doc.buffer);
            return None;
        }
        let before = self.cur.all().to_vec();
        let version_before = self.doc.alternative;
        let text_edits = self.doc.apply(&edits);
        self.doc.alternative = self.doc.version;
        self.cur.folds.follow(&text_edits);
        self.cur.set(sels, &self.doc.buffer);
        self.doc.history.record(Step {
            edits,
            kind,
            before,
            after: self.cur.all().to_vec(),
            version_before,
            version_after: self.doc.alternative,
        });
        Some(EditorChange {
            kind: ChangeKind::Edit,
            edits: text_edits,
            version: self.doc.version,
            alternative_version: self.doc.alternative,
        })
    }

    /// One op per selection (`f` gets the selection's index and value; `None` leaves the
    /// selection to move with the others' edits). Overlapping ops join.
    pub(crate) fn per_selection(
        &mut self,
        kind: EditKind,
        mut f: impl FnMut(&Document, usize, Selection) -> Option<(Range<usize>, String, Place)>,
    ) -> Option<EditorChange> {
        let sels = self.cur.all().to_vec();
        let mut ops: Vec<Op> = Vec::new();
        let mut places: Vec<Option<(usize, Place)>> = vec![None; sels.len()];
        for i in self.cur.sorted() {
            let Some((range, text, place)) = f(self.doc, i, sels[i]) else {
                continue;
            };
            let range = self.doc.buffer.span(range.start, range.end);
            if let Some(last) = ops.last_mut()
                && range.start < last.range.end
            {
                let offset = last.text.len();
                last.range.end = last.range.end.max(range.end);
                last.text.push_str(&text);
                let place = match place {
                    Place::At(k) => Place::At(offset + k),
                    other => other,
                };
                places[i] = Some((ops.len() - 1, place));
                continue;
            }
            ops.push(Op { range, text });
            places[i] = Some((ops.len() - 1, place));
        }
        if ops.is_empty() {
            return None;
        }
        let after = sels
            .iter()
            .zip(&places)
            .map(|(&sel, place)| match place {
                Some((op, Place::End)) => (Pos::End(*op, 0), Pos::End(*op, 0)),
                Some((op, Place::At(k))) => (Pos::New(*op, *k), Pos::New(*op, *k)),
                _ => keep(sel),
            })
            .collect();
        self.apply_ops(ops, after, kind)
    }

    /// Replaces `range` as one undoable step of its own (programmatic edits); one caret
    /// remains after the new text.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Option<EditorChange> {
        let ops = vec![Op::new(range, text)];
        self.apply_ops(ops, vec![(Pos::End(0, 0), Pos::End(0, 0))], EditKind::Other)
    }

    /// Replaces ascending, disjoint ranges as one change and one undo step (Replace All);
    /// the selections move through the edits.
    pub(crate) fn replace_ranges(&mut self, ops: Vec<Op>) -> Option<EditorChange> {
        let after = self.cur.all().iter().map(|&s| keep(s)).collect();
        self.apply_ops(ops, after, EditKind::Other)
    }

    // ---- typing -----------------------------------------------------------------------------

    /// Typed text replaces every selection; consecutive typing joins one undo step.
    pub fn type_text(&mut self, text: &str) -> Option<EditorChange> {
        if text.is_empty() && self.cur.all().iter().all(Selection::is_empty) {
            return None;
        }
        let kind = if text == " " {
            match self.doc.history.open_kind() {
                Some(EditKind::TypingFirstSpace | EditKind::TypingConsecutiveSpace) => {
                    EditKind::TypingConsecutiveSpace
                }
                _ => EditKind::TypingFirstSpace,
            }
        } else {
            EditKind::TypingOther
        };
        self.per_selection(kind, |_, _, sel| {
            Some((sel.range(), text.to_owned(), Place::End))
        })
    }

    /// Enter: a line break carrying each line's indentation up to its caret.
    pub fn newline(&mut self) -> Option<EditorChange> {
        self.per_selection(EditKind::TypingOther, |doc, _, sel| {
            let range = sel.range();
            let p = doc.buffer.point(range.start);
            let line = doc.buffer.line(p.line);
            let indent = &line[..leading_whitespace(line).min(p.column)];
            Some((range, format!("\n{indent}"), Place::End))
        })
    }

    /// Tab: inserts indentation at each caret (or over a selection inside one line), or
    /// indents every selected line when a selection spans lines or a whole line.
    pub fn tab(&mut self) -> Option<EditorChange> {
        let b = &self.doc.buffer;
        let lines = self.cur.all().iter().any(|sel| {
            let (first, last) = (b.point(sel.start()), b.point(sel.end()));
            !sel.is_empty()
                && (first.line != last.line
                    || (first.column == 0 && last.column == b.line_len(last.line)))
        });
        if lines {
            return self.shift_lines(false);
        }
        let (size, tabs) = (self.doc.indent.size, self.doc.indent.tabs);
        self.per_selection(EditKind::Other, |doc, _, sel| {
            let p = doc.buffer.point(sel.start());
            let visible = words::visible_column(doc.buffer.line(p.line), p.column, size);
            let text = if tabs {
                "\t".to_owned()
            } else {
                " ".repeat(size - visible % size)
            };
            Some((sel.range(), text, Place::End))
        })
    }

    /// Shift+Tab: outdents every line of every selection.
    pub fn outdent(&mut self) -> Option<EditorChange> {
        self.shift_lines(true)
    }

    /// Indents (or outdents) the lines of every selection to the next (or previous) stop;
    /// empty lines inside a multi-line selection stay as they are.
    pub(crate) fn shift_lines(&mut self, unshift: bool) -> Option<EditorChange> {
        let b = &self.doc.buffer;
        let (size, tabs) = (self.doc.indent.size, self.doc.indent.tabs);
        let mut lines = std::collections::BTreeMap::<usize, bool>::new();
        for sel in self.cur.all() {
            let first = b.line_of(sel.start());
            let mut last = b.line_of(sel.end());
            if last > first && sel.end() == b.line_start(last) {
                last -= 1;
            }
            for line in first..=last {
                *lines.entry(line).or_insert(false) |= first != last;
            }
        }
        let mut ops = Vec::new();
        for (&line, &multi) in &lines {
            let text = b.line(line);
            let lead = leading_whitespace(text);
            let skip = if unshift {
                text.is_empty() || lead == 0
            } else {
                text.is_empty() && multi
            };
            if skip {
                continue;
            }
            let column = words::visible_column(text, lead, size);
            let desired = if unshift {
                prev_indent_stop(column, size)
            } else {
                next_indent_stop(column, size)
            };
            let indent = if tabs {
                format!(
                    "{}{}",
                    "\t".repeat(desired / size),
                    " ".repeat(desired % size)
                )
            } else {
                " ".repeat(desired)
            };
            let start = b.line_start(line);
            ops.push(Op::new(start..start + lead, indent));
        }
        if ops.is_empty() {
            return None;
        }
        // A line start stays put; other positions keep their place in the line's content.
        let pos = |offset: usize| Pos::Old(offset, b.point(offset).column == 0);
        let after = self
            .cur
            .all()
            .iter()
            .map(|s| (pos(s.anchor), pos(s.head)))
            .collect();
        self.apply_ops(ops, after, EditKind::Other)
    }

    // ---- deletion ---------------------------------------------------------------------------

    /// Backspace: each selection, else the previous character, or back to the previous
    /// indent stop inside leading whitespace; with `word`, back to the previous word start.
    pub fn backspace(&mut self, word: bool) -> Option<EditorChange> {
        let size = self.doc.indent.size;
        let kind = if word && self.cur.all().iter().any(Selection::is_empty) {
            EditKind::Other
        } else {
            EditKind::DeletingLeft
        };
        self.per_selection(kind, |doc, _, sel| {
            if !sel.is_empty() {
                return Some((sel.range(), String::new(), Place::At(0)));
            }
            let at = sel.head;
            if at == 0 {
                return None;
            }
            let b = &doc.buffer;
            let p = b.point(at);
            let line = b.line(p.line);
            let start = b.line_start(p.line);
            let from = if word {
                match words::delete_word_left(line, p.column) {
                    Some(column) => start + column,
                    None => at - 1,
                }
            } else if p.column > 0 && leading_whitespace(line) >= p.column {
                let visible = words::visible_column(line, p.column, size);
                let column = words::column_for_visible(line, prev_indent_stop(visible, size), size);
                start + column.min(p.column - 1)
            } else {
                b.prev_char(at)
            };
            Some((from..at, String::new(), Place::At(0)))
        })
    }

    /// Delete: each selection, else the next character (joining lines at a line end); with
    /// `word`, forward to the next word end.
    pub fn delete(&mut self, word: bool) -> Option<EditorChange> {
        let kind = if word && self.cur.all().iter().any(Selection::is_empty) {
            EditKind::Other
        } else {
            EditKind::DeletingRight
        };
        self.per_selection(kind, |doc, _, sel| {
            if !sel.is_empty() {
                return Some((sel.range(), String::new(), Place::At(0)));
            }
            let at = sel.head;
            let b = &doc.buffer;
            if at >= b.len() {
                return None;
            }
            let to = if word {
                let p = b.point(at);
                let line = b.line(p.line);
                match words::delete_word_right(line, p.column) {
                    Some(column) => b.line_start(p.line) + column,
                    None => {
                        // At a line end: the break and the next line's indentation.
                        let next = b.line(p.line + 1);
                        b.line_start(p.line + 1)
                            + words::next_word(next, 0).map_or(next.len(), |w| w.start)
                    }
                }
            } else {
                b.next_char(at)
            };
            Some((at..to, String::new(), Place::At(0)))
        })
    }

    // ---- clipboard --------------------------------------------------------------------------

    /// The clipboard payload of a copy (see [`Clip`]).
    pub fn copy(&self) -> Clip {
        Self::copy_of(self.doc, self.cur)
    }

    /// A copy of `cur`'s selections: their texts, or the lines of empty selections.
    pub(crate) fn copy_of(doc: &Document, cur: &Cursors) -> Clip {
        let b = &doc.buffer;
        let sels = cur.all();
        if sels.len() == 1 {
            let sel = sels[0];
            if sel.is_empty() {
                let line = b.line_of(sel.head);
                return Clip {
                    text: format!("{}\n", b.line(line)),
                    whole_line: true,
                    parts: Vec::new(),
                };
            }
            return Clip::text(b.slice(sel.range()));
        }
        if sels.iter().all(Selection::is_empty) {
            let mut lines: Vec<usize> = sels.iter().map(|s| b.line_of(s.head)).collect();
            lines.sort_unstable();
            lines.dedup();
            let parts: Vec<String> = lines.iter().map(|&l| b.line(l).to_owned()).collect();
            let text = parts.iter().map(|p| format!("{p}\n")).collect();
            return Clip {
                text,
                whole_line: true,
                parts,
            };
        }
        let mut parts = Vec::with_capacity(sels.len());
        let mut previous = None;
        for sel in sels {
            let line = b.line_of(sel.start());
            if !sel.is_empty() {
                parts.push(b.slice(sel.range()).to_owned());
            } else if previous != Some(line) {
                parts.push(b.line(line).to_owned());
            }
            previous = Some(line);
        }
        Clip {
            text: parts.join("\n"),
            whole_line: false,
            parts,
        }
    }

    /// Cut: each selection, or each empty selection's whole line.
    pub fn cut(&mut self) -> (Clip, Option<EditorChange>) {
        let clip = self.copy();
        if self.doc.editing != Editing::Enabled {
            return (clip, None);
        }
        let change = self.per_selection(EditKind::Other, |doc, _, sel| {
            let b = &doc.buffer;
            let range = if sel.is_empty() {
                let line = b.line_of(sel.head);
                if line + 1 < b.line_count() {
                    b.line_start(line)..b.line_start(line + 1)
                } else if line > 0 {
                    b.line_end(line - 1)..b.len()
                } else {
                    0..b.len()
                }
            } else {
                sel.range()
            };
            Some((range, String::new(), Place::At(0)))
        });
        (clip, change)
    }

    /// Paste: with several cursors and as many parts (or lines) in the clip, one per cursor;
    /// a whole line copied from an empty selection goes above each empty selection's line
    /// with its caret kept; otherwise the text replaces every selection.
    pub fn paste(&mut self, clip: &Clip) -> Option<EditorChange> {
        let n = self.cur.len();
        let parts: Option<Vec<String>> = (n > 1)
            .then(|| {
                if clip.parts.len() == n {
                    return Some(clip.parts.clone());
                }
                let text = normalize(&clip.text);
                let text = text.strip_suffix('\n').unwrap_or(&text);
                let lines: Vec<&str> = text.split('\n').collect();
                (lines.len() == n).then(|| lines.into_iter().map(str::to_owned).collect())
            })
            .flatten();
        if let Some(parts) = parts {
            return self.per_selection(EditKind::Other, |_, i, sel| {
                Some((sel.range(), parts[i].clone(), Place::End))
            });
        }
        let text = normalize(&clip.text).into_owned();
        let on_new_line = clip.whole_line && text.find('\n') == Some(text.len() - 1);
        self.per_selection(EditKind::Other, |doc, _, sel| {
            if on_new_line && sel.is_empty() {
                let start = doc.buffer.line_start(doc.buffer.line_of(sel.head));
                Some((start..start, text.clone(), Place::Keep))
            } else {
                Some((sel.range(), text.clone(), Place::End))
            }
        })
    }

    // ---- history ----------------------------------------------------------------------------

    /// Undo one step (available while [`Editing::HistoryOnly`]); this view gets the
    /// selections from before it.
    pub fn undo(&mut self) -> Option<EditorChange> {
        if self.doc.editing == Editing::ReadOnly {
            return None;
        }
        self.finish_composition();
        let step = self.doc.history.undo()?;
        let inverse: Vec<Edit> = step
            .edits
            .iter()
            .zip(new_ranges(&step.edits))
            .map(|(e, range)| Edit {
                range,
                old: e.new.clone(),
                new: e.old.clone(),
            })
            .collect();
        let edits = self.doc.apply(&inverse);
        self.cur.folds.follow(&edits);
        self.doc.alternative = step.version_before;
        self.cur.set(step.before, &self.doc.buffer);
        Some(EditorChange {
            kind: ChangeKind::Undo,
            edits,
            version: self.doc.version,
            alternative_version: self.doc.alternative,
        })
    }

    /// Redo one step (available while [`Editing::HistoryOnly`]).
    pub fn redo(&mut self) -> Option<EditorChange> {
        if self.doc.editing == Editing::ReadOnly {
            return None;
        }
        self.finish_composition();
        let step = self.doc.history.redo()?;
        let edits = self.doc.apply(&step.edits);
        self.cur.folds.follow(&edits);
        self.doc.alternative = step.version_after;
        self.cur.set(step.after, &self.doc.buffer);
        Some(EditorChange {
            kind: ChangeKind::Redo,
            edits,
            version: self.doc.version,
            alternative_version: self.doc.alternative,
        })
    }

    // ---- IME composition (primary selection only) -------------------------------------------

    /// Replaces `range` with `text` outside the history; the primary selection becomes
    /// `primary` (a range of the new text) and the others follow the edit.
    fn raw_replace(
        &mut self,
        range: Range<usize>,
        text: &str,
        primary: Option<Range<usize>>,
    ) -> (EditorChange, Range<usize>) {
        let range = self.doc.buffer.span(range.start, range.end);
        let edit = Edit {
            old: self.doc.buffer.slice(range.clone()).to_owned(),
            new: normalize(text).into_owned(),
            range: range.clone(),
        };
        let inserted = range.start..range.start + edit.new.len();
        let map = |offset: usize, left: bool| {
            map_offset(
                std::iter::once((edit.range.start, edit.range.end, edit.new.len())),
                offset,
                left,
            )
        };
        let mut sels: Vec<Selection> = self
            .cur
            .all()
            .iter()
            .map(|s| {
                if s.is_empty() {
                    Selection::caret(map(s.head, false))
                } else {
                    s.with_range(map(s.start(), true), map(s.end(), false))
                }
            })
            .collect();
        sels[0] = match primary {
            Some(r) => Selection::new(
                inserted.start + r.start.min(edit.new.len()),
                inserted.start + r.end.min(edit.new.len()),
            ),
            None => Selection::caret(inserted.end),
        };
        let edits = self.doc.apply(std::slice::from_ref(&edit));
        self.doc.alternative = self.doc.version;
        self.cur.folds.follow(&edits);
        self.cur.set(sels, &self.doc.buffer);
        let change = EditorChange {
            kind: ChangeKind::Edit,
            edits,
            version: self.doc.version,
            alternative_version: self.doc.alternative,
        };
        (change, inserted)
    }

    /// IME composition: `text` replaces `range` (else the composition, else the primary
    /// selection) and stays marked; `selected` is a range inside `text`. The composition
    /// becomes one undo step when committed. Other selections only follow the edit.
    pub fn compose(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) -> Option<EditorChange> {
        if self.doc.editing != Editing::Enabled {
            return None;
        }
        let marked = self.doc.composition.as_ref().map(|c| c.marked.clone());
        let range = range
            .or(marked.clone())
            .unwrap_or(self.cur.primary().range());
        let range = self.doc.buffer.span(range.start, range.end);
        // A range outside the current composition starts a new one.
        if let Some(m) = &marked
            && (range.start < m.start || range.end > m.end)
        {
            self.finish_composition();
        }
        if self.doc.composition.is_none() {
            self.doc.history.close();
            self.doc.composition = Some(Composition {
                start: range.start,
                original: self.doc.buffer.slice(range.clone()).to_owned(),
                before: self.cur.all().to_vec(),
                version_before: self.doc.alternative,
                marked: range.clone(),
            });
        }
        let (change, inserted) = self.raw_replace(range, text, selected);
        if let Some(c) = self.doc.composition.as_mut() {
            c.marked = inserted;
        }
        Some(change)
    }

    /// Commits text input: replaces `range` (else the composition, else the selection) with
    /// `text`. Without a composition this is typing (at every cursor when no other range is
    /// given).
    pub fn commit(&mut self, range: Option<Range<usize>>, text: &str) -> Option<EditorChange> {
        if self.doc.editing != Editing::Enabled {
            return None;
        }
        let Some(composition) = self.doc.composition.clone() else {
            return match range {
                Some(r) if r != self.cur.primary().range() => {
                    let r = self.doc.buffer.span(r.start, r.end);
                    let mut after: Vec<(Pos, Pos)> =
                        self.cur.all().iter().map(|&s| keep(s)).collect();
                    after[0] = (Pos::End(0, 0), Pos::End(0, 0));
                    self.apply_ops(vec![Op::new(r, text)], after, EditKind::TypingOther)
                }
                _ => self.type_text(text),
            };
        };
        let range = range.unwrap_or(composition.marked.clone());
        let range = self.doc.buffer.span(range.start, range.end);
        if range.start < composition.start || range.end > composition.marked.end {
            self.finish_composition();
            return self.commit(Some(range), text);
        }
        let (change, inserted) = self.raw_replace(range, text, None);
        self.doc.composition = None;
        let composed = self
            .doc
            .buffer
            .slice(composition.start..inserted.end)
            .to_owned();
        if composed != composition.original {
            self.doc.history.record(Step {
                edits: vec![Edit {
                    range: composition.start..composition.start + composition.original.len(),
                    old: composition.original,
                    new: composed,
                }],
                kind: EditKind::Other,
                before: composition.before,
                after: self.cur.all().to_vec(),
                version_before: composition.version_before,
                version_after: self.doc.alternative,
            });
        }
        Some(change)
    }
}
