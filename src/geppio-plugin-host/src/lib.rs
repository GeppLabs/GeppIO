//! The plugin host: the one door between plugin code and GeppIO (`docs/architecture/plugins.md`).
//! It enforces the plugin contract (`geppio-plugin-api`): who is calling, what was declared,
//! what the person granted and what the hosting app allows, before anything reaches a host
//! service or another plugin.
//!
//! - [`identity`]: an installation, the identity grants and modes bind to.
//! - [`grant`]: the grants the person gives, their lifetimes and expiry, advanced modes, and
//!   what an update, a load or an uninstall does to them ([`GrantStore`]).
//! - [`authority`]: effective authority as one pure function ([`authority::decide`]):
//!   declarations ∩ grants ∩ advanced mode ∩ workspace trust ∩ the hosting app's policy, in
//!   the order the contract fixes, with the scope it allows; [`authority::authorize`] decides
//!   and spends the grant used in one step.
//! - [`activity`]: each installation's activity log, two bounded rings (host changes and
//!   decisions) with no contents.
//! - [`broker`]: the one door: [`Broker::dispatch`](broker::Broker::dispatch) reads what an
//!   instance sends with its own channel and acts on it only through the authorization; calls
//!   between plugins with host-computed chains, events, revocation, and the host's API.
//! - [`grants_file`]: the stored grants, `plugin-grants.json` in the data folder, read
//!   strictly and written through the writer and the atomic file ([`GrantsFile`]).
//! - [`time`]: moments as the caller's injected clock gives them.
//!
//! Model code: no clock, no randomness and no disk of its own; the data folder and its writer
//! come from the caller (`geppio-fs`), on any disk. Nothing here runs plugin code.

#![forbid(unsafe_code)]

pub mod activity;
pub mod authority;
pub mod broker;
mod error;
pub mod grant;
pub mod grants_file;
pub mod identity;
mod service;
pub mod time;

pub use error::{HostError, Invalid};
pub use grant::{GrantStore, Lifetime, Subject};
pub use grants_file::GrantsFile;
pub use identity::{Installation, InstallationId};
pub use service::LogRecord;
pub use time::Time;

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
        assert_eq!(geppio_fs::limits::PLUGIN_BUNDLE, limits::BUNDLE_BYTES);
    }
}
