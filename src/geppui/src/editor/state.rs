//! The editor model without GPUI, in two parts:
//! - [`Document`]: what every view of one document shares (text, undo history, versions,
//!   indentation, editing mode, IME composition, language and highlighting cache);
//! - [`Cursors`]: what each view owns (its selections, in insertion order with the primary
//!   one first, and their sticky columns).
//!
//! [`Commands`] borrows one of each and implements every editing command (`commands.rs`,
//! `lines.rs`, `select.rs`): smart Home, sticky vertical column,
//! word motions, tab stops, indentation kept on Enter, whole-line copy of an empty selection,
//! typing-run undo and multiple cursors. [`EditorState`] owns one of each for single-view
//! use and tests.
use std::ops::Range;

use std::rc::Rc;

use super::brackets::{BracketCache, BracketIndex};
use super::buffer::{TextBuffer, utf16_len};
use super::folding::{self, FoldRange, Folds};
use super::history::{Edit, History};
use super::syntax::{Highlighter, Language, Token};
use super::words;

/// A selection: `anchor` stays put while `head` (the caret) moves. Byte offsets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub const fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head }
    }
    pub const fn caret(at: usize) -> Self {
        Self {
            anchor: at,
            head: at,
        }
    }
    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }
    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }
    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
    /// The head lies before the anchor.
    pub fn reversed(&self) -> bool {
        self.head < self.anchor
    }
    /// `start..end` keeping this selection's direction.
    pub(crate) fn with_range(&self, start: usize, end: usize) -> Self {
        if self.reversed() {
            Self::new(end, start)
        } else {
            Self::new(start, end)
        }
    }
}

/// What the user may change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Editing {
    #[default]
    Enabled,
    /// No new edits; undo and redo still move through the history (a locked draft).
    HistoryOnly,
    /// Navigation, selection and copy only.
    ReadOnly,
}

/// Indentation: tabs or spaces, and the tab stop width (also the indent width).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Indent {
    pub tabs: bool,
    pub size: usize,
}

impl Default for Indent {
    /// The default: four spaces.
    fn default() -> Self {
        Self {
            tabs: false,
            size: 4,
        }
    }
}

/// The indentation a text already uses (lines indented with tabs against spaces, and the most
/// common step between consecutive space-indented lines), or `fallback`.
pub fn detect_indent(text: &str, fallback: Indent) -> Indent {
    let (mut tabs, mut spaces) = (0usize, 0usize);
    let mut steps = [0usize; 9];
    let mut previous: Option<usize> = None;
    for line in text.lines().take(10_000) {
        let content = line.trim_start_matches([' ', '\t']);
        if content.is_empty() {
            continue;
        }
        let lead = &line[..line.len() - content.len()];
        if lead.starts_with('\t') {
            tabs += 1;
            previous = None;
            continue;
        }
        let width = lead.len();
        if width > 0 && !lead.contains('\t') {
            spaces += 1;
        }
        if let Some(p) = previous {
            let step = width.abs_diff(p);
            if (2..=8).contains(&step) {
                steps[step] += 1;
            }
        }
        previous = (!lead.contains('\t')).then_some(width);
    }
    if tabs > spaces {
        return Indent {
            tabs: true,
            size: fallback.size,
        };
    }
    if spaces == 0 {
        return fallback;
    }
    // The most common step; ties prefer 4, then 2, then the smaller.
    let order = [4, 2, 8, 3, 6, 5, 7];
    let best = order
        .iter()
        .copied()
        .max_by_key(|&s| {
            (
                steps[s],
                std::cmp::Reverse(order.iter().position(|&o| o == s)),
            )
        })
        .filter(|&s| steps[s] > 0);
    Indent {
        tabs: false,
        size: best.unwrap_or(fallback.size),
    }
}

/// Caret motions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    /// Smart Home: the first non-blank column, then column 0.
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
    /// Up or down this many lines.
    PageUp(usize),
    PageDown(usize),
}

