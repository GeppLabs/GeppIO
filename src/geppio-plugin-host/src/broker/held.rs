//! What one installation's surfaces hold (the widgets and the panels of its manifest): where each
//! is, its latest tree, the values the trees bind to, what the person did there that no instance
//! took, and what waits for the interface ([`InterfaceChange`]). It belongs to the installation and
//! not to an instance, so a surface keeps its content while the plugin sleeps.
//!
//! **What waits for the interface** is bounded by what is held: the latest tree of each surface,
//! the latest value of each field, one move of the focus and one surface to bring into view.
//!
//! **A run** is one instance of the plugin. It knows nothing of what its surfaces show when it
//! starts, so what the person did before its first tree reaches it whatever that tree holds, and
//! each tree says which run drew it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use geppio_plugin_api::protocol::UiValues;
use geppio_plugin_api::view::Target;
use geppio_plugin_api::{Binding, Capability, Name, SurfaceName, Tree};

use super::acts::{Gesture, Happened};
use super::instance::InstanceId;
use super::registry::Edition;
use super::values::Values;
use crate::identity::InstallationId;
use crate::time::Monotonic;

/// What a plugin or the host changed that the interface has not taken yet.
#[derive(Clone, Debug, PartialEq)]
pub enum InterfaceChange {
    /// Everything the plugin drew and set until here no longer counts: it was stopped, suspended,
    /// updated or uninstalled, or the policy refuses surfaces (what it set is then told again once
    /// they are allowed). Each installation and each update tells it, whatever the plugin held.
    Cleared {
        /// The plugin.
        installation: InstallationId,
        /// Which edition of it there is now. What the interface says of the files of the plugin and
        /// of what they show, it says with this one
        /// ([`Broker::set_texts`](super::Broker::set_texts), [`Act::edition`](super::Act::edition)).
        /// `None` once it was uninstalled: its areas and its status item are gone, which no
        /// [`Closed`](InterfaceChange::Closed) says and nobody answers for. When the same plugin was
        /// installed again since, its new edition is told after that.
        edition: Option<Edition>,
    },
    /// The host closed a surface: the plugin may not have it any more, or its manifest lost it.
    /// What it showed is over. The interface answers for a widget or a panel that it is
    /// [`Closed`](super::Placement::Closed), whether or not it was open there, and may open it
    /// again only then. A status item has no answer: it goes, with the value it showed, until the
    /// person allows it again.
    Closed {
        /// The plugin.
        installation: InstallationId,
        /// The surface, or the status item.
        surface: SurfaceName,
        /// The capability of its kind, `ui.widget`, `ui.panel` or `status.item`: an update may give
        /// its name to one of another kind, which did not close.
        kind: Capability,
    },
    /// It asks for a surface to be brought into view, open or not. The interface decides where it
    /// opens, or that it does not: it passes over a request whose `act` is not the last thing the
    /// person did.
    Show {
        /// The plugin.
        installation: InstallationId,
        /// A widget or a panel of its manifest.
        surface: SurfaceName,
        /// The act it answers ([`Act::number`](super::Act::number)).
        act: u64,
        /// For how long it may still be followed, in ms, as it is handed over.
        left_ms: u64,
    },
    /// This is now the whole of what an open surface shows.
    Tree {
        /// The plugin.
        installation: InstallationId,
        /// The surface.
        surface: SurfaceName,
        /// Its latest tree.
        tree: Arc<Tree>,
        /// The run that drew it. What a control holds is applied by its `revision`, and by the
        /// first tree of another run whatever it is.
        run: InstanceId,
        /// The first act ([`Act::number`](super::Act::number)) that this run hears, the same with
        /// each of its trees: the first of those that waited as it started, or the next one when
        /// none did. A control the person changed by it or by a later one keeps what they gave as
        /// the run's first tree comes; what they gave earlier, this run knows nothing of.
        hears_from: u64,
    },
    /// These fields of a source have these values now; one with `None` was removed.
    Values {
        /// The plugin.
        installation: InstallationId,
        /// The source.
        source: Name,
        /// The fields that changed.
        values: UiValues,
    },
    /// It asks for the focus to move to a node of the latest tree of a surface in view. As for
    /// `Show`, the interface passes over one whose `act` is not the last.
    Focus {
        /// The plugin.
        installation: InstallationId,
        /// The surface.
        surface: SurfaceName,
        /// The node.
        target: Target,
        /// The act it answers.
        act: u64,
        /// As for `Show`.
        left_ms: u64,
    },
}

