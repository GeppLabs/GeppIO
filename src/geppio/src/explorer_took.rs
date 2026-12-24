//! How long the Explorer holds the interface's thread to follow its operations and the disk
//! ([`crate::explorer_tree`], [`crate::explorer_follow`]), for the timed runs. It does so between
//! frames, so no frame's time holds it. Only the test builds read the clock.
#[cfg(any(test, feature = "automation"))]
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

/// What the Explorer does.
#[derive(Clone, Copy)]
pub(crate) enum Part {
    /// The grant is asked about the folders to look at, and it and the session take what was found
    /// on the disk.
    Found,
    /// The tree follows a change of the Explorer, and the disk is followed where it unfolds.
    Change,
    /// The tree shows a listing's progress row, or takes it away.
    Progress,
}

/// How long it took.
#[cfg(any(test, feature = "automation"))]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Times {
    /// Asking for looks at the disk and taking what they found, since the window opened.
    pub found: Duration,
    /// Every change since the window opened.
    pub changes: Duration,
    /// Every progress row shown or taken away since the window opened.
    pub progress: Duration,
    /// The longest stop since the last operation started: all it did between two frames that
    /// drew the tree.
    pub longest_stop: Duration,
    /// All it did since the last of those frames.
    stop: Duration,
}

/// How long the Explorer took until now.
#[derive(Default)]
pub(crate) struct Took {
    #[cfg(any(test, feature = "automation"))]
    times: Cell<Times>,
}

impl Took {
    /// Does `f`, which is `part`, and keeps the time it took.
    pub(crate) fn time<R>(&self, part: Part, f: impl FnOnce() -> R) -> R {
        #[cfg(any(test, feature = "automation"))]
        let started = Instant::now();
        let out = f();
        #[cfg(any(test, feature = "automation"))]
        self.add(part, started.elapsed());
        #[cfg(not(any(test, feature = "automation")))]
        let _ = part;
        out
    }

    /// A frame draws the tree: what it does next is another stop.
    pub(crate) fn drawn(&self) {
        #[cfg(any(test, feature = "automation"))]
        self.times.set(Times {
            stop: Duration::ZERO,
            ..self.times.get()
        });
    }

    /// An operation starts: the longest stop is the longest from here on. The one it starts in
    /// counts whole, once the tree does more in it.
    pub(crate) fn started(&self) {
        #[cfg(any(test, feature = "automation"))]
        self.times.set(Times {
            longest_stop: Duration::ZERO,
            ..self.times.get()
        });
    }
}

#[cfg(any(test, feature = "automation"))]
impl Took {
    /// `part` took `time`.
    pub(crate) fn add(&self, part: Part, time: Duration) {
        let mut times = self.times.get();
        match part {
            Part::Found => times.found += time,
            Part::Change => times.changes += time,
            Part::Progress => times.progress += time,
        }
        times.stop += time;
        times.longest_stop = times.longest_stop.max(times.stop);
        self.times.set(times);
    }

    pub(crate) fn times(&self) -> Times {
        self.times.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_is_all_the_tree_does_between_two_frames() {
        let ms = Duration::from_millis;
        let took = Took::default();
        let read = || {
            let times = took.times();
            (times.changes, times.progress, times.longest_stop)
        };
        took.add(Part::Progress, ms(2));
        took.add(Part::Change, ms(5));
        assert_eq!(read(), (ms(5), ms(2), ms(7)), "one stop");
        took.drawn();
        took.add(Part::Change, ms(4));
        assert_eq!(read(), (ms(9), ms(2), ms(7)), "a shorter one");
        took.drawn();
        took.add(Part::Progress, ms(8));
        assert_eq!(read(), (ms(9), ms(10), ms(8)), "a longer one");
        took.drawn();
        took.started();
        assert_eq!(read(), (ms(9), ms(10), ms(0)), "another operation");
        took.add(Part::Change, ms(1));
        assert_eq!(read(), (ms(10), ms(10), ms(1)));
        // One that starts within a stop has all of it: no frame came between.
        took.started();
        took.add(Part::Change, ms(3));
        assert_eq!(read(), (ms(13), ms(10), ms(4)));
        // What was found on the disk is part of the stop in which the tree shows it.
        took.drawn();
        took.add(Part::Found, ms(6));
        took.add(Part::Change, ms(1));
        assert_eq!(read(), (ms(14), ms(10), ms(7)));
        assert_eq!(took.times().found, ms(6));
    }
}
