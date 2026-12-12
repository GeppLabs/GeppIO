//! The time one Git operation spends in each of its phases, the Git programs it starts and
//! what its private copy takes: numbers only, never a path. The test builds keep them for the
//! test-only state ([`crate::git_trace`]); any other build keeps nothing, and each call
//! does nothing.
//!
//! A mark gives the time since the previous mark (or the start) to a phase, so the phases of
//! one operation add up to its whole time; a phase marked several times adds up.

/// A phase of a status operation (`git_fs`'s `body`), in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The layout checks and the metadata witness, before the copy.
    Witness,
    /// The private folder and the copy of the small metadata: `HEAD`, the index, the
    /// references, the rules and the configuration.
    Copy,
    /// The copy of the object store.
    Objects,
    /// The setup runs: the version, the configuration listing, the index listing and the
    /// reads of `HEAD`.
    Setup,
    /// The working tree's walk, less its ignore checks.
    Walk,
    /// The ignore checks, one Git run per level of the walk.
    Ignore,
    /// The status run.
    Status,
    /// Reading the status run's output.
    Parse,
    /// The working tree's witnesses checked around the status, each change's action witness
    /// and the metadata witness once more.
    Verify,
    /// On a failure, the phase that stopped the operation, up to where it stopped (its
    /// reason names it); after a success, the reply's last steps.
    Unfinished,
    /// The private folder removed, and the grant checked once more.
    Cleanup,
}

impl Phase {
    /// The copy phase of the metadata entry `name`: the object store, or the small metadata.
    pub fn copy_of(name: &str) -> Self {
        if name == "objects" {
            Self::Objects
        } else {
            Self::Copy
        }
    }
}

#[cfg(any(test, feature = "automation"))]
impl Phase {
    /// Every phase, in order.
    pub const ALL: [Phase; 11] = [
        Self::Witness,
        Self::Copy,
        Self::Objects,
        Self::Setup,
        Self::Walk,
        Self::Ignore,
        Self::Status,
        Self::Parse,
        Self::Verify,
        Self::Unfinished,
        Self::Cleanup,
    ];

    /// Its name in the test-only state.
    pub fn key(self) -> &'static str {
        match self {
            Self::Witness => "witness",
            Self::Copy => "copy",
            Self::Objects => "objects",
            Self::Setup => "setup",
            Self::Walk => "walk",
            Self::Ignore => "ignore",
            Self::Status => "status",
            Self::Parse => "parse",
            Self::Verify => "verify",
            Self::Unfinished => "unfinished",
            Self::Cleanup => "cleanup",
        }
    }
}

/// What one operation spent: microseconds per [`Phase`], the Git programs it started, and
/// the files and bytes its private copy took (`HEAD`, the index, the references and the
/// objects). Empty outside the test builds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Phases {
    #[cfg(any(test, feature = "automation"))]
    pub us: [u64; 11],
    #[cfg(any(test, feature = "automation"))]
    pub programs: u32,
    #[cfg(any(test, feature = "automation"))]
    pub files: u64,
    #[cfg(any(test, feature = "automation"))]
    pub bytes: u64,
}

#[cfg(any(test, feature = "automation"))]
impl Phases {
    /// The microseconds of `phase`.
    pub fn of(&self, phase: Phase) -> u64 {
        self.us[phase as usize]
    }
}

/// Collects [`Phases`] while one operation runs. Every call takes `&self` and costs a reading
/// of the clock at most.
#[derive(Debug)]
pub struct Timing {
    #[cfg(any(test, feature = "automation"))]
    last: std::cell::Cell<std::time::Instant>,
    #[cfg(any(test, feature = "automation"))]
    record: std::cell::Cell<Phases>,
}

impl Timing {
    /// Starts the clock of an operation.
    pub fn start() -> Self {
        Self {
            #[cfg(any(test, feature = "automation"))]
            last: std::cell::Cell::new(std::time::Instant::now()),
            #[cfg(any(test, feature = "automation"))]
            record: std::cell::Cell::default(),
        }
    }

    /// The time since the previous mark, or the start, goes to `phase`.
    pub fn mark(&self, phase: Phase) {
        #[cfg(any(test, feature = "automation"))]
        self.mark_at(phase, std::time::Instant::now());
        #[cfg(not(any(test, feature = "automation")))]
        let _ = phase;
    }

    /// The time from the previous mark to `now` goes to `phase`.
    #[cfg(any(test, feature = "automation"))]
    fn mark_at(&self, phase: Phase, now: std::time::Instant) {
        let took = now.saturating_duration_since(self.last.replace(now));
        let mut record = self.record.get();
        let us = &mut record.us[phase as usize];
        *us = us.saturating_add(u64::try_from(took.as_micros()).unwrap_or(u64::MAX));
        self.record.set(record);
    }

    /// One more Git program started.
    pub fn ran(&self) {
        #[cfg(any(test, feature = "automation"))]
        {
            let mut record = self.record.get();
            record.programs = record.programs.saturating_add(1);
            self.record.set(record);
        }
    }

    /// One more file of `bytes` copied into the private folder.
    pub fn copied(&self, bytes: u64) {
        #[cfg(any(test, feature = "automation"))]
        {
            let mut record = self.record.get();
            record.files = record.files.saturating_add(1);
            record.bytes = record.bytes.saturating_add(bytes);
            self.record.set(record);
        }
        #[cfg(not(any(test, feature = "automation")))]
        let _ = bytes;
    }

    /// What the operation spent so far.
    #[cfg(any(test, feature = "automation"))]
    pub fn record(&self) -> Phases {
        self.record.get()
    }

    /// What the operation spent so far: nothing is kept outside the test builds.
    #[cfg(not(any(test, feature = "automation")))]
    pub fn record(&self) -> Phases {
        Phases::default()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn marks_add_up_per_phase_and_count_programs_and_copies() {
        let start = Instant::now();
        let timing = Timing {
            last: Cell::new(start),
            record: Cell::default(),
        };
        let at = |ms: u64| start + Duration::from_millis(ms);
        timing.mark_at(Phase::Witness, at(3));
        timing.ran();
        timing.ran();
        timing.copied(10);
        timing.copied(32);
        timing.mark_at(Phase::Walk, at(5));
        timing.mark_at(Phase::Ignore, at(6));
        timing.mark_at(Phase::Walk, at(10));
        // A clock read out of order gives nothing rather than a wrong time.
        timing.mark_at(Phase::Status, at(9));
        let record = timing.record();
        assert_eq!((record.programs, record.files, record.bytes), (2, 2, 42));
        assert_eq!(record.of(Phase::Witness), 3_000);
        assert_eq!(record.of(Phase::Walk), 2_000 + 4_000);
        assert_eq!(record.of(Phase::Ignore), 1_000);
        assert_eq!(record.of(Phase::Status), 0);
        assert_eq!(Phase::copy_of("objects"), Phase::Objects);
        assert_eq!(Phase::copy_of("refs"), Phase::Copy);
        let mut keys: Vec<&str> = Phase::ALL.iter().map(|p| p.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), Phase::ALL.len(), "every phase has its own key");
        for (index, phase) in Phase::ALL.iter().enumerate() {
            assert_eq!(*phase as usize, index, "{phase:?} sits at its index");
        }
    }
}
