//! What a request that waited in its plugin is judged by: the delivery it was made in
//! ([`MadeIn`]), and not the one it comes in.
//!
//! The shipped prelude sends a plugin's requests at a pace, so some of them come in a later
//! delivery, which may be about something else. In the delivery it makes such a request in, an
//! instance says `held` with a number, the request names that number as it comes, and `freed` says
//! that none of that number comes any more ([`HeldId`]). For each open number the broker keeps what
//! a request sent in place of the `held` would have carried: the chain, the calls not answered then
//! included, who brought the delivery, and the person's act. A request that names the number is
//! judged, and its answer is handled, as if it came in that delivery; the calls that the instance
//! has not answered as it comes count as for any other (`chain.rs`).
//!
//! - **No chain is lost.** What a plugin asks for a caller and sends after it answered the call
//!   still carries that caller.
//! - **None is added.** What it asked for by itself carries nobody because another plugin's event
//!   or an answer let it go.
//! - **One number may stand for several deliveries**, which an instance with much to send needs:
//!   its requests then carry the plugins of all of them, and an act or an origin only when all of
//!   them had the same one.
//!
//! A number says nothing the host relies on but this: a plugin that lies about it names, for what
//! it asks because of one delivery, another delivery of its own. It could keep the data and ask
//! later just as well (the residual risk that `chain.rs` states), and never escapes the caller of a
//! call it has not answered.
//!
//! What is kept is small: [`HELD_OPEN`](geppio_plugin_api::limits::HELD_OPEN) records at most, each
//! with a chain no longer than the plugins that are installed, and all of them go with the instance.

use std::collections::BTreeMap;

use geppio_plugin_api::protocol::HeldId;

use super::instance::Slice;

/// With so many deliveries whose requests wait, and an answer still to come, an instance is handed
/// nothing that begins (a call, an event, what happened in a surface): it goes on with what it has.
/// The prelude opens a number for each delivery only while few are open, and otherwise one for each
/// thing under way, so this counts things; what it may have open at most is
/// [`HELD_OPEN`](geppio_plugin_api::limits::HELD_OPEN).
///
/// More than two callers can have at work in a provider (32 calls and 16, `calls.rs`), or else they
/// would close it to everybody by calls whose handlers ask for much. Callers in number, or one
/// provider of events, still can.
pub const HELD_BUSY: usize = 64;

/// The deliveries of an instance whose requests wait, by number: what each carried. Its channel
/// says which numbers may open, how many, and that a request names an open one.
#[derive(Debug, Default)]
pub(crate) struct MadeIn(BTreeMap<HeldId, Slice>);

impl MadeIn {
    /// Requests of the delivery that carries `slice` wait under the number `id`.
    pub(crate) fn hold(&mut self, id: HeldId, slice: Slice) {
        match self.0.get_mut(&id) {
            None => {
                self.0.insert(id, slice);
            }
            Some(open) => {
                open.chain.extend(slice.chain);
                open.origin = open.origin.filter(|one| slice.origin == Some(*one));
                open.gesture = open.gesture.filter(|one| slice.gesture == Some(*one));
            }
        }
    }

    /// What a request that names `id` carries.
    pub(crate) fn slice(&self, id: HeldId) -> Option<&Slice> {
        self.0.get(&id)
    }

    /// No request names `id` any more.
    pub(crate) fn free(&mut self, id: HeldId) {
        self.0.remove(&id);
    }

    /// How many are open.
    pub(crate) fn open(&self) -> usize {
        self.0.len()
    }
}
