//! Buckets that fill with the monotonic clock: the rate budget of an instance's requests
//! (`budget::DEFAULTS.call_burst()`, 120, filling at `calls_per_second()`, 60 per second) and
//! the drop limit of its log lines ([`LOG_BURST`] filling at [`LOG_PER_SECOND`]). Every request
//! takes one, a refused one included, and a request that finds the bucket empty is answered
//! `budgetExceeded`/`rate` before anything else is checked; a log line that finds it empty is
//! dropped and counted, never a failure. Counted in thousandths, so the arithmetic is exact in
//! whole milliseconds; a clock set back fills nothing.

use geppio_plugin_api::budget::DEFAULTS;

use crate::time::{Monotonic, SECOND};

const UNIT: u64 = 1_000;

/// The log lines an instance may send at once.
pub const LOG_BURST: u64 = 100;
/// The log lines an instance may send per second after a burst.
pub const LOG_PER_SECOND: u64 = 20;

/// One bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bucket {
    /// What it holds, in thousandths.
    held: u64,
    /// What it holds at most, in thousandths.
    cap: u64,
    /// How much it fills per millisecond, in thousandths.
    fill: u64,
    /// When it was last filled.
    at: Monotonic,
}

impl Bucket {
    /// A full bucket of `burst`, filling at `per_second`.
    fn full(burst: u64, per_second: u64, now: Monotonic) -> Bucket {
        Bucket {
            held: burst.saturating_mul(UNIT),
            cap: burst.saturating_mul(UNIT),
            // Thousandths per millisecond: the count per second, since UNIT == SECOND.
            fill: per_second.saturating_mul(UNIT) / SECOND,
            at: now,
        }
    }

    /// The rate budget of requests, full at `now`.
    pub(crate) fn requests(now: Monotonic) -> Bucket {
        Bucket::full(DEFAULTS.call_burst(), DEFAULTS.calls_per_second(), now)
    }

    /// The drop limit of log lines, full at `now`.
    pub(crate) fn logs(now: Monotonic) -> Bucket {
        Bucket::full(LOG_BURST, LOG_PER_SECOND, now)
    }

    /// Takes one at `now`; `false` when the bucket is empty.
    pub(crate) fn take(&mut self, now: Monotonic) -> bool {
        let elapsed = now.since(self.at);
        if elapsed > 0 {
            let refill = elapsed.saturating_mul(self.fill);
            self.held = self.held.saturating_add(refill).min(self.cap);
            self.at = now;
        }
        if self.held < UNIT {
            return false;
        }
        self.held -= UNIT;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_then_the_rate() {
        let start = Monotonic::from_millis(1_000_000);
        let mut bucket = Bucket::requests(start);
        for n in 0..120 {
            assert!(bucket.take(start), "request {n} of the burst");
        }
        assert!(!bucket.take(start), "one past the burst");
        assert!(
            !bucket.take(start.after(16)),
            "16 ms fill 0.96 of a request"
        );
        let one = start.after(17);
        assert!(bucket.take(one), "17 ms later: one more");
        assert!(!bucket.take(one));
        assert!(!bucket.take(start), "a clock set back fills nothing");
        let later = one.after(10 * SECOND);
        for _ in 0..120 {
            assert!(bucket.take(later));
        }
        assert!(!bucket.take(later), "never more than the burst");
    }

    #[test]
    fn log_lines_have_their_own_burst_and_rate() {
        let start = Monotonic::from_millis(1_000_000);
        let mut bucket = Bucket::logs(start);
        for _ in 0..LOG_BURST {
            assert!(bucket.take(start));
        }
        assert!(!bucket.take(start), "one past the burst");
        assert!(!bucket.take(start.after(49)));
        assert!(
            bucket.take(start.after(50)),
            "a twentieth of a second later"
        );
    }
}
