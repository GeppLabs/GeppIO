//! A plugin's own log: the lines it sent, per installation, in a ring of [`LINES`]. A line is
//! the plugin's text, never the host's: it is kept as written for structured storage
//! ([`LogRecord::raw`]) and shown to a person only escaped ([`LogRecord::escaped`]).

use std::collections::{BTreeMap, VecDeque};

use geppio_plugin_api::protocol::{LogLevel, ReplyError};
use geppio_plugin_api::{Capability, PluginText};

use super::caller_of;
use crate::authority::Permit;
use crate::identity::Installation;
use crate::time::Time;

/// The most lines one installation's log keeps; an older one is dropped.
pub const LINES: usize = 256;

/// One line of a plugin's log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogRecord {
    at: Time,
    level: LogLevel,
    text: PluginText,
}

impl LogRecord {
    /// When the host received it.
    pub fn at(&self) -> Time {
        self.at
    }

    /// Its level.
    pub fn level(&self) -> LogLevel {
        self.level
    }

    /// The line as the plugin wrote it, for structured storage; never shown as it is.
    pub fn raw(&self) -> &str {
        self.text.raw()
    }

    /// The line for a person to read, escaped ([`PluginText::escaped`]).
    pub fn escaped(&self) -> String {
        self.text.escaped()
    }
}

/// Every installation's log.
#[derive(Debug, Default)]
pub(crate) struct Logs {
    lines: BTreeMap<Installation, VecDeque<LogRecord>>,
}

impl Logs {
    /// Appends a line to the permit's installation's log.
    pub(crate) fn append(
        &mut self,
        permit: Permit,
        level: LogLevel,
        text: PluginText,
        now: Time,
    ) -> Result<(), ReplyError> {
        let installation = caller_of(&permit, Capability::Log)?;
        let lines = self.lines.entry(installation).or_default();
        if lines.len() >= LINES {
            lines.pop_front();
        }
        lines.push_back(LogRecord {
            at: now,
            level,
            text,
        });
        Ok(())
    }

    /// `installation`'s lines, the oldest first.
    pub(crate) fn of(&self, installation: &Installation) -> impl Iterator<Item = &LogRecord> {
        self.lines.get(installation).into_iter().flatten()
    }

    /// Forgets `installation`'s log: its plugin's identity changed.
    pub(crate) fn forget(&mut self, installation: &Installation) {
        self.lines.remove(installation);
    }
}
