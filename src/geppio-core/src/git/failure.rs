//! The refusal kinds of the Git pilot and their fixed, path-free messages. A message never
//! carries a file name, a configuration value, a native path or Git's own output.

use geppio_i18n::Msg;

use crate::explorer::ExplorerError;

/// `GitError`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GitError {
    Invalid,
    Stale,
    Busy,
    Unsupported,
    Limit,
    Unavailable,
    Missing,
    NotRepository,
    Version,
    Timeout,
    Uncertain,
}

impl GitError {
    /// The stable code (`'not-repository'`, ...), for traces.
    pub fn code(self) -> &'static str {
        match self {
            GitError::Invalid => "invalid",
            GitError::Stale => "stale",
            GitError::Busy => "busy",
            GitError::Unsupported => "unsupported",
            GitError::Limit => "limit",
            GitError::Unavailable => "unavailable",
            GitError::Missing => "missing",
            GitError::NotRepository => "not-repository",
            GitError::Version => "version",
            GitError::Timeout => "timeout",
            GitError::Uncertain => "uncertain",
        }
    }

    /// Whether a project that was changing explains it: something went, or was another, between
    /// two looks. The same question can succeed right after.
    pub fn is_passing(self) -> bool {
        matches!(self, GitError::Stale | GitError::Unavailable)
    }

    /// `messages[kind]`.
    pub fn message(self) -> Msg {
        match self {
            GitError::NotRepository => Msg::GitErrorNotRepository,
            GitError::Version => Msg::GitErrorVersion,
            GitError::Uncertain => Msg::GitErrorUncertain,
            GitError::Invalid => Msg::GitErrorInvalid,
            GitError::Stale => Msg::GitErrorStale,
            GitError::Busy => Msg::GitErrorBusy,
            GitError::Unsupported => Msg::GitErrorUnsupported,
            GitError::Limit => Msg::GitErrorLimit,
            GitError::Unavailable => Msg::GitErrorUnavailable,
            GitError::Missing => Msg::GitErrorMissing,
            GitError::Timeout => Msg::GitErrorTimeout,
        }
    }
}

impl From<ExplorerError> for GitError {
    /// An Explorer failure keeps its kind and shows the Git message of that kind. Git never
    /// lists through the page hook, so it never meets a stopped listing; one would read as a
    /// folder that could not be read.
    fn from(error: ExplorerError) -> Self {
        match error {
            ExplorerError::Invalid => GitError::Invalid,
            ExplorerError::Stale => GitError::Stale,
            ExplorerError::Busy => GitError::Busy,
            ExplorerError::Unsupported => GitError::Unsupported,
            ExplorerError::Limit | ExplorerError::Size | ExplorerError::Depth => GitError::Limit,
            ExplorerError::Unavailable | ExplorerError::Canceled => GitError::Unavailable,
        }
    }
}

/// `GitFailureReason`: host-only categories; some have their own public message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GitReason {
    Layout,
    Metadata,
    Configuration,
    Index,
    WorktreeRedirect,
    WorktreeSpecial,
    WorktreeRules,
    WorktreeBudget,
    HistoryMode,
    HistoryBinary,
    HistoryBlobSize,
}

impl GitReason {
    /// `reasons[reason]`; `None` falls back to the kind's message.
    pub fn message(self) -> Option<Msg> {
        Some(match self {
            GitReason::HistoryMode => Msg::GitReasonHistoryMode,
            GitReason::HistoryBinary => Msg::GitReasonHistoryBinary,
            GitReason::HistoryBlobSize => Msg::GitReasonHistoryBlobSize,
            GitReason::Layout => Msg::GitReasonLayout,
            GitReason::Metadata => Msg::GitReasonMetadata,
            GitReason::Configuration => Msg::GitReasonConfiguration,
            GitReason::Index => Msg::GitReasonIndex,
            GitReason::WorktreeRedirect => Msg::GitReasonWorktreeRedirect,
            GitReason::WorktreeSpecial => Msg::GitReasonWorktreeSpecial,
            GitReason::WorktreeRules => Msg::GitReasonWorktreeRules,
            GitReason::WorktreeBudget => return None,
        })
    }
}

