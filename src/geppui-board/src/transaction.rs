//! The edit transaction over a document type the consumer supplies (the generic part of
//! GeppIO's edit session):
//!
//! - **committed, draft and checkpoint**: `committed` is the last saved document, the draft
//!   is what the user sees and the checkpoint is what Cancel restores; nothing is saved
//!   implicitly.
//! - **Undo/redo** move between whole intentions; one pointer gesture is one intention.
//! - **Gestures**: [`Transaction::pick_up`] → [`Transaction::preview`] frames (each solved
//!   by the consumer from the gesture's starting scene, see [`crate::pickup`]) →
//!   [`Transaction::commit_gesture`] or [`Transaction::cancel_gesture`], which restores the
//!   state at pickup exactly.
//!
//! Every refused operation leaves the transaction unchanged.
use std::fmt;

use crate::history::{Document, History};

/// Why a transaction refused an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransactionError {
    /// The operation needs an open edit session.
    NotEditing,
    /// A gesture is open (saves, undo and new gestures wait for it).
    GestureActive,
    /// No gesture is open.
    NoGesture,
}

impl fmt::Display for TransactionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TransactionError::NotEditing => "no edit session is open",
            TransactionError::GestureActive => "a gesture is open",
            TransactionError::NoGesture => "no gesture is open",
        })
    }
}

impl std::error::Error for TransactionError {}

/// Committed document, draft, Cancel checkpoint, whole-intention history and the open
/// gesture.
#[derive(Clone, Debug)]
pub struct Transaction<D> {
    committed: D,
    draft: D,
    checkpoint: D,
    history: History<D>,
    editing: bool,
}

impl<D: Document> Transaction<D> {
    /// A closed transaction over a saved document.
    pub fn new(committed: D) -> Self {
        Self::with_history(committed, History::new())
    }
    /// A closed transaction with its own (empty) history, for another history limit.
    pub fn with_history(committed: D, mut history: History<D>) -> Self {
        history.clear();
        Self {
            draft: committed.clone(),
            checkpoint: committed.clone(),
            committed,
            history,
            editing: false,
        }
    }
    /// The last saved document.
    pub fn committed(&self) -> &D {
        &self.committed
    }
    /// The document the user sees (equal to the committed one outside Edit).
    pub fn draft(&self) -> &D {
        &self.draft
    }
    /// What Cancel restores.
    pub fn checkpoint(&self) -> &D {
        &self.checkpoint
    }
    /// The whole-intention history.
    pub fn history(&self) -> &History<D> {
        &self.history
    }
    /// Whether Edit is open.
    pub fn editing(&self) -> bool {
        self.editing
    }
    /// Whether a gesture is open.
    pub fn gesture_active(&self) -> bool {
        self.history.active()
    }
    /// Whether undo is available.
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }
    /// Whether redo is available.
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }
    /// Whether the draft differs from the checkpoint.
    pub fn has_pending(&self) -> bool {
        !self.draft.same(&self.checkpoint)
    }

    /// Opens Edit over the committed document: the checkpoint is the committed document
    /// and the history starts empty. Opening an open session changes nothing.
    pub fn begin(&mut self) {
        if !self.editing {
            self.history.clear();
            self.checkpoint = self.committed.clone();
            self.draft = self.committed.clone();
            self.editing = true;
        }
    }
    /// One whole intention outside a gesture: recorded (unless it changes nothing) and
    /// shown.
    pub fn act(&mut self, next: D) -> Result<(), TransactionError> {
        self.ready()?;
        self.history.record(&self.draft, &next);
        self.draft = next;
        Ok(())
    }
    /// Steps back one whole intention. Returns whether it did.
    pub fn undo(&mut self) -> bool {
        match self.history.undo(&self.draft) {
            Some(previous) => {
                self.draft = previous;
                true
            }
            None => false,
        }
    }
    /// Steps forward one whole intention. Returns whether it did.
    pub fn redo(&mut self) -> bool {
        match self.history.redo(&self.draft) {
            Some(next) => {
                self.draft = next;
                true
            }
            None => false,
        }
    }
    /// Opens a gesture (a pickup) over the current draft.
    pub fn pick_up(&mut self) -> Result<(), TransactionError> {
        self.ready()?;
        self.history.begin(&self.draft);
        Ok(())
    }
    /// Shows one preview frame of the open gesture; history is untouched.
    pub fn preview(&mut self, next: D) -> Result<(), TransactionError> {
        if !self.history.active() {
            return Err(TransactionError::NoGesture);
        }
        self.draft = next;
        Ok(())
    }
    /// Releases the gesture: the shown frame stays and the whole gesture is one intention.
    pub fn commit_gesture(&mut self) -> Result<(), TransactionError> {
        if !self.history.active() {
            return Err(TransactionError::NoGesture);
        }
        self.history.finish(&self.draft);
        Ok(())
    }
    /// Cancels the gesture: the draft at pickup is restored and nothing enters history.
    pub fn cancel_gesture(&mut self) -> Result<(), TransactionError> {
        let before = self.history.abort().ok_or(TransactionError::NoGesture)?;
        self.draft = before;
        Ok(())
    }
    /// Saves the draft: it becomes the committed document and Cancel's checkpoint; Edit
    /// and the history stay open.
    pub fn save(&mut self) -> Result<(), TransactionError> {
        self.ready()?;
        self.committed = self.draft.clone();
        self.checkpoint = self.draft.clone();
        Ok(())
    }
    /// Saves the draft and closes Edit.
    pub fn conclude(&mut self) -> Result<(), TransactionError> {
        self.save()?;
        self.editing = false;
        self.history.clear();
        Ok(())
    }
    /// Leaves Edit and restores the checkpoint; an open gesture and the history are dropped.
    pub fn cancel(&mut self) {
        self.history.clear();
        self.draft = self.checkpoint.clone();
        self.editing = false;
    }

    fn ready(&self) -> Result<(), TransactionError> {
        if !self.editing {
            return Err(TransactionError::NotEditing);
        }
        if self.history.active() {
            return Err(TransactionError::GestureActive);
        }
        Ok(())
    }
}
