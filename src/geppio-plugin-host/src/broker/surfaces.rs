//! The surfaces of every installation: what the interface says and takes, what an instance takes,
//! what the host changes, and what a plugin asks. What one installation holds is `held.rs`'s.
//!
//! It decides nothing about authority: `interface.rs` does, and asks for each change of a plugin
//! with the permit of its request. The installation it acts for is the permit's caller, and a
//! permit for another kind of surface than the one it is about is refused.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use geppio_plugin_api::protocol::{DenyReason, InvalidReason, ReplyError, UiValues};
use geppio_plugin_api::view::{LongText, Target};
use geppio_plugin_api::{Budget, Capability, FieldName, Json, Name, Pointer, SurfaceName, limits};

use super::acts::{Gesture, Happened};
use super::held::{Asked, Closing, Drawing, Drawn, Focus, InterfaceChange, Open, Own};
use super::instance::InstanceId;
use super::registry::Edition;
use super::values::{Ungrown, Values};
use crate::authority::{Need, Permit};
use crate::identity::InstallationId;
use crate::service::caller_of;
use crate::time::Monotonic;

/// Where a surface is, as the interface says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Placement {
    /// In view.
    Shown,
    /// In view, where the interface only shows it: a run that goes on is told what it is told of one
    /// in view, and no other starts because of it before it is `Shown` again.
    Kept,
    /// Open and out of view: behind another tab, or in a window that is minimized.
    Hidden,
    /// Not open.
    Closed,
}

/// The refusal of a request for the member at `at`.
pub(super) fn invalid(at: Pointer) -> ReplyError {
    ReplyError::Invalid {
        reason: InvalidReason::Params,
        field: Some(at),
    }
}

/// Every installation's surfaces.
#[derive(Debug, Default)]
pub(crate) struct Surfaces {
    of: BTreeMap<InstallationId, Own>,
    /// The installations whose content no longer counts, or that are another edition of their
    /// plugin, until the interface knows.
    cleared: BTreeSet<InstallationId>,
    /// Those that were uninstalled, until the interface knows: the same plugin may be there again by
    /// then, with nothing of what was open.
    gone: BTreeSet<InstallationId>,
}

// ---- What the interface says --------------------------------------------------------------

impl Surfaces {
    /// `surface` of `installation`, of the kind `kind`, is now at `placement`: whether that brought
    /// it into view or took it out of view, which its plugin is told.
    pub(crate) fn place(
        &mut self,
        installation: InstallationId,
        (surface, kind): (&SurfaceName, Capability),
        placement: Placement,
        now: Monotonic,
    ) -> Option<bool> {
        let own = self.of.entry(installation).or_default();
        if placement == Placement::Closed {
            return own.close(surface).then_some(false);
        }
        let shown = matches!(placement, Placement::Shown | Placement::Kept);
        // One the plugin asked for opens with what it drew there meanwhile.
        let awaited = own.awaited(surface, now);
        let asked = own.asked.as_mut().filter(|_| awaited);
        let open = own.open.entry(surface.clone()).or_insert_with(|| Open {
            kind,
            shown: false,
            kept: false,
            drawn: asked.and_then(|asked| asked.drawn.take()),
        });
        let was = std::mem::replace(&mut open.shown, shown);
        // Out of view it stays as it was: what waits there starts nothing before it is shown.
        if shown {
            open.kept = placement == Placement::Kept;
        }
        // In view: what the plugin asked for is done, once the interface knows it asked.
        let done = |asked: &Asked| shown && asked.taken && asked.surface == *surface;
        own.asked = own.asked.take().filter(|asked| !done(asked));
        (shown != was).then_some(shown)
    }

    /// The interface says that `surface` of `installation` is closed: whether it answers so what
    /// the host closed, which it was told of.
    pub(crate) fn answered(&mut self, installation: InstallationId, surface: &SurfaceName) -> bool {
        let Some(own) = self.of.get_mut(&installation) else {
            return false;
        };
        let told = own.closed.get(surface).is_some_and(|closing| closing.told);
        told && own.closed.remove(surface).is_some()
    }

    /// The person did `act`: whether it goes to the plugin. Not when it is about a surface that is
    /// not open, or about nothing the latest tree there still has: nothing is lost with it, and it
    /// starts no plugin.
    pub(crate) fn acted(&mut self, installation: InstallationId, act: &Happened) -> bool {
        self.of.entry(installation).or_default().has_use(act, None)
    }

