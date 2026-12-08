//! Time as the host counts it, on two clocks the caller injects ([`Clock`]); nothing in this
//! crate reads a clock of the system:
//!
//! - **monotonic** ([`Monotonic`]): milliseconds since an origin of the clock's own, never
//!   going back and unmoved by changes to the time of day. Everything the host schedules counts
//!   on it: rates, deadlines, timers, idle suspension, the time share, the start deadline,
//!   failures within their span, the retries of a save, the bound of a pump;
//! - **wall** ([`Time`]): milliseconds since the Unix epoch, which the person or the system may
//!   set forward or back. Only the expiry of grants and the times shown to the person count on
//!   it, and the time of day a plugin sees.
//!
//! [`Now`] is one reading of both. The model's functions take it as a parameter, so tests
//! drive both clocks by hand; only [`PluginHost`](crate::PluginHost) reads the injected clock.

use core::fmt;

/// The largest moment: 2^53 - 1 ms, so a stored time is an integer every JSON reader reads
/// exactly.
pub const MAX_MILLIS: u64 = (1 << 53) - 1;
/// One second, in ms.
pub const SECOND: u64 = 1_000;
/// One minute, in ms.
pub const MINUTE: u64 = 60 * SECOND;
/// One day, in ms.
pub const DAY: u64 = 24 * 60 * MINUTE;

/// A moment on the wall clock: milliseconds since 1970-01-01 UTC, at most [`MAX_MILLIS`].
/// Arithmetic saturates: a clock set back gives no negative span, a clock set far ahead no
/// overflow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Time(u64);

impl Time {
    /// The epoch.
    pub const EPOCH: Time = Time(0);

    /// The moment `millis` ms after the epoch, at most [`MAX_MILLIS`].
    pub fn from_millis(millis: u64) -> Time {
        Time(millis.min(MAX_MILLIS))
    }

    /// Milliseconds since the epoch.
    pub fn millis(self) -> u64 {
        self.0
    }

    /// How many ms passed from `earlier` to `self`; 0 when `earlier` is later.
    pub fn since(self, earlier: Time) -> u64 {
        self.0.saturating_sub(earlier.0)
    }

    /// The moment `millis` ms later, at most [`MAX_MILLIS`].
    pub fn after(self, millis: u64) -> Time {
        Time::from_millis(self.0.saturating_add(millis))
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ms", self.0)
    }
}

/// A moment on the monotonic clock: milliseconds since the clock's origin. Arithmetic
/// saturates. Never stored: it means nothing outside the run of the host that read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Monotonic(u64);

impl Monotonic {
    /// The clock's origin.
    pub const ORIGIN: Monotonic = Monotonic(0);

    /// The moment `millis` ms after the origin.
    pub fn from_millis(millis: u64) -> Monotonic {
        Monotonic(millis)
    }

    /// Milliseconds since the origin.
    pub fn millis(self) -> u64 {
        self.0
    }

    /// How many ms passed from `earlier` to `self`; 0 when `earlier` is later.
    pub fn since(self, earlier: Monotonic) -> u64 {
        self.0.saturating_sub(earlier.0)
    }

    /// The moment `millis` ms later.
    pub fn after(self, millis: u64) -> Monotonic {
        Monotonic(self.0.saturating_add(millis))
    }
}

impl fmt::Display for Monotonic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ms", self.0)
    }
}

/// One reading of both clocks (see the module documentation).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Now {
    /// What the host schedules by.
    pub monotonic: Monotonic,
    /// What grants expire by, and the time of day.
    pub wall: Time,
}

impl Now {
    /// Both clocks `millis` ms later, as they move when nobody sets the time of day.
    pub fn after(self, millis: u64) -> Now {
        Now {
            monotonic: self.monotonic.after(millis),
            wall: self.wall.after(millis),
        }
    }
}

/// The clocks the code that embeds the host injects into [`PluginHost`](crate::PluginHost),
/// which reads them on the thread it runs on.
pub trait Clock {
    /// Microseconds on the monotonic clock since its origin. The host never lets a reading
    /// go back: one earlier than the last counts as the last.
    fn monotonic_us(&self) -> u64;

    /// Milliseconds since the Unix epoch on the wall clock.
    fn wall_ms(&self) -> u64;

    /// The processor time the calling thread has used so far, in microseconds; `None` when
    /// it cannot be read. The host compares two readings around a turn to tell a turn that
    /// computed from one that waited for the processor.
    fn thread_us(&self) -> Option<u64>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_saturates() {
        let t = Time::from_millis(10);
        assert_eq!(
            t.since(Time::from_millis(30)),
            0,
            "a clock set back gives no span"
        );
        assert_eq!(Time::from_millis(u64::MAX).millis(), MAX_MILLIS);
        assert_eq!(Time::from_millis(MAX_MILLIS).after(5).millis(), MAX_MILLIS);
        assert_eq!(t.after(DAY).since(t), DAY);
        let m = Monotonic::from_millis(10);
        assert_eq!(m.since(Monotonic::from_millis(30)), 0);
        assert_eq!(Monotonic::from_millis(u64::MAX).after(1).millis(), u64::MAX);
        let now = Now {
            monotonic: m,
            wall: t,
        }
        .after(5);
        assert_eq!((now.monotonic.millis(), now.wall.millis()), (15, 15));
    }
}
