//! The plugin host: the one door between plugin code and GeppIO (`docs/architecture/plugins.md`).
//! It enforces the plugin contract (`geppio-plugin-api`): who is calling, what was declared,
//! what the person granted and what the hosting app allows, before anything reaches a host
//! service or another plugin.
//!
//! - [`identity`]: an installation, the identity grants and modes bind to.
//! - [`grant`]: the grants the person gives, their lifetimes and expiry, advanced modes, and
//!   what an update, a load or an uninstall does to them ([`GrantStore`]).
//! - [`projects`]: what each installation may see of the projects ([`projects::Views`]), and the
//!   place where the application leaves the latest of it.
//! - [`authority`]: effective authority as one pure function ([`authority::decide`]):
//!   declarations ∩ grants ∩ advanced mode ∩ the projects shared with the plugin, and trusted ∩
//!   the hosting app's policy, in the order the contract fixes, with the scope it allows;
//!   [`authority::authorize`] decides and spends the grant used in one step.
//! - [`activity`]: each installation's activity log, two bounded rings (host changes and
//!   decisions) with no contents.
//! - [`broker`]: the one door: `Broker::dispatch` (private to the crate) reads what an
//!   instance sends with its own channel and acts on it only through the authorization; calls
//!   between plugins with host-computed chains, events, revocation, the lifecycle and budgets
//!   of instances, timers, what plugins draw in their surfaces and what the person does there,
//!   and the host's API.
//! - [`grants_file`]: the stored grants, `plugin-grants.json` in the data folder, read
//!   strictly and written through the writer and the atomic file ([`GrantsFile`]).
//! - [`data_file`]: plugins' own data, one file per installation in the data folder's
//!   `plugin-data` folder, read strictly and written the same way ([`DataFiles`], the store the
//!   application gives the broker).
//! - [`runtime`]: the seam to whatever runs plugin code ([`PluginRuntime`]), and
//!   [`PluginHost`], the broker and a runtime driven together, the only code that moves frames
//!   between them and the only one that runs plugin code, in its bounded pump; with the
//!   `test-support` feature, `testing` holds an in-memory runtime of scripted plugins and a
//!   clock set by hand. [`PluginHost::next_due`] says when the host next has something to do,
//!   and [`Wake`] is what a write that failed calls, or one that ended a failure: with both, the
//!   thread that drives the host sleeps while nothing happens.
//! - [`OwnFiles`]: how the host's own files stand, for the application to tell the person what is
//!   not being kept.
//! - [`time`]: the two clocks the caller injects ([`Clock`]): the monotonic one everything
//!   scheduled counts on, and the wall clock of grant expiry and the time of day.
//!
//! Model code: no clock, no randomness and no disk of its own; the data folder and its writer
//! come from the caller (`geppio-fs`), on any disk, and only [`grants_file`] and [`data_file`]
//! reach them (`cargo run -p xtask -- check policy` holds it). Nothing here runs plugin code.

#![forbid(unsafe_code)]

pub mod activity;
pub mod authority;
pub mod broker;
pub mod data_file;
mod error;
pub mod grant;
pub mod grants_file;
pub mod identity;
mod own_files;
mod plugin_host;
pub mod projects;
pub mod runtime;
mod service;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod time;
mod wake;

pub use broker::Due;
pub use data_file::{DataFiles, DataProblems};
pub use error::{HostError, Invalid};
pub use grant::{GrantStore, Lifetime, Subject};
pub use grants_file::GrantsFile;
pub use identity::{Installation, InstallationId};
pub use own_files::{FileState, OwnFile, OwnFiles};
pub use plugin_host::{Control, PER_ROUND, PUMP_TURNS, PluginHost, Pumped};
pub use projects::{ProjectViews, SeenProject, Views};
pub use runtime::{Bound, Breach, Frames, Launch, PluginRuntime, Turn, TurnEnd};
pub use service::{DataFault, DataStore, LogRecord, MemoryStore, StoreError, StoreProblem, Usage};
pub use time::{Clock, Monotonic, Now, Time};
pub use wake::Wake;

#[cfg(test)]
mod fixtures;

#[cfg(test)]
mod tests {
    /// The data folder's limits for a plugin's files are the contract's, as the first crate
    /// that sees both checks (the plugin API's design, §9.1).
    #[test]
    fn the_file_limits_agree_with_the_contract() {
        use geppio_plugin_api::limits;
        assert_eq!(geppio_fs::limits::PLUGIN_MANIFEST, limits::MANIFEST_BYTES);
        assert_eq!(geppio_fs::limits::PLUGIN_TEXTS, limits::TEXT_TABLE_BYTES);
        assert_eq!(geppio_fs::limits::PLUGIN_VIEW, limits::VIEW_BYTES);
        assert_eq!(geppio_fs::limits::PLUGIN_BUNDLE, limits::BUNDLE_BYTES);
    }
}