/// How the text changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    Edit,
    Undo,
    Redo,
}

/// One replacement in the text before the change: `range` (UTF-8) now holds `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range<usize>,
    pub text: String,
    /// UTF-16 units the replaced text had.
    pub removed_utf16: usize,
}

impl TextEdit {
    pub fn inserted_utf16(&self) -> usize {
        utf16_len(&self.text)
    }
}

/// A text change for the host; see the module documentation of [`super`] for the contract.
/// `edits` never overlap and come in descending `range.start` order, so every range is read
/// in the text before the change and they also apply in order, each to the text the
/// previous one left. `alternative_version` is equal for equal texts reached by undo and redo;
/// `version` grows by one with every change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorChange {
    pub kind: ChangeKind,
    pub edits: Vec<TextEdit>,
    pub version: u64,
    pub alternative_version: u64,
}

/// Clipboard text; `whole_line` when it holds lines copied from empty selections. `parts`
/// holds each selection's text when several selections were copied (joined by LF in
/// `text`): a paste with as many cursors gives each cursor its part.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clip {
    pub text: String,
    pub whole_line: bool,
    pub parts: Vec<String>,
}

impl Clip {
    /// A plain clipboard text.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
}

/// A displayed position: 1-based line and 1-based column in characters (Unicode scalar
/// values), the steps the caret takes with the arrow keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct Composition {
    /// Where the composed text starts and what it replaced.
    pub start: usize,
    pub original: String,
    pub before: Vec<Selection>,
    pub version_before: u64,
    /// The composition text now in the buffer.
    pub marked: Range<usize>,
}

/// `offset` through ascending, disjoint replacements (`start`, `end`, new length) of the
/// text it was read in. An offset inside a replaced range, or at an insertion point, goes
/// before the new text when `stick_left`, else after it.
pub(crate) fn map_offset(
    edits: impl Iterator<Item = (usize, usize, usize)>,
    offset: usize,
    stick_left: bool,
) -> usize {
    let mut delta = 0isize;
    for (start, end, len) in edits {
        if offset < start {
            break;
        }
        if offset > end || (offset == end && end > start) {
            delta += len as isize - (end - start) as isize;
            continue;
        }
        let at = if stick_left { start } else { start + len };
        return (at as isize + delta) as usize;
    }
    (offset as isize + delta) as usize
}

/// The shared part of an editor: everything but the views' selections and scroll.
#[derive(Clone, Debug)]
pub struct Document {
    pub(crate) buffer: TextBuffer,
    pub(crate) history: History,
    pub(crate) indent: Indent,
    pub(crate) editing: Editing,
    pub(crate) version: u64,
    pub(crate) alternative: u64,
    pub(crate) composition: Option<Composition>,
    pub(crate) syntax: Highlighter,
    /// Widest line in visible columns, for the version and tab size it was measured at.
    widest: Option<(u64, usize, usize)>,
    /// Bracket pairs and Markdown headings per line, and the last version's index.
    brackets: BracketCache,
    /// The folding ranges of a version and tab size.
    folds: Option<(u64, usize, Rc<Vec<FoldRange>>)>,
}

impl Default for Document {
    fn default() -> Self {
        Self::new("")
    }
}

impl Document {
    pub fn new(text: &str) -> Self {
        Self {
            buffer: TextBuffer::new(text),
            history: History::default(),
            indent: Indent::default(),
            editing: Editing::Enabled,
            version: 1,
            alternative: 1,
            composition: None,
            syntax: Highlighter::default(),
            widest: None,
            brackets: BracketCache::default(),
            folds: None,
        }
    }

    /// Replaces the text: the history clears and a new version begins.
    pub fn set_text(&mut self, text: &str) {
        self.buffer = TextBuffer::new(text);
        self.history.clear();
        self.composition = None;
        self.syntax.reset();
        self.brackets.reset();
        self.folds = None;
        self.version += 1;
        self.alternative = self.version;
    }

