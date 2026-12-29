//! How often what a plugin draws and sets is worked out: a first run at once, and then at most
//! [`EACH`] apart. A text that streams is read as well so, while each tree more has the interface
//! draw the area once more. What waits is never lost: the last of it goes when its time comes.

use std::time::{Duration, Instant};

use geppio_plugin_api::protocol::{UiHappened, UiValue};

/// How many go at once after a while without any.
const SAVED: u32 = 30;
/// How long it takes until one more may go: fifteen come in a second.
const EACH: Duration = Duration::from_millis(66);

/// How many something that the person does gives back: all, so that whatever comes of it is there at
/// once, but one alone for a change of a text. Who writes beside a text that streams does so for long,
/// and each letter would have all of that drawn as it comes.
pub(super) fn given_by(what: &UiHappened) -> u32 {
    match what {
        UiHappened::Change {
            value: UiValue::Text(_),
            ..
        } => 1,
        _ => SAVED,
    }
}

/// The pace of one area, or of what a plugin sets.
#[derive(Default)]
pub(super) struct Pace {
    /// When all that went is made up for; `None` while nothing went.
    whole: Option<Instant>,
}

impl Pace {
    /// How long after `now` the next one may go: nothing when it may at once.
    pub(super) fn waits(&self, now: Instant) -> Duration {
        let owed = self.whole.map(|whole| whole.saturating_duration_since(now));
        owed.unwrap_or_default().saturating_sub(EACH * (SAVED - 1))
    }

    /// One goes at `now`.
    pub(super) fn goes(&mut self, now: Instant) {
        self.whole = Some(self.whole.map_or(now, |whole| whole.max(now)) + EACH);
    }

    /// So many of those that went do not count any more.
    pub(super) fn gives_back(&mut self, many: u32) {
        self.whole = self.whole.and_then(|whole| whole.checked_sub(EACH * many));
    }
}
