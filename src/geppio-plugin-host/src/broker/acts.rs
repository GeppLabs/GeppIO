//! What happens in a plugin's surfaces until the plugin takes it ([`Happened`]), and how long an
//! act of the person lets the plugin take their attention ([`Gesture`]).
//!
//! What happened waits in its instance's outbox (`waiting.rs`), in the order of everything else
//! there, so a click never overtakes the text typed before it. A `visible` says how things are now
//! and is never dropped; of what the person did, at most
//! [`UI_ACTS`](geppio_plugin_api::limits::UI_ACTS) wait in each surface.
//!
//! **A gesture** is an act of the person, for [`UI_ACT_MS`](limits::UI_ACT_MS) from the act itself
//! and not from its delivery: a plugin that was busy meanwhile must not take the focus from where
//! the person is writing now. The delivery of the act carries it, and so do the answers to what the
//! plugin asked while handling it ([`Slice`](super::instance::Slice)) and a request made there that
//! had to wait, which names that delivery (`made_in.rs`). Code that writes the prelude's frames
//! itself can name it from a timer or a call as well. The limit holds all the same: the act's own
//! time, while it is the last thing the person did, and among the plugin's own surfaces.

use geppio_plugin_api::protocol::{UiHappened, UiSeen, UiValue};
use geppio_plugin_api::view::NodeKey;
use geppio_plugin_api::{SurfaceName, limits};

use super::instance::InstanceId;
use super::registry::Edition;
use crate::time::Monotonic;

/// An act of the person, as the interface tells it beside the event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Act {
    /// The interface's own count of what the person did, anywhere in its windows, from 1: a later
    /// act has a larger number. It comes back with what the plugin asks because of the act.
    pub number: u64,
    /// How long ago the person did it, in ms, the time its message waited included.
    pub ago_ms: u64,
    /// What the act was about in the tree the person saw ([`UiHappened::seen_in`]). `None` for the
    /// status item, which has no node, and for a node that gives no such event.
    pub seen: Option<UiSeen>,
    /// The instance that drew that tree, as [`InterfaceChange::Tree`](super::InterfaceChange::Tree)
    /// said. `None` for the view file of the manifest, and for the status item.
    pub run: Option<InstanceId>,
    /// The plugin whose surface the person saw, as
    /// [`InterfaceChange::Cleared`](super::InterfaceChange::Cleared) last told it: an act on what
    /// another edition of it showed, whose names mean nothing to this one, is dropped.
    pub edition: Edition,
}

/// An act of the person, and until when what the plugin does about it may take their attention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Gesture {
    /// [`Act::number`].
    pub(crate) act: u64,
    until: Monotonic,
}

impl Gesture {
    /// The gesture of `act`, told at `now`.
    fn of(act: &Act, now: Monotonic) -> Gesture {
        Gesture {
            act: act.number,
            until: now.after(limits::UI_ACT_MS.saturating_sub(act.ago_ms)),
        }
    }

    /// Whether it still counts at `now`.
    pub(crate) fn live(self, now: Monotonic) -> bool {
        now < self.until
    }

    /// For how long it still counts, in ms.
    pub(super) fn left(self, now: Monotonic) -> u64 {
        self.until.since(now)
    }

    /// From when on it does not count any more.
    pub(super) fn ends_at(self) -> Monotonic {
        self.until
    }
}

/// What the broker keeps of an act beside its event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Did {
    pub(crate) gesture: Gesture,
    pub(crate) seen: Option<UiSeen>,
    pub(crate) run: Option<InstanceId>,
}

/// Something that happened in a surface, or on the status item, until its plugin takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Happened {
    pub(crate) surface: SurfaceName,
    pub(crate) what: UiHappened,
    /// The person's act; `None` for a `visible`.
    pub(crate) did: Option<Did>,
}

impl Happened {
    /// The person did `what` in `surface`: `act`, told at `now`.
    pub(crate) fn act(
        surface: SurfaceName,
        what: UiHappened,
        act: &Act,
        now: Monotonic,
    ) -> Happened {
        let did = Did {
            gesture: Gesture::of(act, now),
            seen: act.seen,
            run: act.run,
        };
        Happened {
            surface,
            what,
            did: Some(did),
        }
    }

    /// `surface` came into view, or left it.
    pub(crate) fn visible(surface: &SurfaceName, shown: bool) -> Happened {
        Happened {
            surface: surface.clone(),
            what: UiHappened::Visible { shown },
            did: None,
        }
    }

    /// Whether the person did it, in `surface`.
    pub(crate) fn act_in(&self, surface: &SurfaceName) -> bool {
        self.did.is_some() && self.surface == *surface
    }

    /// The bytes of its names and of its text, and its own.
    pub(crate) fn bytes(&self) -> usize {
        let len = |key: &NodeKey| key.as_str().len();
        let target = self.what.target().map_or(0, |target| {
            len(target.key()) + target.list().map_or(0, len) + target.row().map_or(0, len)
        });
        let value = match &self.what {
            UiHappened::Select { value, .. } => len(value),
            UiHappened::Change {
                value: UiValue::Text(text),
                ..
            }
            | UiHappened::Submit { value: text, .. } => text.raw().len(),
            _ => 0,
        };
        size_of::<Happened>() + self.surface.as_str().len() + target + value
    }
}
