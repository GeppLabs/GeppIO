//! What one operation may use: its time, the entries it looks at and the memory of each Git run;
//! and the two times of the index write, which the operation's deadline does not end.
use std::time::Duration;

use geppio_core::git::limits::{MEMORY, NODES, STATUS_OUTPUT, TIMEOUT_MS};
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
    /// Bytes of the output of a status. Past them, what is shown of the whole project is what
    /// came before; a write asks on its own, and is refused when its own answer passes them.
    pub output: usize,
}

impl Default for Limits {
    /// [`TIMEOUT_MS`], [`NODES`], [`MEMORY`] and [`STATUS_OUTPUT`]; in a test, [`UNHURRIED`]
    /// for the time.
    fn default() -> Self {
        Self {
            timeout: timeout(cfg!(test)),
            nodes: NODES,
            memory: MEMORY,
            output: STATUS_OUTPUT,
        }
    }
}

/// The time of an operation, and of a fixture's own Git run, in the tests: on a loaded machine
/// the application's own can pass in a test that is not about it. A test about the deadline
/// names its own.
pub const UNHURRIED: Duration = Duration::from_secs(180);

/// The time of an operation, in a test or in the application.
fn timeout(test: bool) -> Duration {
    if test {
        UNHURRIED
    } else {
        Duration::from_millis(TIMEOUT_MS)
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
    use geppio_core::git::limits::{METADATA, TEXT};

    use super::*;
    use crate::i18n::{Locale, TextArg};

    /// What a person reads past a limit names the ones that hold, in each language, and no
    /// other.
    #[test]
    fn the_limit_message_names_the_limits_that_hold() {
        for locale in [Locale::En, Locale::PtBr] {
            let message = geppio_i18n::text(locale, GitError::Limit.message());
            let words = message
                .split([' ', ':'])
                .map(|word| word.trim_end_matches('.'));
            let named = words.filter(|word| word.starts_with(|first: char| first.is_ascii_digit()));
            let limits = [TEXT / 1024, METADATA / (1024 * 1024), NODES];
            let limits = limits.map(|limit| TextArg::grouped(limit).render(locale));
            assert_eq!(named.collect::<Vec<_>>(), limits, "{message}");
            assert!(message.contains(&format!("{} KiB", limits[0])));
            assert!(message.contains(&format!("{} MiB", limits[1])));
        }
    }

    /// The index write starts only with enough of the operation left.
    #[test]
    fn the_write_needs_a_minimum_budget() {
        assert_eq!(
            write_budget(Duration::from_millis(4_999)),
            Err(GitError::Timeout.into())
        );
        assert_eq!(write_budget(Duration::ZERO), Err(GitError::Timeout.into()));
        assert_eq!(write_budget(WRITE_BUDGET), Ok(()));
        assert!(WRITE_BUDGET < timeout(false) && WRITE_BOUND > WRITE_BUDGET);
    }

    /// What the application runs with; only the time differs in a test.
    #[test]
    fn the_default_limits_are_the_ones_named() {
        let limits = Limits::default();
        assert_eq!(timeout(false), Duration::from_secs(15));
        assert_eq!(limits.timeout, UNHURRIED);
        assert_eq!(limits.nodes, 200_000);
        assert_eq!(limits.memory, 1024 * 1024 * 1024);
        assert_eq!(limits.output, 8 * 1024 * 1024);
    }
}
