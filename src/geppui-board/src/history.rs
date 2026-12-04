//! Whole-intention edit history over a document type the
//! consumer supplies. A gesture owns one before/after pair; intermediate solver frames never
//! enter history.
use crate::policy::DEFAULT_HISTORY_LIMIT;

/// A document an edit history and an edit transaction work on.
pub trait Document: Clone {
    /// Whether `other` is the same state for history purposes: an intention from one to
    /// the other changes nothing and is not recorded.
    fn same(&self, other: &Self) -> bool;
}

/// Undo/redo of whole intentions, capped at a limit of entries (the oldest are dropped).
#[derive(Clone, Debug)]
pub struct History<D> {
    undo_stack: Vec<D>,
    redo_stack: Vec<D>,
    gesture: Option<D>,
    limit: usize,
}

impl<D: Document> Default for History<D> {
    fn default() -> Self {
        Self::new()
    }
}

impl<D: Document> History<D> {
    /// An empty history keeping [`DEFAULT_HISTORY_LIMIT`] intentions.
    pub fn new() -> Self {
        Self::with_limit(DEFAULT_HISTORY_LIMIT)
    }
    /// An empty history keeping the newest `limit` intentions.
    pub fn with_limit(limit: usize) -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            gesture: None,
            limit,
        }
    }
    /// The most intentions this history keeps.
    pub fn limit(&self) -> usize {
        self.limit
    }
    /// Whether undo is available (never during a gesture).
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty() && self.gesture.is_none()
    }
    /// Whether redo is available (never during a gesture).
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty() && self.gesture.is_none()
    }
    /// Whether a gesture is open.
    pub fn active(&self) -> bool {
        self.gesture.is_some()
    }
    /// Recorded undo entries.
    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }
    /// Recorded redo entries.
    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }
    /// Opens a gesture with its before state (ignored while one is open).
    pub fn begin(&mut self, before: &D) {
        if self.gesture.is_none() {
            self.gesture = Some(before.clone());
        }
    }
    /// Closes the gesture and records it as one intention.
    pub fn finish(&mut self, after: &D) {
        if let Some(before) = self.gesture.take() {
            self.record(&before, after);
        }
    }
    /// Closes the gesture without recording; returns its before state.
    pub fn abort(&mut self) -> Option<D> {
        self.gesture.take()
    }
    /// Records one intention unless it changed nothing; clears redo; keeps the newest
    /// [`Self::limit`].
    pub fn record(&mut self, before: &D, after: &D) {
        if before.same(after) {
            return;
        }
        self.undo_stack.push(before.clone());
        self.redo_stack.clear();
        if self.undo_stack.len() > self.limit {
            self.undo_stack.remove(0);
        }
    }
    /// Steps back from `current`; returns the state to apply.
    pub fn undo(&mut self, current: &D) -> Option<D> {
        if !self.can_undo() {
            return None;
        }
        self.redo_stack.push(current.clone());
        self.undo_stack.pop()
    }
    /// Steps forward from `current`; returns the state to apply.
    pub fn redo(&mut self, current: &D) -> Option<D> {
        if !self.can_redo() {
            return None;
        }
        self.undo_stack.push(current.clone());
        self.redo_stack.pop()
    }
    /// Forgets everything.
    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.gesture = None;
    }
}
