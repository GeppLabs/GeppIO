//! The host's services a plugin reaches through the broker: its own data ([`Storage`]), its
//! log ([`Logs`]) and its timers ([`Timers`]). Calls and events between plugins are the
//! broker's own (`broker::calls`, `broker::events`).
//!
//! This module is private to the crate, and every operation with an effect takes a
//! [`Permit`] by value: the value only [`authorize`](crate::authority::authorize) makes, for
//! one request of one instance. The installation a service acts for is the permit's caller,
//! never a parameter, so a service cannot be pointed at another plugin's data; a permit for
//! another need is refused. Nothing outside the crate can name a service:
//!
//! ```compile_fail
//! use geppio_plugin_host::service::Storage;
//! ```

mod log;
mod storage;
mod timers;

use geppio_plugin_api::Capability;
use geppio_plugin_api::protocol::{DenyReason, ReplyError};

pub use log::LogRecord;
pub(crate) use log::Logs;
pub(crate) use storage::Storage;
pub use storage::{DataFault, DataStore, MemoryStore, StoreError, StoreProblem, Usage};
pub(crate) use timers::{Timers, Wait};

use crate::authority::{Need, Permit};
use crate::identity::Installation;

/// The installation `permit` was given for, when it is for `capability`; otherwise the
/// permit was made for another request and is refused. Data is kept by the whole
/// installation (publisher, plugin id and installation id), so an installation id given to
/// another plugin reaches nothing of the first.
pub(crate) fn caller_of(
    permit: &Permit,
    capability: Capability,
) -> Result<Installation, ReplyError> {
    match permit.need() {
        Need::Capability { capability: c, .. } if *c == capability => Ok(permit.caller().clone()),
        _ => Err(ReplyError::Denied(DenyReason::NotDeclared)),
    }
}
