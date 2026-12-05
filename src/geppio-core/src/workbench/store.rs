//! Where the edit session keeps the workbench document's bytes ([`WorkbenchStore`]).
use geppio_i18n::Msg;

use super::session::SessionError;

/// Why a store did not take the bytes ([`WorkbenchStore::set`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// Another content is stored than the one this store read or wrote: it is not replaced.
    Conflict,
    /// The bytes could not be stored (an internal reason, kept as data).
    Failed(String),
}

impl StoreError {
    /// The session's message and error for this failure.
    pub(crate) fn outcome(self) -> (Msg, SessionError) {
        match self {
            StoreError::Conflict => (Msg::EditSaveConflict, SessionError::Conflict),
            StoreError::Failed(e) => (Msg::EditSaveFailed, SessionError::Storage(e)),
        }
    }
}

/// Storage of the workbench document's bytes.
pub trait WorkbenchStore {
    /// The stored bytes, if any.
    fn get(&self) -> Result<Option<String>, String>;
    /// Replaces the stored bytes.
    fn set(&mut self, raw: &str) -> Result<(), StoreError>;
    /// Whether the stored bytes are `expected` (`None`: no document); a store may answer
    /// without copying them.
    fn holds(&self, expected: Option<&str>) -> Result<bool, String> {
        self.get().map(|stored| stored.as_deref() == expected)
    }
}

/// An in-memory store (tests and previews).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryStore {
    /// Stored bytes.
    pub raw: Option<String>,
}

impl WorkbenchStore for MemoryStore {
    fn get(&self) -> Result<Option<String>, String> {
        Ok(self.raw.clone())
    }
    fn set(&mut self, raw: &str) -> Result<(), StoreError> {
        self.raw = Some(raw.to_owned());
        Ok(())
    }
}
