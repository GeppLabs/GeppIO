//! What one operation may use: its time, the entries it looks at and the memory of each Git run;
//! and the two times of the index write, which the operation's deadline does not end.
use std::time::Duration;

use geppio_core::git::limits::{MEMORY, NODES, TIMEOUT_MS};
use geppio_core::git::{GitError, GitFailure};

/// The operation's budgets.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub timeout: Duration,
    /// The combined entry budget.
    pub nodes: usize,
    /// Bytes of memory each Git run may commit, the write's included
    /// ([`crate::git_process::Bounds::memory`]).
    pub memory: usize,
}

impl Default for Limits {
    /// [`TIMEOUT_MS`], [`NODES`] and [`MEMORY`].
    fn default() -> Self {
        Self {
            timeout: Duration::from_millis(TIMEOUT_MS),
            nodes: NODES,
            memory: MEMORY,
        }
    }
}

/// The least operation time left for the index write to start: below it the write is
/// refused as a timeout rather than started and cut short.
const WRITE_BUDGET: Duration = Duration::from_secs(5);
/// The index write's own time once started (not the operation's deadline).
pub const WRITE_BOUND: Duration = Duration::from_secs(30);

/// Whether `remaining` lets the index write start ([`WRITE_BUDGET`]).
pub fn write_budget(remaining: Duration) -> Result<(), GitFailure> {
    if remaining < WRITE_BUDGET {
        return Err(GitError::Timeout.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The index write starts only with enough of the operation left.
    #[test]
    fn the_write_needs_a_minimum_budget() {
        assert_eq!(
            write_budget(Duration::from_millis(4_999)),
            Err(GitError::Timeout.into())
        );
        assert_eq!(write_budget(Duration::ZERO), Err(GitError::Timeout.into()));
        assert_eq!(write_budget(WRITE_BUDGET), Ok(()));
        assert!(WRITE_BUDGET < Limits::default().timeout && WRITE_BOUND > WRITE_BUDGET);
    }

    /// What the application runs with.
    #[test]
    fn the_default_limits_are_the_ones_named() {
        let limits = Limits::default();
        assert_eq!(limits.timeout, Duration::from_secs(15));
        assert_eq!(limits.nodes, 20_000);
        assert_eq!(limits.memory, 1024 * 1024 * 1024);
    }
}