    /// The interface told of the act `number`, whatever becomes of it.
    pub(crate) fn known(&mut self, installation: InstallationId, number: u64) {
        if let Some(own) = self.of.get_mut(&installation) {
            own.known = own.known.max(number);
        }
    }

    /// Counts `n` events of `surface` as lost, for its next event to say.
    pub(crate) fn lost(&mut self, installation: InstallationId, surface: &SurfaceName, n: u64) {
        if n > 0 {
            let own = self.of.entry(installation).or_default();
            let count = own.lost.entry(surface.clone()).or_default();
            *count = count.saturating_add(n);
        }
    }

    /// Drops, at the host's tick, what the interface did not open or take in time.
    pub(crate) fn expire(&mut self, now: Monotonic) {
        for own in self.of.values_mut() {
            own.expire(now);
        }
    }

    /// When [`Surfaces::expire`] next has something to drop.
    pub(crate) fn next_due(&self) -> Option<Monotonic> {
        self.of.values().filter_map(Own::expires_at).min()
    }

    /// Whether [`Surfaces::changes`] has anything that the interface wants now
    /// ([`Broker::tells_interface`](super::Broker::tells_interface)).
    pub(crate) fn tells(&self) -> bool {
        let over = !self.gone.is_empty() || !self.cleared.is_empty();
        over || self.of.values().any(Own::tells)
    }

    /// Takes everything the plugins and the host changed since the last call, but for what is out
    /// of view: `edition` tells which one of its plugin an installation is now.
    pub(crate) fn changes(
        &mut self,
        now: Monotonic,
        edition: impl Fn(InstallationId) -> Option<Edition>,
    ) -> Vec<InterfaceChange> {
        // First what went, then what is there now, which may be the same plugin.
        let gone = std::mem::take(&mut self.gone).into_iter();
        let gone = gone.map(|installation| (installation, None));
        let cleared = std::mem::take(&mut self.cleared).into_iter();
        let cleared = cleared.map(|installation| (installation, edition(installation)));
        let told = gone.chain(cleared);
        let told = told.map(|(installation, edition)| InterfaceChange::Cleared {
            installation,
            edition,
        });
        let mut changes: Vec<InterfaceChange> = told.collect();
        for (installation, own) in &mut self.of {
            own.changes(*installation, now, &mut changes);
        }
        changes
    }
}

// ---- What the plugin takes ----------------------------------------------------------------

impl Surfaces {
    /// What an instance of `installation` that starts is told before anything else: each surface
    /// in view, then what the person did that the last one ended without taking.
    pub(crate) fn first(&mut self, installation: InstallationId) -> Vec<Happened> {
        let Some(own) = self.of.get_mut(&installation) else {
            return Vec::new();
        };
        own.rest = false;
        let waited = own.left.iter().find_map(|act| act.did);
        let next = own.known.saturating_add(1);
        own.hears_from = waited.map_or(next, |did| did.gesture.act);
        let shown = own.open.iter().filter(|(_, open)| open.shown);
        let shown = shown.map(|(surface, _)| Happened::visible(surface, true));
        let mut first: Vec<Happened> = shown.collect();
        first.append(&mut own.left);
        first
    }

    /// An instance of `installation` ended without taking `acts`: the next one is told of them.
    pub(crate) fn ended(&mut self, installation: InstallationId, acts: Vec<Happened>) {
        if !acts.is_empty() {
            self.of.entry(installation).or_default().left.extend(acts);
        }
    }

    /// Whether `act` still has use as `instance` takes it.
    pub(crate) fn has_use(
        &self,
        installation: InstallationId,
        act: &Happened,
        instance: InstanceId,
    ) -> bool {
        let own = self.of.get(&installation);
        own.is_some_and(|own| own.has_use(act, Some(instance)))
    }

    /// The instance of `installation` takes `happened`: how many of its surface were lost before.
    pub(crate) fn taken(&mut self, installation: InstallationId, happened: &Happened) -> u64 {
        let own = self.of.get_mut(&installation);
        let lost = own.and_then(|own| own.lost.remove(&happened.surface));
        lost.unwrap_or(0)
    }

    /// What the person did in `installation`'s surfaces that waits for an instance, for the tests.
    #[cfg(test)]
    pub(crate) fn left(&self, installation: InstallationId) -> &[Happened] {
        self.of.get(&installation).map_or(&[], |own| &own.left)
    }
}

// ---- What the host asks and changes -------------------------------------------------------

