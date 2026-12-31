//! Text documents of GeppIO Code: the pure parts of the document
//! pipeline, held to recorded expected results by the differential tests (`tests/fixtures/documents.json`).
//!
//! - [`codec`]: disk bytes ↔ text (strict UTF-8, preserved byte-order mark, the 1 MiB cap,
//!   binary refusal) and the refusal messages.
//! - [`dialogs`]: the native dialogs of the document flows (texts, buttons, defaults).
//! - [`eol`]: the LF editor model and each version's exact disk endings
//!   and the status bar's EOL label.
//! - [`edits`]: LF-model edits applied to the exact draft so untouched EOL tokens survive.
//! - [`draft`]: the editor-to-draft bridge: candidates for edits, undo and redo, and the endings ledger.
//! - [`follow`]: when an open document looks at its file again, and what it does then.
//! - [`history`]: the accepted-history budget and its messages.
//! - [`language`]: language by extension, the status bar's list and the stable ids.
//! - [`status`]: Ln/Col and the status bar's labels.
//! - [`registry`]: the window's open documents (tabs, active, drafts, scopes) without I/O.
//! - [`session`]: open-document and draft limits, untitled names and tab labels.
//! - [`groups`]: the two editor groups, the tab arrangement and the session's group and tab
//!   decisions.
//! - [`recovery`]: draft recovery copies: the file codec, the slot policy, the coordinator,
//!   the editor side and the controls.
//!
//! Offsets are UTF-8 byte offsets into the LF-normalized model unless a name says UTF-16;
//! the tests convert UTF-16 units at their boundary.
pub mod codec;
pub mod dialogs;
pub mod draft;
pub mod edits;
pub mod eol;
pub mod follow;
pub mod groups;
pub mod history;
pub mod language;
pub mod recovery;
pub mod registry;
pub mod session;
pub mod status;

pub use codec::{Decoded, DocumentError, decode, encode};
pub use draft::EndingsLedger;
pub use edits::{InvalidChange, TextChange, apply_document_changes, apply_editor_text};
pub use eol::{EolKind, apply_model_endings, document_eol, editor_text, model_endings};
pub use history::DocumentHistoryBudget;
pub use language::{DOCUMENT_LANGUAGES, DocumentLanguage, document_language, is_prose};
pub use status::{CursorPosition, document_cursor};

/// Largest document, in bytes on disk including a byte-order mark (`DOCUMENT_LIMIT`).
pub const DOCUMENT_LIMIT: usize = geppio_fs::limits::DOCUMENT;
/// Open documents per window (`DOCUMENT_SESSION_LIMITS.count`).
pub const SESSION_COUNT: usize = 8;
/// Bytes of all open documents together (`DOCUMENT_SESSION_LIMITS.bytes`).
pub const SESSION_BYTES: usize = 8 * DOCUMENT_LIMIT;
