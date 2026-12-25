//! The messages that came and are not done yet, and which goes first.
//!
//! One that takes away what a plugin may do ([`Message::takes_away`]) does not wait behind the
//! others: it goes first, and with it everything sent before it about the same ([`About`]), in the
//! order sent. So Stop acts before any plugin runs again however much waits, an uninstall never
//! comes before the install it is about nor a pause before the resume it overrides, and what the
//! person did in a plugin before they stopped it does not start it again after. Everything else
//! keeps its order.

use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

use super::message::{About, Message, RequestNo};
use super::thread::Letter;

/// A message, its number and when it was sent.
#[derive(Debug)]
pub(super) struct Asked {
    pub(super) no: RequestNo,
    pub(super) sent: Instant,
    pub(super) message: Message,
}

/// The messages not done yet, the next one first: at most those that may be out.
#[derive(Debug, Default)]
pub(super) struct Waiting {
    asked: VecDeque<Asked>,
}

impl Waiting {
    /// Adds the messages of `letters`.
    pub(super) fn add(&mut self, letters: impl Iterator<Item = Letter>) {
        self.asked.extend(letters.filter_map(|letter| match letter {
            Letter::Message(asked) => Some(asked),
            Letter::Wake => None,
        }));
    }

    /// Brings to the front what goes first; how many.
    pub(super) fn forward(&mut self) -> usize {
        let away = self.asked.iter().enumerate();
        let away = away.filter(|(_, asked)| asked.message.takes_away());
        // The last one of each stays.
        let last: BTreeMap<About, usize> = away
            .map(|(at, asked)| (asked.message.about(), at))
            .collect();
        if last.is_empty() {
            return 0;
        }
        let (first, rest): (Vec<_>, Vec<_>) =
            self.asked.drain(..).enumerate().partition(|(at, asked)| {
                let last = last.get(&asked.message.about());
                last.is_some_and(|last| at <= last)
            });
        let count = first.len();
        let all = first.into_iter().chain(rest);
        self.asked = all.map(|(_, asked)| asked).collect();
        count
    }

    /// The next one, which is then the caller's to do.
    pub(super) fn pop(&mut self) -> Option<Asked> {
        self.asked.pop_front()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.asked.is_empty()
    }
}
