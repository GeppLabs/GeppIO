//! A plugin's own log: the lines it sent, per installation, in a ring of [`LINES`], and among
//! them the host's word on a tree or a value of the status item that it refused (`ui.render`,
//! `ui.values`: the place and a fixed name). A line is kept as written for structured storage
//! ([`LogRecord::raw`]) and shown to a person only escaped ([`LogRecord::escaped`]). A plugin can
//! write a line that reads like the host's, so none is ever taken as the host's. Lines are one way
//! and never a request: past their drop limit (a burst of 100, then 20 a second) they are dropped
//! and counted, never a failure.

use std::collections::{BTreeMap, VecDeque};

use geppio_plugin_api::protocol::{LogLevel, ReplyError};
use geppio_plugin_api::{Capability, PluginText};

use super::caller_of;
use crate::authority::Permit;
use crate::broker::rate::Bucket;
use crate::identity::Installation;
use crate::time::{Monotonic, Now, Time};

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
    /// When the host received it, on the wall clock.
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

/// One installation's lines, its drop limit and what it dropped.
#[derive(Debug)]
struct Lines {
    records: VecDeque<LogRecord>,
    limit: Bucket,
    dropped: u64,
    /// The lines ever kept: `records` forgets the oldest.
    kept: u64,
}

/// Every installation's log.
#[derive(Debug, Default)]
pub(crate) struct Logs {
    lines: BTreeMap<Installation, Lines>,
}

impl Logs {
    /// Appends a line to the permit's installation's log.
    pub(crate) fn append(
        &mut self,
        permit: Permit,
        level: LogLevel,
        text: PluginText,
        now: Now,
    ) -> Result<(), ReplyError> {
        let installation = caller_of(&permit, Capability::Log)?;
        let lines = self.lines.entry(installation).or_insert_with(|| Lines {
            records: VecDeque::new(),
            limit: Bucket::logs(now.monotonic),
            dropped: 0,
            kept: 0,
        });
        if !lines.limit.take(now.monotonic) {
            lines.dropped = lines.dropped.saturating_add(1);
            return Ok(());
        }
        if lines.records.len() >= LINES {
            lines.records.pop_front();
        }
        lines.kept = lines.kept.saturating_add(1);
        lines.records.push_back(LogRecord {
            at: now.wall,
            level,
            text,
        });
        Ok(())
    }

    /// Counts `n` lines of `installation` dropped before they reached the host (a turn past
    /// its log lines, `runtime::TURN_LOG_LINES`), as its drop limit counts its own.
    pub(crate) fn dropped_more(&mut self, installation: &Installation, n: u64) {
        if let Some(lines) = self.lines.get_mut(installation) {
            lines.dropped = lines.dropped.saturating_add(n);
            return;
        }
        // No line kept yet: the count waits with an empty log, whose limit starts full.
        self.lines.insert(
            installation.clone(),
            Lines {
                records: VecDeque::new(),
                limit: Bucket::logs(Monotonic::ORIGIN),
                dropped: n,
                kept: 0,
            },
        );
    }

    /// How many of `installation`'s lines its drop limit dropped.
    pub(crate) fn dropped(&self, installation: &Installation) -> u64 {
        self.lines
            .get(installation)
            .map_or(0, |lines| lines.dropped)
    }

    /// How many lines of `installation` were kept or dropped so far: it moves with every one.
    pub(crate) fn count(&self, installation: &Installation) -> u64 {
        self.lines
            .get(installation)
            .map_or(0, |lines| lines.kept.saturating_add(lines.dropped))
    }

    /// `installation`'s lines, the oldest first.
    pub(crate) fn of(&self, installation: &Installation) -> impl Iterator<Item = &LogRecord> {
        self.lines
            .get(installation)
            .into_iter()
            .flat_map(|lines| lines.records.iter())
    }

    /// The line that `installation`'s log ends with.
    pub(crate) fn last(&self, installation: &Installation) -> Option<&LogRecord> {
        self.lines.get(installation)?.records.back()
    }

    /// Forgets `installation`'s log: its plugin's identity changed.
    pub(crate) fn forget(&mut self, installation: &Installation) {
        self.lines.remove(installation);
    }
}
