//! The pure model of the first-party Git support. The host (`src/geppio/src/git_*.rs`) runs the
//! fixed, isolated `git.exe` and hands every byte it reads back to these parsers.
//!
//! - [`limits`]: the bounds of an operation and of the history.
//! - [`failure`]: refusal kinds, host-only reasons and their path-free messages.
//! - [`format`]: the repository's object format, SHA-1 or SHA-256: name lengths, the digest,
//!   the empty blob and tree, and what each name in the object folder is.
//! - [`config`]: the repository's configuration checked as data, and the private
//!   configuration rebuilt from it with the object format and the ref storage.
//! - [`version`]: the versions of Git that may run.
//! - [`status`]: Git's status with the branch and the commit, relative names, strict text, the
//!   snapshot model and which of its changes are listed.
//! - [`snapshot`]: a snapshot with what the views show of it, made once and shared.
//! - [`owed`], [`names`] and [`merge`]: a status asked about some files alone: what is owed
//!   to Git, whether the index knows a file by the disk's name for it, which also decides
//!   whether an action is offered, and the answer put in the place of the files' last rows.
//! - [`left_out`]: which changes on the disk can change a status, and which folders Git ignores.
//! - [`listing`]: `ls-files --stage` and `ls-tree` rows, the order of an index's entries, a
//!   printed object name, the branch and the object Git prints for `HEAD`, `packed-refs` rows
//!   and the tables `reftable/tables.list` names.
//! - [`index_entries`]: the entries of an index of either format, read without Git, and the
//!   index written from them, which is the one Git reads.
//! - [`index`]: the ordinary index the write gate accepts.
//! - [`patch`]: the one-file patch the index write applies.
//! - [`history`]: `cat-file` batches, commits, raw tree comparisons, dates and the retained
//!   history snapshot.
//! - [`labels`]: list labels and groups, Explorer badges, the Explorer's Git line and the
//!   context bar chips.
//! - [`diff`]: the two-column line and character comparison ([`similar`]).
//! - [`sha`]: SHA-1 and SHA-256, the digests of the two object formats (their object names
//!   and index checksums); SHA-256 also for the witnesses.

pub mod config;
pub mod diff;
pub mod failure;
pub mod format;
pub mod history;
pub mod index;
pub mod index_entries;
pub mod labels;
pub mod left_out;
pub mod limits;
pub mod listing;
pub mod merge;
pub mod names;
pub mod owed;
pub mod patch;
pub mod sha;
pub mod snapshot;
pub mod status;
pub mod version;

pub use failure::{GitError, GitFailure, GitReason};
pub use snapshot::GitSnapshot;
pub use status::{GitChange, GitComparison, GitStatus};

use geppio_i18n::Msg;

/// The widget type of the Git changes view.
pub const WIDGET_TYPE: &str = "host:git-changes";
/// The shared view's title (`GIT_SHARED_VIEW.title`): the Git changes widget's title.
pub const TITLE: Msg = Msg::WidgetsGitChanges;
/// The action that opens the Git window (`OPEN_GIT_WINDOW`).
pub const OPEN_WINDOW: Msg = Msg::GitOpenWindow;
/// The floating window's size in CSS px (`GIT_SHARED_VIEW.floatingSize`).
pub const FLOATING_SIZE: (f64, f64) = (460.0, 390.0);