/// What a plugin draws in a surface.
#[derive(Debug)]
pub(crate) struct Drawing {
    pub(crate) tree: Tree,
    /// Those of the request that brought it.
    pub(crate) bytes: usize,
    /// The instance that draws it.
    pub(crate) run: InstanceId,
}

/// The latest tree of a surface.
#[derive(Debug)]
pub(super) struct Drawn {
    pub(super) tree: Arc<Tree>,
    /// The `bytes` of its [`Drawing`].
    pub(super) bytes: usize,
    pub(super) run: InstanceId,
    /// The `hears_from` of [`InterfaceChange::Tree`].
    pub(super) hears_from: u64,
    /// Whether the interface has not taken it.
    pub(super) fresh: bool,
}

/// A widget or a panel that the host closed, until the interface answers for it.
#[derive(Debug)]
pub(super) struct Closing {
    /// The capability of its kind.
    pub(super) kind: Capability,
    /// Whether the interface was told.
    pub(super) told: bool,
}

#[derive(Debug)]
pub(super) struct Open {
    /// The capability of its kind.
    pub(super) kind: Capability,
    pub(super) shown: bool,
    /// Nothing starts because of it ([`Placement::Kept`](super::Placement::Kept)).
    pub(super) kept: bool,
    /// Without one it shows the view file of its manifest, which the interface holds.
    pub(super) drawn: Option<Drawn>,
}

/// The surface the plugin last asked to bring into view. While its gesture lives it takes a tree
/// and a move of the focus before the interface opened it, so a plugin shows, draws and moves the
/// focus in one go.
#[derive(Debug)]
pub(super) struct Asked {
    pub(super) surface: SurfaceName,
    pub(super) kind: Capability,
    pub(super) gesture: Gesture,
    pub(super) taken: bool,
    pub(super) drawn: Option<Drawn>,
}

#[derive(Debug)]
pub(super) struct Focus {
    pub(super) surface: SurfaceName,
    pub(super) target: Target,
    pub(super) gesture: Gesture,
}

/// One installation's surfaces.
#[derive(Debug, Default)]
pub(super) struct Own {
    /// The open ones.
    pub(super) open: BTreeMap<SurfaceName, Open>,
    /// Those the host closed, until the interface answers.
    pub(super) closed: BTreeMap<SurfaceName, Closing>,
    /// The status items the plugin may have, as the host last looked.
    pub(super) items: BTreeSet<SurfaceName>,
    /// Those it may have no more, until the interface is told.
    pub(super) lost_items: BTreeSet<SurfaceName>,
    pub(super) values: Values,
    pub(super) focus: Option<Focus>,
    pub(super) asked: Option<Asked>,
    /// The act the last surface was brought into view for: one act brings one.
    pub(super) showed: Option<u64>,
    /// What the person did that the last run ended without taking, for the next one.
    pub(super) left: Vec<Happened>,
    /// What was lost of each surface, and of the status item, since its last event.
    pub(super) lost: BTreeMap<SurfaceName, u64>,
    /// The last act the interface told of, whether or not the plugin was to hear it.
    pub(super) known: u64,
    /// The first act this run hears: the `hears_from` of [`InterfaceChange::Tree`].
    pub(super) hears_from: u64,
    /// The last run whose trees were cleared.
    pub(super) over: Option<InstanceId>,
    /// The person stopped the plugin, and nothing started it since.
    pub(super) rest: bool,
}

impl Own {
    /// Whether the interface may still open `surface` because the plugin asked for it.
    pub(super) fn awaited(&self, surface: &SurfaceName, now: Monotonic) -> bool {
        self.asked
            .as_ref()
            .is_some_and(|asked| asked.surface == *surface && asked.gesture.live(now))
    }

