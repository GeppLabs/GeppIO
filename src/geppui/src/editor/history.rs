//! Undo and redo. Each step is a set of replacements of the text (one per cursor for typing
//! with several cursors, one for most commands) with the selections before and after it and
//! the alternative version ids around it. Consecutive edits of one typing run join one step
//! (undo stops): typing, a space after a word, deleting left or right; anything else,
//! a caret move, an undo or a redo closes the run.
use std::{collections::VecDeque, ops::Range};

use super::state::Selection;

/// How an edit was made, for undo grouping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EditKind {
    /// Paste, cut, indentation, composition and programmatic edits: always a step of their own.
    Other,
    DeletingLeft,
    DeletingRight,
    TypingOther,
    TypingFirstSpace,
    TypingConsecutiveSpace,
}

impl EditKind {
    fn typing(self) -> bool {
        matches!(
            self,
            Self::TypingOther | Self::TypingFirstSpace | Self::TypingConsecutiveSpace
        )
    }
    fn normalized(self) -> Self {
        match self {
            Self::TypingConsecutiveSpace => Self::TypingFirstSpace,
            other => other,
        }
    }
}

/// Whether an undo stop falls between two consecutive edits of these kinds.
pub fn stop_between(previous: EditKind, next: EditKind) -> bool {
    if previous == EditKind::Other || next == EditKind::Other {
        return true;
    }
    if previous.typing() && !next.typing() {
        return true;
    }
    if previous == EditKind::TypingFirstSpace {
        // `abc |d` joins; `abc  |d` stops.
        return false;
    }
    previous.normalized() != next.normalized()
}

/// One replacement: `range` of the text before the step held `old` and now holds `new`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub old: String,
    pub new: String,
}

impl Edit {
    /// Where the new text lies after the edit, when it is the only edit of its step (or the
    /// first one).
    pub fn new_range(&self) -> Range<usize> {
        self.range.start..self.range.start + self.new.len()
    }

    /// `next`, applied right after `self`, folded into one edit when the two touch. Both
    /// ranges are read in the text after `self` (where `self.range.start` still holds).
    fn merge(&mut self, next: &Edit) -> bool {
        let new_end = self.range.start + self.new.len();
        if next.range.start >= self.range.start && next.range.end <= new_end {
            let (a, b) = (
                next.range.start - self.range.start,
                next.range.end - self.range.start,
            );
            self.new.replace_range(a..b, &next.new);
        } else if next.range.end == self.range.start {
            self.old.insert_str(0, &next.old);
            self.new.insert_str(0, &next.new);
            self.range.start = next.range.start;
        } else if next.range.start == new_end {
            self.old.push_str(&next.old);
            self.new.push_str(&next.new);
            self.range.end += next.old.len();
        } else {
            return false;
        }
        true
    }
}

/// Where each edit's new text lies after a step whose `edits` are ascending and disjoint in
/// the text before it.
pub fn new_ranges(edits: &[Edit]) -> Vec<Range<usize>> {
    let mut shift = 0isize;
    edits
        .iter()
        .map(|e| {
            let start = (e.range.start as isize + shift) as usize;
            shift += e.new.len() as isize - e.old.len() as isize;
            start..start + e.new.len()
        })
        .collect()
}

/// `next` (ascending, disjoint, read in the text after `top`) folded into `top` edit by edit:
/// both have as many edits and each next edit touches its own top edit only (a typing run
/// with several cursors). All or nothing.
fn merge_sets(top: &mut Vec<Edit>, next: &[Edit]) -> bool {
    if top.len() != next.len() || top.is_empty() {
        return false;
    }
    let posts = new_ranges(top);
    let mut merged = Vec::with_capacity(top.len());
    for (i, (t, n)) in top.iter().zip(next).enumerate() {
        let lo = if i == 0 { 0 } else { posts[i - 1].end };
        let hi = posts.get(i + 1).map_or(usize::MAX, |p| p.start);
        if n.range.start < lo || n.range.end > hi {
            return false;
        }
        let post = posts[i].start;
        let mut local = Edit {
            range: post..post + t.old.len(),
            old: t.old.clone(),
            new: t.new.clone(),
        };
        if !local.merge(n) {
            return false;
        }
        // Back to the text before `top`: the text before this edit moved by `post - start`.
        let start = local.range.start + t.range.start - post;
        merged.push(Edit {
            range: start..start + local.old.len(),
            old: local.old,
            new: local.new,
        });
    }
    if merged.windows(2).any(|w| w[0].range.end > w[1].range.start) {
        return false;
    }
    *top = merged;
    true
}

