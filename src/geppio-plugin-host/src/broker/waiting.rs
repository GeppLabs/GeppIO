//! What waits for an instance ([`Outbox`]), in the order it came, and what each item counts: from
//! its arrival until it leaves, whichever way it leaves, by what it is, so what is given back is
//! what was counted. Until the instance started, calls and timers' events stay, and it takes
//! what its start may wait for: its `init` and its answers.

use std::collections::BTreeMap;

use geppio_plugin_api::Name;
use geppio_plugin_api::protocol::RequestId;

use super::instance::{Slice, Ticket};

/// What an item that waits for an instance counts beside its text: its place in the queue and
/// in the list of the answers, which may both stand half empty. An empty answer takes several
/// times the bytes it is long, and many of them more than their text would say.
/// The chain an answer is handled under is not counted, though each answer holds a copy: only
/// other plugins, by their calls and their events, make it longer, and
/// [`OWED_ANSWERS`](super::OWED_ANSWERS) bounds the copies.
pub const ITEM_BYTES: usize = 256;

/// What an item with a text of `bytes` counts while it waits.
pub(super) fn cost(bytes: usize) -> usize {
    bytes.saturating_add(ITEM_BYTES)
}

/// An item that waits for an instance. A frame waits encoded.
#[derive(Debug)]
pub(crate) enum Waiting {
    /// Its `init`.
    Init(Vec<u8>),
    /// The answer to a request of its own, and what that request carried: the instance handles
    /// the answer under it.
    Answer {
        request: RequestId,
        bytes: Vec<u8>,
        carried: Slice,
    },
    /// A `cancel`: the caller of a call it took stopped waiting.
    Cancel(Vec<u8>),
    /// A call, which gets its id when the instance takes it, and how long its input is.
    Call { ticket: Ticket, input: usize },
    /// A timer that fired, authorized again when the instance takes it.
    Timer(Name),
}

impl Waiting {
    /// Whether it gives the instance something to begin, which one that has not started
    /// cannot take. (A `cancel` tells of a call it took, so none waits before it started.)
    fn begins(&self) -> bool {
        matches!(self, Waiting::Call { .. } | Waiting::Timer(_))
    }

    /// What it counts: its text and [`ITEM_BYTES`].
    pub(super) fn cost(&self) -> usize {
        cost(match self {
            Waiting::Init(bytes) | Waiting::Cancel(bytes) => bytes.len(),
            Waiting::Answer { bytes, .. } => bytes.len(),
            Waiting::Call { input, .. } => *input,
            Waiting::Timer(name) => name.as_str().len(),
        })
    }
}

/// The queue of one instance: each item by its place, a later one in a greater place.
#[derive(Debug, Default)]
pub(crate) struct Outbox {
    items: BTreeMap<u64, Waiting>,
    /// The place of the next item.
    next: u64,
    /// Where each answer is, refusals included.
    answers: BTreeMap<RequestId, u64>,
    /// What the items count together.
    bytes: usize,
}

impl Outbox {
    /// Adds `item` after the others; its place.
    pub(crate) fn push(&mut self, item: Waiting) -> u64 {
        let place = self.next;
        self.next = self.next.saturating_add(1);
        self.bytes = self.bytes.saturating_add(item.cost());
        if let Waiting::Answer { request, .. } = &item {
            self.answers.insert(*request, place);
        }
        self.items.insert(place, item);
        place
    }

    /// Takes the next item of an instance that has, or has not, `started` (see the module
    /// documentation).
    pub(crate) fn take_next(&mut self, started: bool) -> Option<Waiting> {
        let place = self.next_place(started)?;
        self.take(place)
    }

    /// Whether there is one.
    pub(crate) fn has_next(&self, started: bool) -> bool {
        self.next_place(started).is_some()
    }

    fn next_place(&self, started: bool) -> Option<u64> {
        let mut items = self.items.iter();
        let next = items.find(|(_, item)| started || !item.begins());
        next.map(|(place, _)| *place)
    }

    fn take(&mut self, place: u64) -> Option<Waiting> {
        let item = self.items.remove(&place)?;
        if let Waiting::Answer { request, .. } = &item {
            self.answers.remove(request);
        }
        self.bytes = self.bytes.saturating_sub(item.cost());
        Some(item)
    }

    /// The item at `place` leaves, if it still waits.
    pub(crate) fn drop_at(&mut self, place: u64) {
        let _ = self.take(place);
    }

    /// The instance stopped waiting for `request`: its answer, if it waits, leaves.
    pub(crate) fn drop_answer(&mut self, request: RequestId) {
        if let Some(place) = self.answers.get(&request).copied() {
            self.drop_at(place);
        }
    }

    /// Where the event of the timer `name` is, if it waits: a timer has at most one waiting.
    pub(crate) fn timer(&self, name: &Name) -> Option<u64> {
        let mut items = self.items.iter();
        let event = items.find(|(_, item)| matches!(item, Waiting::Timer(n) if n == name));
        event.map(|(place, _)| *place)
    }

    /// How many answers wait, refusals included.
    pub(crate) fn answers(&self) -> usize {
        self.answers.len()
    }

    /// What the items count together: the text of each and [`ITEM_BYTES`].
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    /// The items, in the order they came.
    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Waiting> {
        self.items.values()
    }
}