    /// The capability of `surface`'s kind, when it takes a tree: it is open, or awaited.
    pub(super) fn takes(&self, surface: &SurfaceName, now: Monotonic) -> Option<Capability> {
        match self.open.get(surface) {
            Some(open) => Some(open.kind),
            None if self.awaited(surface, now) => self.asked.as_ref().map(|asked| asked.kind),
            None => None,
        }
    }

    /// Whether `surface` is in view, or awaited.
    pub(super) fn in_view(&self, surface: &SurfaceName, now: Monotonic) -> bool {
        self.open.get(surface).is_some_and(|open| open.shown) || self.awaited(surface, now)
    }

    /// Whether nothing starts because of `surface` now ([`Open::kept`]).
    pub(super) fn keeps(&self, surface: &SurfaceName) -> bool {
        self.open.get(surface).is_some_and(|open| open.kept)
    }

    /// The latest tree of `surface`, open or awaited.
    pub(super) fn drawn(&self, surface: &SurfaceName, now: Monotonic) -> Option<&Drawn> {
        match self.open.get(surface) {
            Some(open) => open.drawn.as_ref(),
            None if self.awaited(surface, now) => self.asked.as_ref()?.drawn.as_ref(),
            None => None,
        }
    }

    /// The bytes of the latest trees of its other surfaces than `surface`, the awaited one with
    /// them.
    pub(super) fn beside(&self, surface: &SurfaceName) -> usize {
        let open = self.open.iter().filter(|(name, _)| *name != surface);
        let open = open.filter_map(|(_, open)| open.drawn.as_ref());
        let asked = self.asked.iter().filter(|asked| asked.surface != *surface);
        let asked = asked.filter_map(|asked| asked.drawn.as_ref());
        open.chain(asked).map(|drawn| drawn.bytes).sum()
    }

    /// Whether `act` still has use: what it is about is there, in the latest tree of the run whose
    /// tree the person acted on. `taker` is the instance about to take it, `None` as it is queued.
    /// An act on what another run drew, or on the view file, is not asked it: the taker gave its
    /// trees knowing nothing of that act. One on a tree that was cleared, which the interface may
    /// show a little longer, has none: another version may have drawn it, whose names mean nothing
    /// to this one.
    pub(super) fn has_use(&self, act: &Happened, taker: Option<InstanceId>) -> bool {
        let (Some(did), Some(_)) = (&act.did, act.what.target()) else {
            return true;
        };
        let Some(open) = self.open.get(&act.surface).filter(|_| did.seen.is_some()) else {
            return false;
        };
        if did.run.is_some() && did.run <= self.over {
            return false;
        }
        let Some(run) = did
            .run
            .filter(|run| taker.is_none_or(|taker| taker == *run))
        else {
            return true;
        };
        let set = |bind: &Binding| self.values.is_on(bind);
        let drawn = open.drawn.as_ref();
        drawn.is_some_and(|drawn| drawn.run != run || act.what.fits(did.seen, &drawn.tree, set))
    }

    /// Drops what the interface did not open or take in time: the surface the plugin asked for,
    /// with what it drew there, and a move of the focus.
    pub(super) fn expire(&mut self, now: Monotonic) {
        self.asked = self.asked.take().filter(|asked| asked.gesture.live(now));
        self.focus = self.focus.take().filter(|focus| focus.gesture.live(now));
    }

    /// When [`Own::expire`] next drops something, if it holds anything that ends.
    pub(super) fn expires_at(&self) -> Option<Monotonic> {
        let asked = self.asked.iter().map(|asked| asked.gesture);
        let focus = self.focus.iter().map(|focus| focus.gesture);
        asked.chain(focus).map(Gesture::ends_at).min()
    }

    /// Closes `surface` and forgets what it holds. Whether it was in view.
    pub(super) fn close(&mut self, surface: &SurfaceName) -> bool {
        self.left.retain(|act| act.surface != *surface);
        self.focus = self.focus.take().filter(|focus| focus.surface != *surface);
        self.asked = self.asked.take().filter(|asked| asked.surface != *surface);
        self.open.remove(surface).is_some_and(|open| open.shown)
    }

