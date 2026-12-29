//! The plugins' thread as the application starts it (`docs/architecture/plugins.md`, "Time and the
//! plugins' thread"): over the plugins the application has, with the engine that runs them, and
//! with what the application lets a plugin do. Only this file of the application names the engine,
//! the policy and what that thread starts with (`Start`), so there is one place where plugins get
//! to run and one where they are allowed anything (`cargo run -p xtask -- check policy`).
//!
//! The engine is made on that thread, once a plugin that is enabled is to run. Without one nothing
//! is done: no thread, nothing read, and the engine's module stays packed in the executable.

use std::collections::BTreeMap;
use std::sync::Arc;

use geppio_app_core::plugins::{
    Installed, Known, Plugins, RuntimeProblem, Start, StartProblem, THREAD_NAME,
};
use geppio_fs::{Disk, Profile, Writer};
use geppio_plugin_api::{DataPath, Locale};
use geppio_plugin_engine::{
    Engine, EngineError, EngineRuntime, SystemClock, TICKER_THREAD, host_thread,
};
use geppio_plugin_host::authority::Policy;
use geppio_plugin_host::{Clock, InstallationId};

/// The threads whose panic ends the plugins and not the application: their own, and the one that
/// makes their deadlines come.
pub(crate) const THREADS: [&str; 2] = [THREAD_NAME, TICKER_THREAD];

/// What the panic hook does before all else ([`crate::crash::install`]): when the thread that makes
/// the deadlines come has failed, the code that runs is stopped before a report is written.
pub(crate) fn on_panic() {
    geppio_plugin_engine::on_panic();
}

/// The data files of a plugin, by their paths in its folder: its text tables and its view files.
pub type DataFiles = Arc<BTreeMap<DataPath, Vec<u8>>>;

/// The plugins the application has, by its own record of them. While that record was not read
/// ([`Known::Unread`]) nothing starts, whatever is here, and the files that say what plugins were
/// allowed and which projects were shared with them are left as they are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Had {
    /// Those whose files could be read, the disabled ones with them ([`Start::installed`]).
    pub installed: Vec<Installed>,
    /// Every one that was installed before this start ([`Start::known`]).
    pub known: Known,
    /// The data files of each.
    pub files: BTreeMap<InstallationId, DataFiles>,
    /// They are of the test build, which allows them their widgets.
    #[cfg(feature = "automation")]
    pub(crate) widgets: Option<crate::test_plugins::Allowed>,
}

impl Had {
    /// Whether one of them is to run. Disabled ones alone start nothing.
    pub fn runs(&self) -> bool {
        self.known.all().is_some() && self.installed.iter().any(|one| one.enabled)
    }
}

/// What the application lets plugins do, whatever they were granted: only what every plugin has
/// without a grant. The screens where a person grants something are not there yet, so a grant that
/// the grants file holds was given by nobody here: the start leaves it out, and it is gone from the
/// file. The plugins of the test build may have their widgets besides, which only what that build
/// alone can make says.
pub(crate) fn policy(had: &Had) -> Policy {
    #[cfg(feature = "automation")]
    if let Some(allowed) = &had.widgets {
        return with_widgets(allowed);
    }
    let _ = had;
    Policy::closed()
}

/// What the plugins of the test build may do: what every plugin has, and widgets. It is made by
/// taking away all the rest, whatever comes to be there to be granted.
#[cfg(feature = "automation")]
fn with_widgets(_: &crate::test_plugins::Allowed) -> Policy {
    use geppio_plugin_api::Capability;
    let asked = Capability::ALL.iter().filter(|one| !one.implicit());
    let others = asked.filter(|one| **one != Capability::Widget);
    let policy = Policy::open().without_advanced().without_edges();
    others.fold(policy, |policy, one| policy.denying(*one))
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
    let policy = policy(&had);
    let (installed, known) = match had.known {
        Known::All(known) => (had.installed, known),
        // As new ones they would take out of the file what each was allowed.
        Known::Unread => (Vec::new(), Vec::new()),
    };
    Start {
        policy,
        installed,
        known,
        folder,
        locale,
        shown: true,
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