impl Surfaces {
    /// The surfaces of `installation` that are in view.
    pub(crate) fn shown(&self, installation: InstallationId) -> impl Iterator<Item = &SurfaceName> {
        let own = self.of.get(&installation).into_iter();
        let shown = own.flat_map(|own| &own.open).filter(|(_, open)| open.shown);
        shown.map(|(surface, _)| surface)
    }

    /// Whether `surface` of `installation` is open.
    pub(crate) fn is_open(&self, installation: InstallationId, surface: &SurfaceName) -> bool {
        let own = self.of.get(&installation);
        own.is_some_and(|own| own.open.contains_key(surface))
    }

    /// Whether `installation` needs an instance: a surface is in view or an act of the person
    /// waits for one, neither of them kept, and the person did not stop the last.
    pub(crate) fn wants(&self, installation: InstallationId) -> bool {
        let own = self.of.get(&installation).filter(|own| !own.rest);
        own.is_some_and(|own| {
            let waits = own.left.iter().any(|act| !own.keeps(&act.surface));
            waits || own.open.values().any(|open| open.shown && !open.kept)
        })
    }

    /// Whether nothing starts because of `surface` of `installation` now ([`Placement::Kept`]).
    pub(crate) fn keeps(&self, installation: InstallationId, surface: &SurfaceName) -> bool {
        let own = self.of.get(&installation);
        own.is_some_and(|own| own.keeps(surface))
    }

    /// Whether the interface still holds what the host closed: it did not answer for `surface` of
    /// `installation` yet, or did not hear that the plugin was uninstalled.
    pub(crate) fn closing(&self, installation: InstallationId, surface: &SurfaceName) -> bool {
        let own = self.of.get(&installation);
        self.gone.contains(&installation) || own.is_some_and(|own| own.closed.contains_key(surface))
    }

    /// The surfaces of `installation` that are open or asked for, each with the capability of its
    /// kind.
    pub(crate) fn places(&self, installation: InstallationId) -> Vec<(SurfaceName, Capability)> {
        let own = self.of.get(&installation).into_iter();
        let held = own.flat_map(|own| {
            let open = own.open.iter().map(|(surface, open)| (surface, open.kind));
            let asked = own.asked.iter().map(|asked| (&asked.surface, asked.kind));
            open.chain(asked)
        });
        held.map(|(surface, kind)| (surface.clone(), kind))
            .collect()
    }

    /// The installations something is held for.
    pub(crate) fn ids(&self) -> Vec<InstallationId> {
        self.of.keys().copied().collect()
    }

    /// Whether `installation` holds a surface or a move of the focus it asked for, for the tests.
    #[cfg(test)]
    pub(crate) fn asks(&self, installation: InstallationId) -> bool {
        let own = self.of.get(&installation);
        own.is_some_and(|own| own.asked.is_some() || own.focus.is_some())
    }

    /// The host closes `surface` of `installation`: whether it was in view.
    pub(crate) fn shut(&mut self, installation: InstallationId, surface: &SurfaceName) -> bool {
        let Some(own) = self.of.get_mut(&installation) else {
            return false;
        };
        if let Some(open) = own.open.get(surface) {
            let closing = Closing {
                kind: open.kind,
                told: false,
            };
            own.closed.insert(surface.clone(), closing);
        }
        own.close(surface)
    }

    /// The status items `installation` may have are now `items`: those it may have no more, which
    /// the interface is told of, and what the person did there leaves. One it may have again before
    /// the interface heard is as it was.
    pub(crate) fn keep_items(
        &mut self,
        installation: InstallationId,
        items: BTreeSet<SurfaceName>,
    ) -> Vec<SurfaceName> {
        if items.is_empty() && !self.of.contains_key(&installation) {
            return Vec::new();
        }
        let own = self.of.entry(installation).or_default();
        let lost: Vec<SurfaceName> = own.items.difference(&items).cloned().collect();
        own.left.retain(|act| !lost.contains(&act.surface));
        own.lost_items.extend(lost.iter().cloned());
        own.lost_items.retain(|item| !items.contains(item));
        own.items = items;
        lost
    }

    /// The person stopped `installation`: nothing starts it because of its surfaces, until they
    /// show one of it, act on it or start it.
    pub(crate) fn rest(&mut self, installation: InstallationId) {
        if let Some(own) = self.of.get_mut(&installation) {
            own.rest = true;
        }
    }