    pub fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }
    pub fn text(&self) -> &str {
        self.buffer.text()
    }
    pub fn editing(&self) -> Editing {
        self.editing
    }
    pub fn set_editing(&mut self, editing: Editing) {
        if editing != Editing::Enabled {
            self.finish_composition(None);
        }
        self.editing = editing;
    }
    pub fn indent(&self) -> Indent {
        self.indent
    }
    pub fn set_indent(&mut self, indent: Indent) {
        self.indent = Indent {
            tabs: indent.tabs,
            size: indent.size.clamp(1, 16),
        };
    }
    pub fn history(&self) -> &History {
        &self.history
    }
    pub fn history_mut(&mut self) -> &mut History {
        &mut self.history
    }
    pub fn version(&self) -> u64 {
        self.version
    }
    pub fn alternative_version(&self) -> u64 {
        self.alternative
    }
    pub fn can_undo(&self) -> bool {
        self.editing != Editing::ReadOnly && self.history.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        self.editing != Editing::ReadOnly && self.history.can_redo()
    }
    /// The IME composition range, when one is in progress and not empty.
    pub fn marked(&self) -> Option<Range<usize>> {
        self.composition
            .as_ref()
            .map(|c| c.marked.clone())
            .filter(|r| !r.is_empty())
    }
    pub fn composing(&self) -> bool {
        self.composition.is_some()
    }
    pub fn language(&self) -> Language {
        self.syntax.language()
    }
    /// Changes the highlighting language (the text and history stay).
    pub fn set_language(&mut self, language: Language) {
        if language != self.syntax.language() {
            self.syntax.set_language(language);
            self.brackets.reset();
            self.folds = None;
        }
    }

    /// The bracket pairs (and Markdown headings) of the current version.
    pub fn bracket_index(&mut self) -> Rc<BracketIndex> {
        self.brackets
            .index(self.version, &self.buffer, &mut self.syntax)
    }

    /// The folding ranges of the current version.
    pub fn fold_ranges(&mut self) -> Rc<Vec<FoldRange>> {
        let tab = self.indent.size;
        if let Some((v, t, ranges)) = &self.folds
            && *v == self.version
            && *t == tab
        {
            return ranges.clone();
        }
        let language = self.syntax.language();
        let index = folding::uses_brackets(language).then(|| self.bracket_index());
        let ranges = Rc::new(folding::compute_ranges(
            language,
            &self.buffer,
            tab,
            index.as_deref(),
        ));
        self.folds = Some((self.version, tab, ranges.clone()));
        ranges
    }

    /// The displayed position of `offset`.
    pub fn position_of(&self, offset: usize) -> Position {
        let p = self.buffer.point(offset);
        let start = self.buffer.line_start(p.line);
        Position {
            line: p.line + 1,
            column: self.buffer.text()[start..start + p.column].chars().count() + 1,
        }
    }
    /// The word (or run of separators or spaces) at `offset`.
    pub fn word_range(&self, offset: usize) -> Range<usize> {
        let p = self.buffer.point(offset);
        let start = self.buffer.line_start(p.line);
        let (a, b) = words::word_at(self.buffer.line(p.line), p.column);
        start + a..start + b
    }
    /// The run of word characters touching `offset` (after it, else before it), if any.
    pub fn word_at(&self, offset: usize) -> Option<Range<usize>> {
        let p = self.buffer.point(offset);
        let line = self.buffer.line(p.line);
        let start = self.buffer.line_start(p.line);
        let regular =
            |c: Option<char>| c.is_some_and(|c| words::class(c) == words::CharClass::Regular);
        let probe = if regular(line[p.column..].chars().next()) {
            p.column
        } else if regular(line[..p.column].chars().next_back()) {
            self.buffer.prev_char(offset) - start
        } else {
            return None;
        };
        let (a, b) = words::word_at(line, probe);
        Some(start + a..start + b)
    }
    /// `line` with its line break (the last line to the end).
    pub fn line_range(&self, line: usize) -> Range<usize> {
        let start = self.buffer.line_start(line);
        let end = if line + 1 < self.buffer.line_count() {
            self.buffer.line_start(line + 1)
        } else {
            self.buffer.len()
        };
        start..end
    }

    /// The highlighting tokens of `line` (byte offsets in the line) into `out`.
    pub fn highlight_line(&mut self, line: usize, out: &mut Vec<Token>) {
        self.syntax.line_tokens(&self.buffer, line, out);
    }

    /// The widest line in visible columns (measured once per version and tab size).
    pub fn widest_line(&mut self) -> usize {
        let tab = self.indent.size;
        if let Some((v, t, w)) = self.widest
            && v == self.version
            && t == tab
        {
            return w;
        }
        let widest = self
            .buffer
            .text()
            .split('\n')
            .map(|line| {
                if line.is_ascii() && !line.contains('\t') {
                    line.len()
                } else {
                    words::line_width(line, tab)
                }
            })
            .max()
            .unwrap_or(0);
        self.widest = Some((self.version, tab, widest));
        widest
    }

    /// Applies ascending, disjoint `edits` (read in the current text) as one change: the
    /// version grows by one. Returns the host's edits in descending order.
    pub(crate) fn apply(&mut self, edits: &[Edit]) -> Vec<TextEdit> {
        let mut out = Vec::with_capacity(edits.len());
        for e in edits.iter().rev() {
            let line = self.buffer.line_of(e.range.start);
            let removed = e.old.bytes().filter(|&b| b == b'\n').count();
            let added = e.new.bytes().filter(|&b| b == b'\n').count();
            self.buffer.replace(e.range.clone(), &e.new);
            self.syntax.edited(line, removed, added);
            self.brackets.edited(line, removed, added);
            out.push(TextEdit {
                range: e.range.clone(),
                text: e.new.clone(),
                removed_utf16: utf16_len(&e.old),
            });
        }
        self.version += 1;
        out
    }

    /// Ends a composition keeping its text (the platform unmarked it, or another command
    /// runs) and records it as one undo step, with `after` as the selections after it (the
    /// caret at its end by default).
    pub fn finish_composition(&mut self, after: Option<Vec<Selection>>) {
        let Some(composition) = self.composition.take() else {
            return;
        };
        let composed = self
            .buffer
            .slice(composition.start..composition.marked.end)
            .to_owned();
        if composed != composition.original {
            let after = after.unwrap_or_else(|| vec![Selection::caret(composition.marked.end)]);
            self.history.record(super::history::Step {
                edits: vec![Edit {
                    range: composition.start..composition.start + composition.original.len(),
                    old: composition.original,
                    new: composed,
                }],
                kind: super::history::EditKind::Other,
                before: composition.before,
                after,
                version_before: composition.version_before,
                version_after: self.alternative,
            });
        }
    }
}

