//! Buckets that fill with the monotonic clock: the pace of a plugin's requests ([`Pace`]) and the
//! drop limit of its log lines ([`LOG_BURST`] filling at [`LOG_PER_SECOND`]). Counted in
//! thousandths, so the arithmetic is exact in whole milliseconds; a clock set back fills nothing.
//!
//! **A request is never refused for coming too soon.** Each takes one from its plugin's bucket
//! (`budget::DEFAULTS.call_burst()`, 120, filling at `calls_per_second()`, 60 a second), one
//! refused for another reason included, and may leave it below nothing: a debt. While there is one
//! the plugin is handed nothing ([`Broker::throttled`](super::Broker::throttled)), so it asks
//! nothing more, and an instance of it that has not begun does not begin; the thread sleeps until
//! the debt ends (`due.rs`). It belongs to the installation, as the time share does, so a new
//! instance starts with what the ended ones owe. One turn holds at most
//! [`MAX_TURN_FRAMES`](crate::runtime::MAX_TURN_FRAMES) requests, so no debt lasts longer than
//! those take to make up for; the shipped prelude sends far fewer in one.
//!
//! A log line that finds its bucket empty is dropped and counted, never a failure. What the host
//! has to say in a plugin's log of something that may happen again and again it says once a minute
//! at most, with how often ([`Tally`]), so what others make happen pushes out no more of its lines
//! than that.

use geppio_plugin_api::budget::DEFAULTS;

use crate::time::{MINUTE, Monotonic, SECOND};

const UNIT: i64 = 1_000;

/// The log lines an instance may send at once.
pub const LOG_BURST: u64 = 100;
/// The log lines an instance may send per second after a burst.
pub const LOG_PER_SECOND: u64 = 20;

/// One bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bucket {
    /// What it holds, in thousandths; less than nothing is owed.
    held: i64,
    /// What it holds at most, in thousandths.
    cap: i64,
    /// How much it fills per millisecond, in thousandths.
    fill: i64,
    /// When it was last filled.
    at: Monotonic,
}

/// `n` as the buckets count.
fn count(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

impl Bucket {
    /// A full bucket of `burst`, filling at `per_second`.
    fn full(burst: u64, per_second: u64, now: Monotonic) -> Bucket {
        let cap = count(burst).saturating_mul(UNIT);
        Bucket {
            held: cap,
            cap,
            // Thousandths per millisecond: the count per second, since UNIT == SECOND.
            fill: count(per_second).saturating_mul(UNIT) / count(SECOND),
            at: now,
        }
    }

    /// The drop limit of log lines, full at `now`.
    pub(crate) fn logs(now: Monotonic) -> Bucket {
        Bucket::full(LOG_BURST, LOG_PER_SECOND, now)
    }

    /// What it holds at `now`.
    fn holds(&self, now: Monotonic) -> i64 {
        let filled = count(now.since(self.at)).saturating_mul(self.fill);
        self.held.saturating_add(filled).min(self.cap)
    }

    /// Takes one at `now`, if it holds one; whether it did.
    pub(crate) fn take(&mut self, now: Monotonic) -> bool {
        self.fill(now);
        let has = self.held >= UNIT;
        if has {
            self.held -= UNIT;
        }
        has
    }

    /// Takes one at `now` whatever it holds; whether it held one.
    fn take_owing(&mut self, now: Monotonic) -> bool {
        let has = self.take(now);
        if !has {
            self.held = self.held.saturating_sub(UNIT);
        }
        has
    }

    fn fill(&mut self, now: Monotonic) {
        if now.since(self.at) > 0 {
            self.held = self.holds(now);
            self.at = now;
        }
    }

    /// When nothing will be owed any more, for one that owes something at `now`.
    fn clear_at(&self, now: Monotonic) -> Option<Monotonic> {
        if self.holds(now) >= 0 {
            return None;
        }
        let owed = self.held.unsigned_abs();
        let fill = self.fill.unsigned_abs().max(1);
        Some(self.at.after(owed.div_ceil(fill)))
    }
}

/// What a plugin's log is told of once a minute at most.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tally {
    /// How often it happened since the log was told.
    count: u64,
    /// When the log was last told.
    told: Option<Monotonic>,
}

impl Tally {
    /// It happened once more, at `now`: how often since the log was told, when it is to be told
    /// again, which it is of no fewer than `least`.
    pub(crate) fn more(&mut self, least: u64, now: Monotonic) -> Option<u64> {
        self.count = self.count.saturating_add(1);
        let lately = self.told.is_some_and(|at| now.since(at) < MINUTE);
        if lately || self.count < least {
            return None;
        }
        self.told = Some(now);
        Some(std::mem::take(&mut self.count))
    }
}

