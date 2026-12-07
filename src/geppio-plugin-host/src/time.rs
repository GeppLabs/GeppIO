//! Time as the host counts it: milliseconds since the Unix epoch, given by the caller from a
//! clock it injects. Nothing in this crate reads a clock; every function that depends on time
//! takes the moment as a parameter, so tests drive it by hand.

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

/// A moment: milliseconds since 1970-01-01 UTC, at most [`MAX_MILLIS`]. Arithmetic saturates:
/// a clock set back gives no negative span, a clock set far ahead no overflow.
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
    }
}