    /// Whether it holds anything that a clearing takes away.
    pub(super) fn holds(&self) -> bool {
        let drawn = self.open.values().any(|open| open.drawn.is_some());
        let asks = self.asked.is_some() || self.focus.is_some();
        let waits = !self.left.is_empty() || !self.lost.is_empty();
        drawn || asks || waits || !self.values.is_empty()
    }

    /// Whether something in view may show what the plugin set: a surface. Nothing shows a status item
    /// yet; what does is to count here with the fields that the item binds, and those alone, or
    /// every value of a plugin that has one would wake the interface.
    fn sees(&self) -> bool {
        self.open.values().any(|open| open.shown)
    }

    /// Whether it holds something that the interface wants now
    /// ([`Broker::tells_interface`](super::Broker::tells_interface)).
    pub(super) fn tells(&self) -> bool {
        let shown = || self.open.values().filter(|open| open.shown);
        let fresh = |open: &Open| open.drawn.as_ref().is_some_and(|drawn| drawn.fresh);
        let closed = self.closed.values().any(|closing| !closing.told);
        let asks = self.asked.as_ref().is_some_and(|asked| !asked.taken);
        let focus = self.focus.as_ref().map(|focus| &focus.surface);
        let focus =
            focus.is_some_and(|surface| self.open.get(surface).is_some_and(|open| open.shown));
        let values = self.sees() && self.values.has_changed();
        closed || !self.lost_items.is_empty() || asks || focus || values || shown().any(fresh)
    }

    /// Adds what the interface has not taken, in the order to follow it: a move of the focus comes
    /// after the tree it is about. What was drawn and set out of view stays here, or each time that
    /// something in view changes the interface would work on what nobody looks at.
    pub(super) fn changes(
        &mut self,
        of: InstallationId,
        now: Monotonic,
        changes: &mut Vec<InterfaceChange>,
    ) {
        self.expire(now);
        let untold = self.closed.iter_mut().filter(|(_, closing)| !closing.told);
        let closed = untold.map(|(surface, closing)| {
            closing.told = true;
            (surface.clone(), closing.kind)
        });
        let items = std::mem::take(&mut self.lost_items).into_iter();
        let items = items.map(|item| (item, Capability::StatusItem));
        let closed = closed.chain(items);
        changes.extend(closed.map(|(surface, kind)| InterfaceChange::Closed {
            installation: of,
            surface,
            kind,
        }));
        if let Some(asked) = &mut self.asked
            && !std::mem::replace(&mut asked.taken, true)
        {
            changes.push(InterfaceChange::Show {
                installation: of,
                surface: asked.surface.clone(),
                act: asked.gesture.act,
                left_ms: asked.gesture.left(now),
            });
        }
        for (surface, open) in &mut self.open {
            if let Some(drawn) = open.drawn.as_mut().filter(|_| open.shown)
                && std::mem::take(&mut drawn.fresh)
            {
                changes.push(InterfaceChange::Tree {
                    installation: of,
                    surface: surface.clone(),
                    tree: Arc::clone(&drawn.tree),
                    run: drawn.run,
                    hears_from: drawn.hears_from,
                });
            }
        }
        let values = self.sees().then(|| self.values.changed());
        for (source, values) in values.unwrap_or_default() {
            changes.push(InterfaceChange::Values {
                installation: of,
                source,
                values,
            });
        }
        let Some(focus) = self.focus.take() else {
            return;
        };
        match self.open.get(&focus.surface).filter(|open| open.shown) {
            Some(open) => {
                let tree = open.drawn.as_ref().map(|drawn| &drawn.tree);
                if tree.is_some_and(|tree| tree.find(&focus.target).is_some()) {
                    changes.push(InterfaceChange::Focus {
                        installation: of,
                        surface: focus.surface,
                        target: focus.target,
                        act: focus.gesture.act,
                        left_ms: focus.gesture.left(now),
                    });
                }
            }
            // It waits for the surface the plugin asked for.
            None if self.awaited(&focus.surface, now) => self.focus = Some(focus),
            None => {}
        }
    }
}
