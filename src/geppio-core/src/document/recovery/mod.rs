//! Draft recovery: plain-text copies of unsaved drafts in the app profile, offered back as
//! untitled documents after an interruption. The pure parts, without any
//! file access, clock or randomness (the host injects tokens and times and performs I/O):
//!
//! - [`codec`]: the `draft-recovery.v1` file (encoding and decoding
//!   of a generation), its limits and the document token.
//! - [`storage`]: the slot policy of `DraftStorage` (primary, `.previous` and `.tmp`): which
//!   slot a load trusts after an interruption, how a save rotates and how an inspection
//!   reconciles.
//! - [`coordinator`]: `DraftRecovery` together with the request
//!   handling (read, snapshot, restore, configure, clear): epochs, bindings, snapshots,
//!   retirement, restoration, configuration and reconciliation.
//! - [`editor`]: the editor side: which
//!   drafts are pending, the debounce, and the phase machine.
//! - [`controls`]: what the controls show (label, popover, notice) and the
//!   confirmation dialog.
//!
//! ## Driving recovery from the host
//!
//! 1. At startup read the three slots ([`storage::Slot`]) and call
//!    [`storage::DraftStorage::load`]; create the [`coordinator::DraftRecovery`] with the
//!    result, its `interrupted` flag and a fresh epoch token.
//! 2. Create the [`editor::EditorRecovery`] and dispatch [`editor::EditorRecovery::connect`]'s
//!    [`editor::Call`]. Every `Call` is answered by the coordinator (in process, one at a
//!    time: a coordinator operation that returns [`coordinator::Step::Write`] holds the queue
//!    until its storage write finishes) and fed back to the matching `*_done` method, which
//!    may return the next `Call`.
//! 3. After every change of the editor state (drafts, tabs, revisions, the disk version)
//!    call [`editor::EditorRecovery::observe`]; when the clock passes
//!    [`editor::EditorRecovery::deadline`], call [`editor::EditorRecovery::flush`].
//! 4. A `Step::Write` is executed with [`storage::DraftStorage::write_plan`]; its outcome goes
//!    to [`coordinator::DraftRecovery::written`]. Before a document operation (save, close,
//!    release) take [`coordinator::DraftRecovery::capture`]; after it, call
//!    [`coordinator::DraftRecovery::retire`] with the documents it resolved.
use geppio_i18n::Msg;

use super::registry::DocumentId;

pub mod codec;
pub mod controls;
pub mod coordinator;
pub mod editor;
pub mod storage;

pub use codec::{
    DraftGeneration, FILE_LIMIT, GenerationError, HEADER_LIMIT, Invalid, RECOVERY_FILE,
    StoredDraft, decode_generation, document_token, encode_generation,
};

/// One recoverable copy as the popover lists it (`RecoveryChoice`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryChoice {
    pub key: String,
    pub name: String,
    pub bom: bool,
}

/// What the coordinator reports (`RecoveryStatus`). An empty `epoch` is the
/// refusal ([`coordinator::expired`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryStatus {
    pub epoch: String,
    pub enabled: bool,
    pub choices: Vec<RecoveryChoice>,
    pub error: Option<Msg>,
    /// Set only when a snapshot went stale: the drafts whose document or revision is gone.
    pub stale_ids: Option<Vec<DocumentId>>,
}

/// A draft as the editor submits it (`DocumentDraft`): the document, the revision of the
/// disk state it was edited against, and the exact text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub id: DocumentId,
    pub revision: u64,
    pub text: String,
}

/// A recovery operation lost its authority (`RecoveryStale`): another epoch, a newer
/// sequence, or a document or revision that changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stale;

/// The coordinator's refusals.
pub const DISK_ERROR: Msg = Msg::DraftsDiskError;
pub const QUOTA_ERROR: Msg = Msg::DraftsQuotaError;
/// The refusal of an expired or invalid request.
pub const EXPIRED: Msg = Msg::DraftsExpired;
/// A copy's name when the document's name is not a valid file name: the host renders it
/// and hands it to [`coordinator::DraftRecovery::new`], since the name is stored with the
/// copy.
pub const FALLBACK_NAME: Msg = Msg::DraftsFallbackName;
/// The editor side's messages.
pub const LOST: Msg = Msg::DraftsLost;
pub const RESTORE_FAILED: Msg = Msg::DraftsRestoreFailed;
/// The editor feedback after a restoration.
pub const RESTORED: Msg = Msg::DraftsRestored;