/// An undoable step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// Ascending, disjoint replacements in the text before the step.
    pub edits: Vec<Edit>,
    pub kind: EditKind,
    /// The selections before and after the step (the first is the primary one).
    pub before: Vec<Selection>,
    pub after: Vec<Selection>,
    /// Alternative version ids before and after the step.
    pub version_before: u64,
    pub version_after: u64,
}

impl Step {
    fn bytes(&self) -> usize {
        self.edits.iter().map(|e| e.old.len() + e.new.len()).sum()
    }
}

/// Default number of undo steps kept.
pub const STEP_LIMIT: usize = 10_000;
/// Default bytes of replaced and inserted text kept.
pub const BYTE_LIMIT: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct History {
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    /// The last step still accepts the edits of its run.
    open: bool,
    bytes: usize,
    steps_limit: usize,
    bytes_limit: usize,
}

impl Default for History {
    fn default() -> Self {
        Self {
            undo: VecDeque::new(),
            redo: Vec::new(),
            open: false,
            bytes: 0,
            steps_limit: STEP_LIMIT,
            bytes_limit: BYTE_LIMIT,
        }
    }
}

impl History {
    /// Keeps at most `steps` steps and `bytes` bytes of edit text; the oldest go first.
    pub fn set_limits(&mut self, steps: usize, bytes: usize) {
        self.steps_limit = steps.max(1);
        self.bytes_limit = bytes;
        self.trim();
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }
    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }
    /// Bytes of edit text held by both stacks.
    pub fn bytes(&self) -> usize {
        self.bytes + self.redo.iter().map(Step::bytes).sum::<usize>()
    }
    /// The kind of the last step while its typing run is open.
    pub fn open_kind(&self) -> Option<EditKind> {
        if self.open {
            self.undo.back().map(|s| s.kind)
        } else {
            None
        }
    }
    /// Ends the current typing run.
    pub fn close(&mut self) {
        self.open = false;
    }
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.open = false;
        self.bytes = 0;
    }
    /// Forgets the redo steps.
    pub fn clear_redo(&mut self) {
        self.redo.clear();
    }

    /// Records an applied step; it joins the open step when its run allows.
    pub fn record(&mut self, step: Step) {
        self.redo.clear();
        if self.open
            && let Some(top) = self.undo.back_mut()
            && !stop_between(top.kind, step.kind)
        {
            let before = top.bytes();
            if merge_sets(&mut top.edits, &step.edits) {
                top.kind = step.kind;
                top.after = step.after;
                top.version_after = step.version_after;
                self.bytes = self.bytes + top.bytes() - before;
                self.open = true;
                self.trim();
                return;
            }
        }
        self.open = step.kind != EditKind::Other;
        self.bytes += step.bytes();
        self.undo.push_back(step);
        self.trim();
    }

    fn trim(&mut self) {
        while self.undo.len() > self.steps_limit
            || (self.bytes > self.bytes_limit && self.undo.len() > 1)
        {
            if let Some(old) = self.undo.pop_front() {
                self.bytes -= old.bytes();
            }
        }
    }

    /// The step to revert; the caller applies each `edit.old` over its new range.
    pub fn undo(&mut self) -> Option<Step> {
        self.open = false;
        let step = self.undo.pop_back()?;
        self.bytes -= step.bytes();
        self.redo.push(step.clone());
        Some(step)
    }

    /// The step to reapply; the caller applies each `edit.new` over its range.
    pub fn redo(&mut self) -> Option<Step> {
        self.open = false;
        let step = self.redo.pop()?;
        self.bytes += step.bytes();
        self.undo.push_back(step.clone());
        self.trim();
        Some(step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(range: Range<usize>, old: &str, new: &str) -> Edit {
        Edit {
            range,
            old: old.into(),
            new: new.into(),
        }
    }

    fn steps(edits: Vec<Edit>, kind: EditKind) -> Step {
        Step {
            edits,
            kind,
            before: vec![Selection::caret(0)],
            after: vec![Selection::caret(0)],
            version_before: 0,
            version_after: 0,
        }
    }

    fn step(range: Range<usize>, old: &str, new: &str, kind: EditKind) -> Step {
        steps(vec![edit(range, old, new)], kind)
    }

    #[test]
    fn typing_runs_stop_between_edit_kinds() {
        use EditKind::*;
        assert!(!stop_between(TypingOther, TypingOther));
        assert!(stop_between(TypingOther, TypingFirstSpace));
        assert!(!stop_between(TypingFirstSpace, TypingOther));
        assert!(!stop_between(TypingFirstSpace, TypingConsecutiveSpace));
        assert!(stop_between(TypingConsecutiveSpace, TypingOther));
        assert!(stop_between(TypingOther, DeletingLeft));
        assert!(!stop_between(DeletingLeft, DeletingLeft));
        assert!(stop_between(DeletingLeft, DeletingRight));
        assert!(stop_between(Other, Other));
    }

    #[test]
    fn runs_fold_into_one_edit() {
        let mut h = History::default();
        h.record(step(0..0, "", "a", EditKind::TypingOther));
        h.record(step(1..1, "", "b", EditKind::TypingOther));
        h.record(step(1..2, "b", "", EditKind::DeletingLeft));
        assert_eq!(h.undo_len(), 2);
        // Backspace runs fold leftward, Delete runs rightward.
        let mut h = History::default();
        h.record(step(4..5, "d", "", EditKind::DeletingLeft));
        h.record(step(3..4, "c", "", EditKind::DeletingLeft));
        h.record(step(0..1, "a", "", EditKind::DeletingLeft));
        assert_eq!(h.undo_len(), 2, "not touching: a new step");
        h.undo();
        let s = h.undo().unwrap();
        assert_eq!(
            (s.edits[0].range.clone(), s.edits[0].old.as_str()),
            (3..5, "cd")
        );
        let mut h = History::default();
        h.record(step(1..2, "b", "", EditKind::DeletingRight));
        h.record(step(1..2, "c", "", EditKind::DeletingRight));
        let s = h.undo().unwrap();
        assert_eq!(
            (s.edits[0].range.clone(), s.edits[0].old.as_str()),
            (1..3, "bc")
        );
        assert!(h.can_redo());
        h.record(step(0..0, "", "x", EditKind::Other));
        assert!(!h.can_redo(), "a new edit forgets redo");
        h.set_limits(1, usize::MAX);
        assert_eq!(h.undo_len(), 1);
    }

    #[test]
    fn multi_cursor_runs_fold_per_cursor() {
        // Carets at 0 and 10 type "a", then "b" (read after the first step: 1 and 12).
        let mut h = History::default();
        h.record(steps(
            vec![edit(0..0, "", "a"), edit(10..10, "", "a")],
            EditKind::TypingOther,
        ));
        h.record(steps(
            vec![edit(1..1, "", "b"), edit(12..12, "", "b")],
            EditKind::TypingOther,
        ));
        assert_eq!(h.undo_len(), 1);
        let s = h.undo().unwrap();
        assert_eq!(s.edits, vec![edit(0..0, "", "ab"), edit(10..10, "", "ab")]);
        assert_eq!(new_ranges(&s.edits), vec![0..2, 12..14]);
        // Backspace with two carets folds leftward per cursor.
        let mut h = History::default();
        h.record(steps(
            vec![edit(2..3, "c", ""), edit(8..9, "z", "")],
            EditKind::DeletingLeft,
        ));
        h.record(steps(
            vec![edit(1..2, "b", ""), edit(6..7, "y", "")],
            EditKind::DeletingLeft,
        ));
        let s = h.undo().unwrap();
        assert_eq!(s.edits, vec![edit(1..3, "bc", ""), edit(7..9, "yz", "")]);
        // A different number of edits starts a new step.
        let mut h = History::default();
        h.record(steps(vec![edit(0..0, "", "a")], EditKind::TypingOther));
        h.record(steps(
            vec![edit(1..1, "", "b"), edit(3..3, "", "b")],
            EditKind::TypingOther,
        ));
        assert_eq!(h.undo_len(), 2);
    }
}