/// `GitFailure`: a kind and an optional host-only reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GitFailure {
    pub kind: GitError,
    pub reason: Option<GitReason>,
}

impl GitFailure {
    pub const fn new(kind: GitError) -> Self {
        Self { kind, reason: None }
    }
    pub const fn with(kind: GitError, reason: GitReason) -> Self {
        Self {
            kind,
            reason: Some(reason),
        }
    }
    pub const fn unsupported() -> Self {
        Self::new(GitError::Unsupported)
    }
    pub const fn limit() -> Self {
        Self::new(GitError::Limit)
    }
    pub const fn stale() -> Self {
        Self::new(GitError::Stale)
    }

    /// `self`, with `reason` when it is a refusal (`Unsupported`) without one.
    pub fn or_reason(self, reason: GitReason) -> Self {
        if self.kind == GitError::Unsupported && self.reason.is_none() {
            Self::with(GitError::Unsupported, reason)
        } else {
            self
        }
    }

    /// The public message: the reason's own message, else the kind's.
    pub fn message(self) -> Msg {
        self.reason
            .and_then(GitReason::message)
            .unwrap_or_else(|| self.kind.message())
    }
}

impl From<GitError> for GitFailure {
    fn from(kind: GitError) -> Self {
        Self::new(kind)
    }
}

impl From<ExplorerError> for GitFailure {
    fn from(error: ExplorerError) -> Self {
        Self::new(error.into())
    }
}

#[cfg(test)]
mod tests {
    use geppio_i18n::{Locale, text};

    use super::*;

    #[test]
    fn reasons_override_only_where_a_message_is_defined() {
        let failure = GitFailure::with(GitError::Unsupported, GitReason::Configuration);
        let pt = text(Locale::PtBr, failure.message());
        assert!(pt.starts_with("Configuração Git não suportada"));
        let budget = GitFailure::with(GitError::Limit, GitReason::WorktreeBudget);
        assert_eq!(budget.message(), GitError::Limit.message());
        // Only a refusal without a reason takes one.
        let index = GitFailure::with(GitError::Unsupported, GitReason::Index);
        assert_eq!(GitFailure::unsupported().or_reason(GitReason::Index), index);
        assert_eq!(index.or_reason(GitReason::Metadata), index);
        assert_eq!(budget.or_reason(GitReason::Index), budget);
        assert_eq!(
            GitFailure::stale().or_reason(GitReason::Index),
            GitFailure::stale()
        );
        assert_eq!(
            GitFailure::from(ExplorerError::Stale).message(),
            GitError::Stale.message()
        );
        // A stopped listing, which Git never meets, reads as a folder not read.
        assert_eq!(
            GitError::from(ExplorerError::Canceled),
            GitError::Unavailable
        );
        // The Explorer's ceiling and depth, which Git's inspections never meet either, read as
        // Git's own limit.
        assert_eq!(GitError::from(ExplorerError::Limit), GitError::Limit);
        assert_eq!(GitError::from(ExplorerError::Depth), GitError::Limit);
        assert_eq!(GitError::from(ExplorerError::Size), GitError::Limit);
        for kind in [
            GitError::Invalid,
            GitError::Stale,
            GitError::Busy,
            GitError::Unsupported,
            GitError::Limit,
            GitError::Unavailable,
            GitError::Missing,
            GitError::NotRepository,
            GitError::Version,
            GitError::Timeout,
            GitError::Uncertain,
        ] {
            // Path-free: no drive letter, separator or placeholder, in either language.
            for locale in [Locale::PtBr, Locale::En] {
                let message = text(locale, kind.message());
                assert!(
                    !message.contains(":\\") && !message.contains("{0}"),
                    "{message}"
                );
            }
        }
    }
}