/// The pace of one installation's requests.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pace {
    bucket: Bucket,
    /// Those that came past it since the plugin last asked for nothing long enough to be free of
    /// it.
    past: Tally,
}

impl Default for Pace {
    /// With nothing asked yet.
    fn default() -> Pace {
        let (burst, per_second) = (DEFAULTS.call_burst(), DEFAULTS.calls_per_second());
        Pace {
            bucket: Bucket::full(burst, per_second, Monotonic::ORIGIN),
            past: Tally::default(),
        }
    }
}

impl Pace {
    /// One request more, at `now`. How many came past the pace, when the plugin's log is to say so:
    /// once they made it wait for more than a second in all, and at most once a minute.
    pub(crate) fn asked(&mut self, now: Monotonic) -> Option<u64> {
        if self.bucket.holds(now) >= self.bucket.cap {
            self.past.count = 0;
        }
        if self.bucket.take_owing(now) {
            return None;
        }
        // Each of them takes a second divided by this many to make up for.
        self.past.more(DEFAULTS.calls_per_second() + 1, now)
    }

    /// When its plugin may be handed something again, while it owes requests at `now`.
    pub(crate) fn clear_at(&self, now: Monotonic) -> Option<Monotonic> {
        self.bucket.clear_at(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pace that `n` requests were asked of at `now`.
    fn asked(n: u64, now: Monotonic) -> Pace {
        let mut pace = Pace::default();
        for _ in 0..n {
            assert_eq!(pace.asked(now), None);
        }
        pace
    }

    #[test]
    fn past_the_burst_each_request_is_owed_and_made_up_for_at_the_rate() {
        let start = Monotonic::from_millis(1_000_000);
        let mut pace = asked(120, start);
        assert_eq!(pace.clear_at(start), None, "the burst owes nothing");
        pace.asked(start);
        assert_eq!(
            pace.clear_at(start),
            Some(start.after(17)),
            "16 ms fill 0.96 of a request"
        );
        assert_eq!(pace.clear_at(start.after(16)), Some(start.after(17)));
        assert_eq!(pace.clear_at(start.after(17)), None);
        for _ in 0..29 {
            pace.asked(start);
        }
        assert_eq!(pace.clear_at(start), Some(start.after(500)), "30 are owed");
        let before = Monotonic::from_millis(999_000);
        let owed = pace.clear_at(before);
        assert_eq!(
            owed,
            Some(start.after(500)),
            "a clock set back fills nothing"
        );
    }

    #[test]
    fn no_more_than_the_burst_is_ever_saved_up() {
        let start = Monotonic::from_millis(1_000_000);
        let later = start.after(MINUTE);
        let mut pace = asked(150, start);
        for _ in 0..120 {
            pace.asked(later);
        }
        assert_eq!(pace.clear_at(later), None);
        pace.asked(later);
        assert_eq!(pace.clear_at(later), Some(later.after(17)));
    }

    /// Never one line for each request, and none for a wait of a second or less.
    #[test]
    fn a_long_wait_is_told_once_a_minute_with_how_many_it_is_for() {
        let start = Monotonic::from_millis(1_000_000);
        let mut pace = asked(180, start);
        assert_eq!(pace.asked(start), Some(61), "more than a second in all");
        for at in (0..MINUTE).step_by(16) {
            assert_eq!(pace.asked(start.after(at)), None);
        }
        assert_eq!(pace.asked(start.after(MINUTE)), Some(3_751));
        // Once it was free of it for as long as the bucket takes to fill, what was before counts
        // no more.
        let mut pace = asked(170, start);
        for _ in 0..170 {
            assert_eq!(pace.asked(start.after(MINUTE)), None);
        }
    }

    #[test]
    fn what_happens_again_and_again_is_told_once_a_minute_with_how_often() {
        let start = Monotonic::from_millis(1_000_000);
        let mut tally = Tally::default();
        assert_eq!(tally.more(1, start), Some(1), "the first at once");
        for _ in 0..500 {
            assert_eq!(tally.more(1, start.after(MINUTE - 1)), None);
        }
        assert_eq!(tally.more(1, start.after(MINUTE)), Some(501));
        assert_eq!(tally.more(1, start.after(MINUTE)), None);
    }

    #[test]
    fn log_lines_have_their_own_burst_and_rate() {
        let start = Monotonic::from_millis(1_000_000);
        let mut bucket = Bucket::logs(start);
        for _ in 0..LOG_BURST {
            assert!(bucket.take(start));
        }
        assert!(!bucket.take(start), "one past the burst");
        assert!(
            !bucket.take(start.after(49)),
            "what is dropped owes nothing"
        );
        assert!(
            bucket.take(start.after(50)),
            "a twentieth of a second later"
        );
        assert!(!bucket.take(start), "a clock set back fills nothing");
    }
}
