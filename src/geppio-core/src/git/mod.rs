//! The first-party Git pilot's pure model. The host (`crates/geppio/src/git_*.rs`) runs the fixed,
//! isolated `git.exe` and hands every byte it reads back to these parsers.
//!
//! - [`limits`]: `GIT_LIMITS` and `GIT_HISTORY_LIMITS`.
//! - [`failure`]: refusal kinds, host-only reasons and their path-free messages.
//! - [`status`]: porcelain status, relative names, strict text, the snapshot model.
//! - [`index`]: the ordinary index the write gate accepts.
//! - [`history`]: object names, `cat-file` batches, commits, raw tree comparisons, dates and
//!   the retained history snapshot.
//! - [`labels`]: list labels and groups, Explorer badges, the Explorer's Git line and the
//!   context bar chips.
//! - [`diff`]: the two-column line and character comparison ([`similar`]).
//! - [`sha`]: SHA-1 (object names, index checksum) and SHA-256 (witnesses).

pub mod diff;
pub mod failure;
pub mod history;
pub mod index;
pub mod labels;
pub mod limits;
pub mod sha;
pub mod status;

pub use failure::{GitError, GitFailure, GitReason};
pub use status::{GitChange, GitComparison, GitStatus};

/// The widget type of "Alterações Git".
pub const WIDGET_TYPE: &str = "host:git-changes";
/// The shared view's title (`GIT_SHARED_VIEW.title`).
pub const TITLE: &str = "Alterações Git";
/// "Abrir Git em janela" (`OPEN_GIT_WINDOW`).
pub const OPEN_WINDOW: &str = "Abrir Git em janela";
/// The floating window's size in CSS px (`GIT_SHARED_VIEW.floatingSize`).
pub const FLOATING_SIZE: (f64, f64) = (460.0, 390.0);
