//! What waits for an instance ([`Outbox`]), in the order it came, and what each item counts: from
//! its arrival until it leaves, whichever way it leaves, by what it is, so what is given back is
//! what was counted. While the instance may begin nothing
//! ([`may_begin`](super::instance::Instance::may_begin)), as before it started, calls, timers'
//! events, what happened in its surfaces and that its projects changed stay, and it takes what it
//! may wait for: its `init`, its answers and each `cancel`.
//!
//! **What happened in its surfaces** ([`Happened`]) waits among the rest, in the order it
//! happened. At most [`UI_ACTS`](limits::UI_ACTS) acts of the person wait in one surface, and one
//! more drops the oldest of them ([`Outbox::act`]); a `visible` says how things are now, so one
//! waits for each surface, and it is never dropped ([`Outbox::tell`]). The acts have a share of
//! bytes of their own ([`ACTS_BYTES`]): what other plugins send this one is never in their way.

use std::collections::{BTreeMap, BTreeSet};

use geppio_plugin_api::protocol::RequestId;
use geppio_plugin_api::{Name, SurfaceName, limits};

use super::acts::Happened;
use super::instance::{Slice, Ticket};
use crate::service::Wait;

/// What an item that waits for an instance counts beside its text: its place in the queue and
/// in the list of the answers, which may both stand half empty. An empty answer takes several
/// times the bytes it is long, and many of them more than their text would say.
/// The chain an answer is handled under is not counted, though each answer holds a copy: only
/// other plugins, by their calls and their events, make it longer, and
/// [`OWED_ANSWERS`](super::OWED_ANSWERS) bounds the copies.
pub const ITEM_BYTES: usize = 256;

/// The bytes of what the person did in all of a plugin's surfaces that may wait for it, each act
/// with its [`ITEM_BYTES`]; one more is lost and counted. It holds as many as may wait in one
/// surface, each with the longest text there is, and nothing but acts counts in it. Only the last
/// act goes past it, when it took the place of the one before: by no more than the longest text
/// ([`limits::TEXT_DATA_UNITS`], of at most three bytes each).
pub const ACTS_BYTES: usize = 262_144;

/// What an item of `bytes` counts while it waits: its text, or what its value weighs.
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
    /// A call, which gets its id when the instance takes it, and what its input weighs.
    Call { ticket: Ticket, weight: usize },
    /// A timer that fired, with what it was set with, authorized again when the instance takes it.
    Timer(Name, Wait),
    /// Something that happened in one of its surfaces, authorized as the instance takes it. It
    /// has a place of its own, or each item would be as large as it.
    Happened(Box<Happened>),
    /// What it may see of the projects changed: at most one waits, decided again as it is taken.
    Projects,
}

impl Waiting {
    /// Whether it gives the instance something to begin. (A `cancel` tells of a call it took, so
    /// none waits before it started.)
    fn begins(&self) -> bool {
        matches!(
            self,
            Waiting::Call { .. } | Waiting::Timer(..) | Waiting::Happened(_) | Waiting::Projects
        )
    }