/// One view's selections: never empty, in insertion order with the primary one first,
/// never overlapping, each with its sticky visible column; and the
/// view's collapsed folding regions, which the caret motions skip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cursors {
    sels: Vec<Selection>,
    goals: Vec<Option<usize>>,
    pub(crate) folds: Folds,
}

impl Default for Cursors {
    fn default() -> Self {
        Self {
            sels: vec![Selection::caret(0)],
            goals: vec![None],
            folds: Folds::default(),
        }
    }
}

impl Cursors {
    /// The primary selection (the status bar's caret, the IME's selection).
    pub fn primary(&self) -> Selection {
        self.sels[0]
    }
    /// Every selection, the primary one first, then in the order they were added.
    pub fn all(&self) -> &[Selection] {
        &self.sels
    }
    pub fn len(&self) -> usize {
        self.sels.len()
    }
    pub fn is_empty(&self) -> bool {
        false
    }
    pub fn is_multiple(&self) -> bool {
        self.sels.len() > 1
    }
    /// Indices of the selections in text order.
    pub fn sorted(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.sels.len()).collect();
        order.sort_by_key(|&i| (self.sels[i].start(), self.sels[i].end()));
        order
    }
    pub(crate) fn goal(&self, index: usize) -> Option<usize> {
        self.goals.get(index).copied().flatten()
    }
    /// The view's collapsed folding regions.
    pub fn folds(&self) -> &Folds {
        &self.folds
    }

    /// Replaces the selections (clipped to `buffer`); overlapping ones merge.
    pub fn set(&mut self, sels: Vec<Selection>, buffer: &TextBuffer) {
        let goals = vec![None; sels.len()];
        self.set_with_goals(sels, goals, buffer);
    }

    pub(crate) fn set_with_goals(
        &mut self,
        sels: Vec<Selection>,
        goals: Vec<Option<usize>>,
        buffer: &TextBuffer,
    ) {
        if sels.is_empty() {
            let folds = std::mem::take(&mut self.folds);
            *self = Self {
                folds,
                ..Self::default()
            };
            return;
        }
        self.sels = sels
            .into_iter()
            .map(|s| Selection::new(buffer.clip(s.anchor), buffer.clip(s.head)))
            .collect();
        self.goals = goals;
        self.goals.resize(self.sels.len(), None);
        self.merge();
    }

    /// Merges overlapping selections (touching ones when either is empty), keeping the one
    /// added first (and its direction).
    fn merge(&mut self) {
        let n = self.sels.len();
        if n < 2 {
            return;
        }
        let order = self.sorted();
        let mut keep = vec![true; n];
        let mut current = order[0];
        for &next in &order[1..] {
            let (a, b) = (self.sels[current], self.sels[next]);
            let overlap = if a.is_empty() || b.is_empty() {
                b.start() <= a.end()
            } else {
                b.start() < a.end()
            };
            if overlap {
                let (start, end) = (a.start().min(b.start()), a.end().max(b.end()));
                let (winner, loser) = (current.min(next), current.max(next));
                self.sels[winner] = self.sels[winner].with_range(start, end);
                keep[loser] = false;
                current = winner;
            } else {
                current = next;
            }
        }
        let mut i = 0;
        self.sels.retain(|_| {
            i += 1;
            keep[i - 1]
        });
        let mut i = 0;
        self.goals.retain(|_| {
            i += 1;
            keep[i - 1]
        });
    }

    /// Follows a change another view made: every selection moves through its edits
    /// (a caret at an insertion point ends after it).
    pub fn transform(&mut self, edits: &[TextEdit], buffer: &TextBuffer) {
        let map = |offset: usize, stick_left: bool| {
            map_offset(
                edits
                    .iter()
                    .rev()
                    .map(|e| (e.range.start, e.range.end, e.text.len())),
                offset,
                stick_left,
            )
        };
        let sels = self
            .sels
            .iter()
            .map(|s| {
                if s.is_empty() {
                    Selection::caret(map(s.head, false))
                } else {
                    s.with_range(map(s.start(), true), map(s.end(), false))
                }
            })
            .collect();
        self.folds.follow(edits);
        self.set(sels, buffer);
    }
}