    /// The person lets `installation` run again.
    pub(crate) fn resume(&mut self, installation: InstallationId) {
        if let Some(own) = self.of.get_mut(&installation) {
            own.rest = false;
        }
    }

    /// What `installation` drew and set, and what waits for it, no longer counts. Where its
    /// surfaces are stays. The interface is told when there was anything.
    pub(crate) fn clear(&mut self, installation: InstallationId) {
        let Some(own) = self.of.get_mut(&installation).filter(|own| own.holds()) else {
            return;
        };
        for open in own.open.values_mut() {
            let run = open.drawn.take().map(|drawn| drawn.run);
            own.over = own.over.max(run);
        }
        own.values = Values::default();
        own.focus = None;
        own.asked = None;
        own.left.clear();
        own.lost.clear();
        self.cleared.insert(installation);
    }

    /// The policy refuses surfaces, and those of `installation` closed: what it set stays, unseen,
    /// and the interface is told of it again once they are allowed.
    pub(crate) fn hide(&mut self, installation: InstallationId) {
        if let Some(own) = self.of.get_mut(&installation) {
            own.lost.clear();
            if own.values.forgotten() {
                self.cleared.insert(installation);
            }
        }
    }

    /// `installation` is another edition of its plugin, which the interface has to know.
    pub(crate) fn renewed(&mut self, installation: InstallationId) {
        self.cleared.insert(installation);
    }

    /// `installation` is gone, with everything of it.
    pub(crate) fn forget(&mut self, installation: InstallationId) {
        self.of.remove(&installation);
        self.cleared.remove(&installation);
        self.gone.insert(installation);
    }
}

// ---- What the plugin asks: each check before the request is authorized, each change with its
// permit -------------------------------------------------------------------------------------

impl Surfaces {
    /// Whether `installation` may draw a tree of `bytes` in `surface` now: it is open, or the
    /// interface may still open it because the plugin asked, and its other trees leave room.
    pub(crate) fn may_render(
        &self,
        installation: InstallationId,
        surface: &SurfaceName,
        bytes: usize,
        now: Monotonic,
    ) -> Result<(), ReplyError> {
        let own = self.of.get(&installation);
        let own = own.filter(|own| own.takes(surface, now).is_some());
        let beside = own.ok_or(ReplyError::Unavailable)?.beside(surface);
        let fits = beside.saturating_add(bytes) <= limits::UI_TREES_BYTES;
        let refused = ReplyError::BudgetExceeded(Budget::UiTrees);
        fits.then_some(()).ok_or(refused)
    }

    /// `ui.render`: the latest tree of the surface. An equal one is not handed over again, but a
    /// run's first tree always is.
    pub(crate) fn render(
        &mut self,
        permit: Permit,
        surface: &SurfaceName,
        Drawing { tree, bytes, run }: Drawing,
        now: Monotonic,
    ) -> Result<Json, ReplyError> {
        let own = self.drawing(&permit, surface, now)?;
        let awaited = own.awaited(surface, now);
        // A run that started before its plugin had a surface hears every act there is.
        let hears_from = own.hears_from.max(1);
        let latest = match own.open.get_mut(surface) {
            Some(open) => &mut open.drawn,
            None => {
                let asked = own.asked.as_mut().filter(|_| awaited);
                &mut asked.ok_or(ReplyError::Unavailable)?.drawn
            }
        };
        let same = |drawn: &Drawn| drawn.run == run && *drawn.tree == tree;
        if !latest.as_ref().is_some_and(same) {
            *latest = Some(Drawn {
                tree: Arc::new(tree),
                bytes,
                run,
                hears_from,
                fresh: true,
            });
        }
        Ok(Json::null())
    }

    /// Whether `values` of `source` stay within `installation`'s limits.
    pub(crate) fn may_set(
        &self,
        installation: InstallationId,
        source: &Name,
        values: &UiValues,
    ) -> Result<(), ReplyError> {
        let fits = match self.of.get(&installation) {
            Some(own) => own.values.fits(source, values),
            None => Values::default().fits(source, values),
        };
        let refused = ReplyError::BudgetExceeded(Budget::UiValues);
        fits.then_some(()).ok_or(refused)
    }

    /// The text that the `piece` of `ui.append` makes in `installation`, or why it makes none
    /// ([`Values::grown`]).
    pub(super) fn grown(
        &self,
        installation: InstallationId,
        field: (&Name, &FieldName),
        piece: (usize, &LongText),
        most: usize,
    ) -> Result<LongText, Ungrown> {
        match self.of.get(&installation) {
            Some(own) => own.values.grown(field, piece, most),
            None => Values::default().grown(field, piece, most),
        }
    }

