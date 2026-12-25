//! What a test sets that a feature reads in the place of asking the person or going on at once.
//! The application gives the values: reading the environment stays in its options, and this crate
//! reads none.
use std::path::PathBuf;
use std::time::Duration;

/// The test's values, empty outside a test profile.
#[derive(Clone, Debug, Default)]
pub struct Hooks {
    /// The folder "Abrir pasta" opens without asking (`GEPPIO_TEST_PROJECT`).
    pub project: Option<PathBuf>,
    /// How long each replaced file holds its transaction before its checks (test profiles
    /// only).
    pub replace_hold: Option<Duration>,
}
