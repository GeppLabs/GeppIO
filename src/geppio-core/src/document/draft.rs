//! The bridge from an LF editor model to the exact draft. For every model change the host:
//!
//! 1. asks [`EndingsLedger::candidate`] for the proposed exact draft: the changes applied to
//!    the current draft with the disk text's first ending for new breaks, or, for an undo or
//!    redo back to a version the ledger knows, that version's exact endings;
//! 2. charges an unknown version to the window's [`super::DocumentHistoryBudget`] with
//!    [`super::history::edit_cost`] (a known undo or redo is free);
//! 3. accepts the draft with [`super::session::restore_disk_text`] and
//!    [`super::session::accepts_draft`];
//! 4. records the accepted draft's endings under the model's alternative version id with
//!    [`EndingsLedger::record`].
use std::collections::HashMap;

use super::edits::{InvalidChange, TextChange, apply_document_changes};
use super::eol::{apply_model_endings, first_newline, model_endings};

/// How the model reached its new version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModelStep {
    Edit,
    Undo,
    Redo,
}

/// A proposed exact draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub text: String,
    /// An undo or redo to a version whose endings are recorded: no history charge.
    pub known: bool,
}

/// The exact endings pattern of every accepted model version of one tab, keyed by the
/// editor's alternative version id (equal ids are equal model texts).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EndingsLedger {
    patterns: HashMap<u64, String>,
}

impl EndingsLedger {
    /// A ledger for a freshly loaded model at `version` holding `exact`'s model.
    pub fn new(version: u64, exact: &str) -> Self {
        let mut ledger = Self::default();
        ledger.record(version, exact);
        ledger
    }

    pub fn known(&self, version: u64) -> bool {
        self.patterns.contains_key(&version)
    }

    pub fn pattern(&self, version: u64) -> Option<&str> {
        self.patterns.get(&version).map(String::as_str)
    }

    /// The draft proposed by `changes` (LF-model coordinates of the version before them)
    /// that took the model to `version`, whose LF text is `normalized`.
    pub fn candidate(
        &self,
        exact: &str,
        disk: &str,
        changes: &[TextChange],
        step: ModelStep,
        version: u64,
        normalized: &str,
    ) -> Result<Candidate, InvalidChange> {
        let newline = first_newline(disk).unwrap_or("\n");
        let text = apply_document_changes(exact, changes, newline)?;
        match self.patterns.get(&version) {
            Some(pattern) if step != ModelStep::Edit => Ok(Candidate {
                text: apply_model_endings(normalized, pattern),
                known: true,
            }),
            _ => Ok(Candidate { text, known: false }),
        }
    }

    /// Remembers the endings of the draft accepted for `version`.
    pub fn record(&mut self, version: u64, accepted: &str) {
        self.patterns.insert(version, model_endings(accepted));
    }

    /// Forgets every version (the model was replaced, as on reload).
    pub fn clear(&mut self) {
        self.patterns.clear();
    }

    /// Bytes of recorded endings (one per line break).
    pub fn bytes(&self) -> usize {
        self.patterns.values().map(String::len).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_restores_the_exact_endings_of_a_known_version() {
        let disk = "a\r\nb\nc";
        let mut ledger = EndingsLedger::new(1, disk);
        let edit = [TextChange::new(5, 0, "\nd")];
        let next = ledger
            .candidate(disk, disk, &edit, ModelStep::Edit, 2, "a\nb\nc\nd")
            .unwrap();
        assert_eq!(
            next,
            Candidate {
                text: "a\r\nb\nc\r\nd".into(),
                known: false
            }
        );
        ledger.record(2, &next.text);
        let undo = [TextChange::new(5, 2, "")];
        let back = ledger
            .candidate(&next.text, disk, &undo, ModelStep::Undo, 1, "a\nb\nc")
            .unwrap();
        assert_eq!(
            back,
            Candidate {
                text: disk.into(),
                known: true
            }
        );
        // Without a draft line break, new breaks take the disk text's first ending.
        let empty = ledger
            .candidate(
                "",
                disk,
                &[TextChange::new(0, 0, "x\ny")],
                ModelStep::Edit,
                3,
                "x\ny",
            )
            .unwrap();
        assert_eq!(empty.text, "x\r\ny");
    }
}
