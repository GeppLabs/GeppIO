//! The plugins' thread as the application starts it (`docs/architecture/plugins.md`, "Time and the
//! plugins' thread"): over the plugins the application has, with the engine that runs them, and
//! with what the application lets a plugin do. Only this file of the application names the engine,
//! the policy and what that thread starts with (`Start`), so there is one place where plugins get
//! to run and one where they are allowed anything (`cargo run -p xtask -- check policy`).
//!
//! The engine is made on that thread, once a plugin that is enabled is to run. Without one nothing
//! is done: no thread, nothing read, and the engine's module stays packed in the executable.

use std::sync::Arc;

use geppio_app_core::plugins::{
    Installed, Plugins, RuntimeProblem, Start, StartProblem, THREAD_NAME,
};
use geppio_fs::{Disk, Profile, Writer};
use geppio_plugin_api::Locale;
use geppio_plugin_engine::{
    Engine, EngineError, EngineRuntime, SystemClock, TICKER_THREAD, host_thread,
};
use geppio_plugin_host::authority::{Policy, Trust};
use geppio_plugin_host::{Clock, Installation};

/// The threads whose panic ends the plugins and not the application: their own, and the one that
/// makes their deadlines come.
pub(crate) const THREADS: [&str; 2] = [THREAD_NAME, TICKER_THREAD];

/// What the panic hook does before all else ([`crate::crash::install`]): when the thread that makes
/// the deadlines come has failed, the code that runs is stopped before a report is written.
pub(crate) fn on_panic() {
    geppio_plugin_engine::on_panic();
}

/// The plugins the application has, by its own record of them. When that record cannot be read it
/// has none here: nothing starts then, and the file of their grants is left as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Had {
    /// Those whose files could be read, the disabled ones with them ([`Start::installed`]).
    pub installed: Vec<Installed>,
    /// Every one that was installed before this start ([`Start::known`]).
    pub known: Vec<Installation>,
}

impl Had {
    /// Whether one of them is to run. Disabled ones alone start nothing.
    pub fn runs(&self) -> bool {
        self.installed.iter().any(|one| one.enabled)
    }
}

/// What the application lets plugins do, whatever they were granted: only what every plugin has
/// without a grant. The screens where a person grants something are not there yet, so a grant that
/// the grants file holds was given by nobody here: the start leaves it out, and it is gone from the
/// file.
fn policy() -> Policy {
    Policy::closed()
}

/// Starts the plugins of `had` on a thread of their own, their files in `folder`; nothing when none
/// is to run. Whatever goes wrong after this returned comes in a report of `plugins`.
pub fn start<D: Disk>(
    plugins: &Plugins,
    had: Had,
    folder: (Profile<D>, Writer<D>),
    locale: Locale,
) -> Result<(), StartProblem> {
    run(plugins, start_of(had, Some(folder), locale), Engine::load)
}

/// What the thread starts from.
pub(crate) fn start_of<D: Disk>(
    had: Had,
    folder: Option<(Profile<D>, Writer<D>)>,
    locale: Locale,
) -> Start<D> {
    Start {
        installed: had.installed,
        known: had.known,
        folder,
        policy: policy(),
        // Nothing says yet that a workspace is trusted.
        trust: Trust::NotTrusted,
        locale,
        // No screen shows a plugin yet.
        shown: false,
    }
}

/// Starts the thread over `start`, with the engine that `load` makes there.
pub(crate) fn run<D: Disk>(
    plugins: &Plugins,
    start: Start<D>,
    load: impl FnOnce() -> Result<Engine, EngineError> + Send + 'static,
) -> Result<(), StartProblem> {
    plugins.start(host_thread(), start, || {
        let engine = load().map_err(|problem| RuntimeProblem(problem.to_string()))?;
        let clock: Box<dyn Clock> = Box::new(SystemClock::new());
        Ok((EngineRuntime::new(Arc::new(engine)), clock))
    })
}

#[cfg(test)]
pub(crate) mod tests;
