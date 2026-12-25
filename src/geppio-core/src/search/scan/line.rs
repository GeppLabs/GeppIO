//! What passes between the walk of a search and its readers ([`Line`]): blocks one way, and what
//! was made of them the other way, told in the order in which the blocks were given.
//!
//! The walk waits while enough blocks are before the readers, and once the ones that were read
//! give all that the search does: so neither the files that wait to be read nor the matches that
//! wait for their turn grow with the project. When one of the two sides leaves, however it does,
//! the line closes and nobody waits any more.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard};

use super::Halt;

/// How many blocks wait for each reader, at the most.
const WAITING: usize = 2;

pub struct Line<B, R> {
    state: Mutex<State<B, R>>,
    /// Told of every change of the state.
    changed: Condvar,
    /// How many blocks wait, at the most.
    room: usize,
    /// How many matches are all that the search gives.
    enough: usize,
}

struct State<B, R> {
    /// The blocks that no reader took yet, each with its number.
    waiting: VecDeque<(usize, B)>,
    /// What was made of each block, from the first one that was not told: nothing yet for one that
    /// waits or is being read.
    read: VecDeque<Option<R>>,
    /// How many blocks were told: the number of the first one in `read`.
    told: usize,
    /// The matches in all the blocks that were read.
    found: usize,
    closed: bool,
    /// How many threads wait now, for a test to know that one does.
    #[cfg(test)]
    asleep: usize,
}

impl<B, R> Line<B, R> {
    pub fn new(readers: usize, enough: usize) -> Self {
        Self {
            state: Mutex::new(State {
                waiting: VecDeque::new(),
                read: VecDeque::new(),
                told: 0,
                found: 0,
                closed: false,
                #[cfg(test)]
                asleep: 0,
            }),
            changed: Condvar::new(),
            room: readers * WAITING,
            enough,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<B, R>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State<B, R>>) -> MutexGuard<'a, State<B, R>> {
        #[cfg(test)]
        let state = tests::asleep(state);
        let state = self.changed.wait(state).unwrap_or_else(|e| e.into_inner());
        #[cfg(test)]
        let state = tests::awake(state);
        state
    }

    /// Gives the readers the next block, once there is room for it: [`Halt::Stop`] when they read
    /// no more.
    pub fn give(&self, block: B) -> Result<(), Halt> {
        let mut state = self.lock();
        while !state.closed && (state.waiting.len() >= self.room || state.found >= self.enough) {
            state = self.wait(state);
        }
        if state.closed {
            return Err(Halt::Stop);
        }
        let number = state.told + state.read.len();
        state.read.push_back(None);
        state.waiting.push_back((number, block));
        self.changed.notify_all();
        Ok(())
    }

    /// The next block to read and its number, once there is one: `None` when no other comes.
    pub fn take(&self) -> Option<(usize, B)> {
        let mut state = self.lock();
        while state.waiting.is_empty() && !state.closed {
            state = self.wait(state);
        }
        let next = state.waiting.pop_front();
        self.changed.notify_all();
        next
    }

    /// `made`, with `matches` matches, is what was made of block `number`. It goes to `tell` in its
    /// turn, now or when the ones before it come. The line is locked meanwhile, which is what keeps
    /// the order, so `tell` asks nothing of it.
    pub fn put(&self, number: usize, made: R, matches: usize, mut tell: impl FnMut(R)) {
        let mut state = self.lock();
        state.found += matches;
        let at = number - state.told;
        if let Some(place) = state.read.get_mut(at) {
            *place = Some(made);
        }
        while let Some(next) = state.read.front_mut().and_then(Option::take) {
            state.read.pop_front();
            state.told += 1;
            tell(next);
        }
        self.changed.notify_all();
    }

    /// One side leaves: no other block is taken in. The ones that wait are still read by whoever
    /// goes on.
    pub fn close(&self) {
        self.lock().closed = true;
        self.changed.notify_all();
    }

    /// What was made of the blocks after one that nobody read to its end, in their order.
    pub fn rest(self) -> impl Iterator<Item = R> {
        let state = self.state.into_inner().unwrap_or_else(|e| e.into_inner());
        state.read.into_iter().flatten()
    }
}

#[cfg(test)]
mod tests;