/// One document with one view's selections: the editor model of a single view.
#[derive(Clone, Debug, Default)]
pub struct EditorState {
    pub doc: Document,
    pub cursors: Cursors,
}

/// Commands of one view over the shared document.
pub struct Commands<'a> {
    pub doc: &'a mut Document,
    pub cur: &'a mut Cursors,
}

impl EditorState {
    pub fn new(text: &str) -> Self {
        Self {
            doc: Document::new(text),
            cursors: Cursors::default(),
        }
    }
    /// The commands over this state.
    pub fn commands(&mut self) -> Commands<'_> {
        Commands {
            doc: &mut self.doc,
            cur: &mut self.cursors,
        }
    }
    /// Replaces the document: the caret goes to the start, the history is cleared and a new
    /// version begins.
    pub fn set_text(&mut self, text: &str) {
        self.doc.set_text(text);
        self.cursors = Cursors::default();
    }
    pub fn buffer(&self) -> &TextBuffer {
        self.doc.buffer()
    }
    pub fn text(&self) -> &str {
        self.doc.text()
    }
    /// The primary selection.
    pub fn selection(&self) -> Selection {
        self.cursors.primary()
    }
    pub fn selections(&self) -> &[Selection] {
        self.cursors.all()
    }
    pub fn editing(&self) -> Editing {
        self.doc.editing()
    }
    pub fn set_editing(&mut self, editing: Editing) {
        self.doc.set_editing(editing);
    }
    pub fn indent(&self) -> Indent {
        self.doc.indent()
    }
    pub fn set_indent(&mut self, indent: Indent) {
        self.doc.set_indent(indent);
    }
    pub fn history(&self) -> &History {
        self.doc.history()
    }
    pub fn version(&self) -> u64 {
        self.doc.version()
    }
    pub fn alternative_version(&self) -> u64 {
        self.doc.alternative_version()
    }
    pub fn can_undo(&self) -> bool {
        self.doc.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        self.doc.can_redo()
    }
    pub fn marked(&self) -> Option<Range<usize>> {
        self.doc.marked()
    }
    pub fn composing(&self) -> bool {
        self.doc.composing()
    }
    /// The primary caret's displayed position.
    pub fn position(&self) -> Position {
        self.doc.position_of(self.cursors.primary().head)
    }
    pub fn position_of(&self, offset: usize) -> Position {
        self.doc.position_of(offset)
    }
    pub fn word_range(&self, offset: usize) -> Range<usize> {
        self.doc.word_range(offset)
    }
    pub fn line_range(&self, line: usize) -> Range<usize> {
        self.doc.line_range(line)
    }
    pub fn copy(&self) -> Clip {
        Commands::copy_of(&self.doc, &self.cursors)
    }
    pub fn finish_composition(&mut self) {
        let after = self.cursors.all().to_vec();
        self.doc.finish_composition(Some(after));
    }
}

