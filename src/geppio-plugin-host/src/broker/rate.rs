//! The rate budget of an instance's requests: a bucket of `budget::DEFAULTS.call_burst()`
//! (120) that fills at `calls_per_second()` (60) per second of the caller's clock. Every
//! request takes one, a refused one included; a request that finds it empty is answered
//! `budgetExceeded`/`rate` before anything else is checked. Counted in thousandths, so the
//! arithmetic is exact in whole milliseconds; a clock set back fills nothing.

use geppio_plugin_api::budget::DEFAULTS;

use crate::time::{SECOND, Time};

const UNIT: u64 = 1_000;

/// One instance's bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bucket {
    /// What it holds, in thousandths of a request.
    held: u64,
    /// When it was last filled.
    at: Time,
}

impl Bucket {
    /// A full bucket at `now`.
    pub(crate) fn full(now: Time) -> Bucket {
        Bucket {
            held: DEFAULTS.call_burst().saturating_mul(UNIT),
            at: now,
        }
    }

    /// Takes one request at `now`; `false` when the bucket is empty.
    pub(crate) fn take(&mut self, now: Time) -> bool {
        let elapsed = now.since(self.at);
        if elapsed > 0 {
            // Thousandths per millisecond: the requests per second, since UNIT == SECOND.
            let refill = elapsed.saturating_mul(DEFAULTS.calls_per_second() * UNIT / SECOND);
            let cap = DEFAULTS.call_burst().saturating_mul(UNIT);
            self.held = self.held.saturating_add(refill).min(cap);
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
        let start = Time::from_millis(1_000_000);
        let mut bucket = Bucket::full(start);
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
}
