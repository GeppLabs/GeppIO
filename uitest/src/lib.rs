//! The runner of GeppIO's application cases: each case drives the automation build of the
//! application (`target/uitest/geppio.exe`) through its automation channel, by element id,
//! and records semantic snapshots that are compared with the tracked baselines.
//!
//! - [`launch`]: what a case's application starts with (theme, scale, language, project,
//!   arguments) and starting it on disposable folders.
//! - [`session`]: one application instance with a disposable profile, and the calls a case
//!   makes (`click`, `press`, `type_text`, `wait_for`, `wait_idle`, `tree`, `state`,
//!   `snapshot`, `restart`).
//! - [`snapshot`]: the semantic snapshot (elements and selected state), its stable text and
//!   the comparison with a baseline.
//! - [`cases`]: the cases and the launches each runs under.
//! - [`run`]: `run` and `bless` over a set of cases.
//! - [`measuring`]: the session's measuring commands (`measure`, `wheel`, `drag`, `stats`).
//! - [`perf`]: the timed scenarios of the performance budgets, on the optimised test build
//!   (`target/perf/geppio.exe`).
//!
//! `docs/development/testing.md`, sections "Application cases" and "Timed runs", describes
//! how to use it.
pub mod cases;
pub mod launch;
pub mod measuring;
pub mod paths;
pub mod perf;
pub mod profile;
pub mod run;
pub mod session;
pub mod snapshot;

/// Why a case or a command failed, as a readable message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure(pub String);

impl Failure {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Failure {}