    /// `ui.values`, and `ui.append` with the whole text.
    pub(crate) fn set(
        &mut self,
        permit: Permit,
        source: &Name,
        values: UiValues,
    ) -> Result<Json, ReplyError> {
        let caller = caller_of(&permit, Capability::Surface)?;
        let own = self.of.entry(caller.id()).or_default();
        own.values.set(source, values);
        Ok(Json::null())
    }

    /// Whether `run`, of `installation`, may move the focus to `target` of `surface` now: while
    /// handling an act of the person, on a surface in view or asked to be, to a node of the latest
    /// tree it rendered there. A run that rendered none is not at fault: the surface may have
    /// closed and opened again meanwhile.
    pub(crate) fn may_focus(
        &self,
        installation: InstallationId,
        (surface, target): (&SurfaceName, &Target),
        run: InstanceId,
        gesture: Option<Gesture>,
        now: Monotonic,
    ) -> Result<(), ReplyError> {
        let own = self.of.get(&installation);
        let own = own.filter(|own| own.in_view(surface, now));
        let drawn = own.and_then(|own| own.drawn(surface, now));
        let drawn = drawn.filter(|drawn| drawn.run == run);
        let live = gesture.is_some_and(|gesture| gesture.live(now));
        let drawn = drawn.filter(|_| live).ok_or(ReplyError::Unavailable)?;
        let row = target.list().is_some() && target.row().is_none();
        let member = if row { "row" } else { "key" };
        match drawn.tree.find(target) {
            Some(_) => Ok(()),
            None => Err(invalid(Pointer::root().key(member))),
        }
    }

    /// `ui.focus`: the last one asked for counts.
    pub(crate) fn focus(
        &mut self,
        permit: Permit,
        surface: SurfaceName,
        target: Target,
        gesture: Option<Gesture>,
        now: Monotonic,
    ) -> Result<Json, ReplyError> {
        let gesture = gesture.ok_or(ReplyError::Unavailable)?;
        let own = self.drawing(&permit, &surface, now)?;
        own.focus = Some(Focus {
            surface,
            target,
            gesture,
        });
        Ok(Json::null())
    }

    /// Whether `installation` may bring a surface into view now: while handling an act of the
    /// person, later than the one it last did so for.
    pub(crate) fn may_show(
        &self,
        installation: InstallationId,
        gesture: Option<Gesture>,
        now: Monotonic,
    ) -> Result<(), ReplyError> {
        let showed = self.of.get(&installation).and_then(|own| own.showed);
        let new = |gesture: &Gesture| showed.is_none_or(|last| gesture.act > last);
        let gesture = gesture.filter(|gesture| gesture.live(now) && new(gesture));
        gesture.map(|_| ()).ok_or(ReplyError::Unavailable)
    }

    /// `ui.show`: `surface` is of the kind `permit` was given for. One that still waits to be opened
    /// keeps what was drawn there.
    pub(crate) fn show(
        &mut self,
        permit: Permit,
        surface: SurfaceName,
        gesture: Option<Gesture>,
        now: Monotonic,
    ) -> Result<Json, ReplyError> {
        let gesture = gesture.ok_or(ReplyError::Unavailable)?;
        let kind = match permit.need() {
            Need::Capability { capability, .. } => *capability,
            _ => return Err(ReplyError::Denied(DenyReason::NotDeclared)),
        };
        let own = self.of.entry(permit.caller().id()).or_default();
        own.showed = Some(gesture.act);
        let awaited = own.awaited(&surface, now);
        let earlier = own.asked.take().filter(|_| awaited);
        own.asked = Some(Asked {
            surface,
            kind,
            gesture,
            taken: false,
            drawn: earlier.and_then(|asked| asked.drawn),
        });
        Ok(Json::null())
    }

    /// The surfaces of the installation `permit` was given for, when `surface`, open or awaited, is
    /// of the kind it was given for.
    fn drawing(
        &mut self,
        permit: &Permit,
        surface: &SurfaceName,
        now: Monotonic,
    ) -> Result<&mut Own, ReplyError> {
        let own = self.of.get_mut(&permit.caller().id());
        let own = own.ok_or(ReplyError::Unavailable)?;
        let kind = own.takes(surface, now).ok_or(ReplyError::Unavailable)?;
        caller_of(permit, kind).map(|_| own)
    }
}