/// `EditorState` methods that run the command of the same name.
macro_rules! forward {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        impl EditorState {
            $(
                #[doc = concat!("Runs [`Commands::", stringify!($name), "`].")]
                pub fn $name(&mut self, $($arg: $ty),*) -> $ret {
                    self.commands().$name($($arg),*)
                }
            )*
        }
    };
}

forward! {
    set_selection(anchor: usize, head: usize) -> bool;
    set_selections(sels: Vec<Selection>) -> bool;
    select_all() -> bool;
    move_caret(motion: Motion, extend: bool) -> bool;
    replace(range: Range<usize>, text: &str) -> Option<EditorChange>;
    type_text(text: &str) -> Option<EditorChange>;
    newline() -> Option<EditorChange>;
    tab() -> Option<EditorChange>;
    outdent() -> Option<EditorChange>;
    backspace(word: bool) -> Option<EditorChange>;
    delete(word: bool) -> Option<EditorChange>;
    cut() -> (Clip, Option<EditorChange>);
    paste(clip: &Clip) -> Option<EditorChange>;
    undo() -> Option<EditorChange>;
    redo() -> Option<EditorChange>;
    compose(range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>) -> Option<EditorChange>;
    commit(range: Option<Range<usize>>, text: &str) -> Option<EditorChange>;
    delete_lines() -> Option<EditorChange>;
    move_lines(down: bool) -> Option<EditorChange>;
    copy_lines(down: bool) -> Option<EditorChange>;
    insert_line(below: bool) -> Option<EditorChange>;
    indent_lines() -> Option<EditorChange>;
    outdent_lines() -> Option<EditorChange>;
    toggle_line_comment() -> Option<EditorChange>;
    toggle_block_comment() -> Option<EditorChange>;
    expand_line_selection() -> bool;
    add_next_occurrence(match_case: bool, whole_word: bool) -> Option<Range<usize>>;
    select_all_occurrences(match_case: bool, whole_word: bool) -> bool;
    add_cursor_vertical(down: bool) -> Option<usize>;
    toggle_caret(offset: usize) -> bool;
    keep_primary() -> bool;
}