    /// What it counts: its text, or for a call what its input weighs, and [`ITEM_BYTES`].
    pub(super) fn cost(&self) -> usize {
        cost(match self {
            Waiting::Init(bytes) | Waiting::Cancel(bytes) => bytes.len(),
            Waiting::Answer { bytes, .. } => bytes.len(),
            Waiting::Call { weight, .. } => *weight,
            Waiting::Timer(name, _) => name.as_str().len(),
            Waiting::Happened(happened) => happened.bytes(),
            Waiting::Projects => 0,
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
    /// Where what happened in its surfaces is.
    happened: BTreeSet<u64>,
    /// What the acts of the person count together.
    acts: usize,
    /// What the other items count together.
    bytes: usize,
}

impl Outbox {
    /// Adds `item` after the others; its place.
    pub(crate) fn push(&mut self, item: Waiting) -> u64 {
        let place = self.next;
        self.next = self.next.saturating_add(1);
        self.put(place, item);
        place
    }

    /// Adds `item` at `place`, where nothing is.
    fn put(&mut self, place: u64, item: Waiting) {
        let share = self.share_of(&item);
        *share = share.saturating_add(item.cost());
        match &item {
            Waiting::Answer { request, .. } => {
                self.answers.insert(*request, place);
            }
            Waiting::Happened(_) => {
                self.happened.insert(place);
            }
            _ => {}
        }
        self.items.insert(place, item);
    }

    /// Where `item` counts: with the acts of the person, or with everything else.
    fn share_of(&mut self, item: &Waiting) -> &mut usize {
        match item {
            Waiting::Happened(happened) if happened.did.is_some() => &mut self.acts,
            _ => &mut self.bytes,
        }
    }

    /// Takes the next item of an instance that may, or may not, take what `begins` (see the module
    /// documentation).
    pub(crate) fn take_next(&mut self, begins: bool) -> Option<Waiting> {
        let place = self.next_place(begins)?;
        self.take(place)
    }

    /// Whether there is one.
    pub(crate) fn has_next(&self, begins: bool) -> bool {
        self.next_place(begins).is_some()
    }

    fn next_place(&self, begins: bool) -> Option<u64> {
        let mut items = self.items.iter();
        let next = items.find(|(_, item)| begins || !item.begins());
        next.map(|(place, _)| *place)
    }

    fn take(&mut self, place: u64) -> Option<Waiting> {
        let item = self.items.remove(&place)?;
        if let Waiting::Answer { request, .. } = &item {
            self.answers.remove(request);
        }
        self.happened.remove(&place);
        let share = self.share_of(&item);
        *share = share.saturating_sub(item.cost());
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
        let event = items.find(|(_, item)| matches!(item, Waiting::Timer(n, _) if n == name));
        event.map(|(place, _)| *place)
    }

    /// Whether it is to be told that its projects changed.
    pub(crate) fn has_projects(&self) -> bool {
        let mut items = self.items.values();
        items.any(|item| matches!(item, Waiting::Projects))
    }

    /// How many answers wait, refusals included.
    pub(crate) fn answers(&self) -> usize {
        self.answers.len()
    }

    /// What the items count together, the acts of the person aside.
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    /// What the acts of the person count together, for the tests.
    #[cfg(test)]
    pub(crate) fn acts_bytes(&self) -> usize {
        self.acts
    }

    /// The items, in the order they came.
    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Waiting> {
        self.items.values()
    }
}

// ---- What happened in its surfaces --------------------------------------------------------

impl Outbox {
    /// The person did something: it waits after everything else, or in the place of the last
    /// thing that happened when it says all that one said ([`UiHappened::replaces`]); not of one
    /// further back, or the text it holds would jump over the click that came between. Past
    /// [`limits::UI_ACTS`] of them in its surface the oldest there leaves. How many were lost: one
    /// that finds no room among the acts ([`ACTS_BYTES`]) is lost itself, and nothing leaves for it.
    /// One that takes another's place needs none, or the plugin would keep a text that is not what
    /// the person wrote in the end.
    ///
    /// [`UiHappened::replaces`]: geppio_plugin_api::protocol::UiHappened::replaces
    pub(crate) fn act(&mut self, act: Happened) -> u64 {
        let same = self.happened.last().copied().filter(|last| {
            let last = self.happened_at(*last);
            last.is_some_and(|last| last.surface == act.surface && act.what.replaces(&last.what))
        });
        let acts: Vec<u64> = self.acts_in(&act.surface).collect();
        let act = Waiting::Happened(Box::new(act));
        if let Some(place) = same {
            self.drop_at(place);
            self.put(place, act);
            return 0;
        }
        let full = acts.len() >= limits::UI_ACTS;
        let oldest = acts.first().copied().filter(|_| full);
        let freed = oldest.and_then(|place| self.items.get(&place));
        let others = self.acts.saturating_sub(freed.map_or(0, Waiting::cost));
        if others.saturating_add(act.cost()) > ACTS_BYTES {
            return 1;
        }
        if let Some(place) = oldest {
            self.drop_at(place);
        }
        self.push(act);
        u64::from(oldest.is_some())
    }

    /// `surface` came into view, or left it: told as it is now, after everything else, in place of
    /// what still waited to be told of it.
    pub(crate) fn tell(&mut self, surface: &SurfaceName, shown: bool) {
        if let Some(place) = self.told_at(surface) {
            self.drop_at(place);
        }
        let told = Happened::visible(surface, shown);
        self.push(Waiting::Happened(Box::new(told)));
    }

    /// `surface` is in view, as before: told once more, unless the first time still waits.
    pub(crate) fn tell_again(&mut self, surface: &SurfaceName) {
        if self.told_at(surface).is_none() {
            self.tell(surface, true);
        }
    }

    /// Where the `visible` of `surface` is, if it waits.
    fn told_at(&self, surface: &SurfaceName) -> Option<u64> {
        let mut places = self.happened.iter().copied();
        places.find(|place| {
            let told = self.happened_at(*place);
            told.is_some_and(|told| told.did.is_none() && told.surface == *surface)
        })
    }

    /// `surface` closed: what the person did there leaves, and nothing is lost with it.
    pub(crate) fn forget_acts(&mut self, surface: &SurfaceName) {
        let acts: Vec<u64> = self.acts_in(surface).collect();
        for place in acts {
            self.drop_at(place);
        }
    }

    /// Whether something that happened in its surfaces waits.
    pub(crate) fn has_happened(&self) -> bool {
        !self.happened.is_empty()
    }

    /// What still waits that may be of use to another instance, the oldest first, as this one ended:
    /// what the person did, and the timers that fired.
    pub(crate) fn into_left(self) -> (Vec<Happened>, Vec<(Name, Wait)>) {
        let (mut acts, mut timers) = (Vec::new(), Vec::new());
        for item in self.items.into_values() {
            match item {
                Waiting::Happened(happened) if happened.did.is_some() => acts.push(*happened),
                Waiting::Timer(name, wait) => timers.push((name, wait)),
                _ => {}
            }
        }
        (acts, timers)
    }

    /// The places of what the person did in `surface`, the oldest first.
    fn acts_in(&self, surface: &SurfaceName) -> impl Iterator<Item = u64> {
        let places = self.happened.iter().copied();
        places.filter(move |place| {
            let one = self.happened_at(*place);
            one.is_some_and(|one| one.act_in(surface))
        })
    }

    fn happened_at(&self, place: u64) -> Option<&Happened> {
        match self.items.get(&place) {
            Some(Waiting::Happened(happened)) => Some(happened),
            _ => None,
        }
    }
}
