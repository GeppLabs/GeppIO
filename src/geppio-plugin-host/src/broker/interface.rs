//! The interface's side of the broker, through [`Control`](crate::Control): where each surface is,
//! what the person did there, and what the plugins changed; and the plugins' five requests of it.
//! What is held is `surfaces.rs`'s, and what a gesture is `acts.rs`'s.
//!
//! **The interface never waits for a plugin and a plugin never meets the interface.** What the
//! person does waits in the queue of the plugin's instance, in the order of everything else there,
//! until its next turn; what a plugin draws waits, only the latest of it, until the interface takes
//! it.
//!
//! **Authority.** The hosting app allows surfaces or not (`ui.surface`, which every plugin holds),
//! and the person allows a plugin each kind of them (`ui.widget`, `ui.panel`, `status.item`). A
//! surface is open, and a plugin draws in it, moves the focus there, shows it and is told of it,
//! only while both hold, asked again each time. One that is no longer allowed closes, the status
//! item with them, and what the person did there leaves ([`Broker::recheck_surfaces`]): with each
//! change of the grants, of the policy or of the manifest, and at the next tick when a grant for
//! once was spent. An event carries no chain: the person acts, not another plugin.
//!
//! **An edition.** What the interface says about a plugin's own files (its text tables, an act on a
//! view file) waits on its way while the plugin may be updated, so it comes back with the
//! [`Edition`] the interface was told, and one about an earlier edition does nothing.
//!
//! **A request** passes, in this order: the authority, as for any request; that the surface is one
//! of the caller's own manifest, which is the only place its name is looked up; that it is open
//! (`ui.render`) or in view (`ui.focus`); the gesture (`ui.focus`, `ui.show`); then what it holds,
//! and a tree is read only then, as long as those read in one delivery are not more than a plugin
//! may show. So is the text that a piece goes on (`ui.append`) made anew only then, as long as
//! those of one delivery are not more than [`limits::UI_APPENDED_BYTES`]. Drawing where nobody
//! looks and asking too late are no fault of the plugin: they are answered `unavailable`.

use std::collections::BTreeSet;
use std::sync::Arc;

use geppio_fs::Disk;
use geppio_plugin_api::contribute::{StatusItem, check_label};
use geppio_plugin_api::protocol::{
    DenyReason, Event, LogLevel, Render, ReplyError, SourceValue, StartReason, ToGuest, UiEvent,
    UiHappened, UiValues,
};
use geppio_plugin_api::view::{LongText, Target};
use geppio_plugin_api::{
    Budget, Capability, FieldName, Json, Locale, Manifest, ManifestProblem, Name, PluginText,
    Pointer, SurfaceName, Texts, Tree, level, limits,
};

use super::Broker;
use super::acts::{Act, Gesture, Happened};
use super::chain::Chain;
use super::dispatch::need_of;
use super::held::{Drawing, InterfaceChange};
use super::instance::{Handling, InstanceId};
use super::registry::{Edition, Run};
use super::surfaces::{Placement, invalid};
use super::values::Ungrown;
use super::waiting::Outbox;
use crate::authority::Permit;
use crate::error::HostError;
use crate::identity::InstallationId;
use crate::time::{Monotonic, Now};

/// The capability of `name`'s kind, when it is a widget, a panel or a status item of `manifest`: no
/// two of these have one name.
fn kind_of(manifest: &Manifest, name: &SurfaceName) -> Option<Capability> {
    let contributions = manifest.contributions();
    let mut widgets = contributions.widgets().iter();
    let mut panels = contributions.panels().iter();
    let mut items = contributions.status_items().iter();
    if widgets.any(|widget| widget.name() == name) {
        Some(Capability::Widget)
    } else if panels.any(|panel| panel.name() == name) {
        Some(Capability::Panel)
    } else if items.any(|item| item.name() == name) {
        Some(Capability::StatusItem)
    } else {
        None
    }
}

/// The same for what opens and takes a tree, which a status item does not.
fn area_of(manifest: &Manifest, name: &SurfaceName) -> Option<Capability> {
    kind_of(manifest, name).filter(|kind| *kind != Capability::StatusItem)
}

/// What `values` of `source` would show in a status item of `manifest` that may not stand there: its
/// field, and what is wrong. A value stands where the item's text does, among the host's own
/// labels, so it keeps the same rule, asked each time it is set. One that is no text counts there
/// as not set.
fn bad_label<'m>(
    manifest: &'m Manifest,
    source: &Name,
    values: &UiValues,
) -> Option<(&'m FieldName, &'static str)> {
    let items = manifest.contributions().status_items().iter();
    let bound = items.filter_map(StatusItem::bind);
    for bind in bound.filter(|bind| bind.source() == source) {
        if let Some(Some(SourceValue::Text(text))) = values.get(bind.field())
            && let Err(problem) = check_label(text.raw())
        {
            let why = match problem {
                ManifestProblem::Text(problem) => problem.name(),
                problem => problem.name(),
            };
            return Some((bind.field(), why));
        }
    }
    None
}

// ---- What the interface says --------------------------------------------------------------

impl<D: Disk> Broker<D> {
    /// `surface`, a widget or a panel of `installation`'s manifest, is now at `placement`.
    /// One that comes into view starts the plugin when it runs no instance; a running one is told
    /// when a surface came into view or left it. Saying the same twice changes nothing.
    ///
    /// Refused for a surface the manifest does not have, for one that would open before the
    /// plugin's text tables were given ([`HostError::NoTexts`]), where the policy
    /// ([`HostError::Policy`]) or the person ([`HostError::NoGrant`]) does not allow it, and from
    /// when the host closed it until the interface, told so ([`InterfaceChange::Closed`]), answers
    /// that it is closed ([`HostError::Closing`]): what it says meanwhile is about what it showed
    /// before. So it is, without an answer, from an uninstall until the interface was told of it.
    /// Closing is never refused for one the manifest has, nor as that answer.
    pub fn place(
        &mut self,
        installation: InstallationId,
        surface: &SurfaceName,
        placement: Placement,
        now: Now,
    ) -> Result<(), HostError> {
        let plugin = self.registry.get(installation).ok_or(HostError::Unknown)?;
        if placement == Placement::Closed && self.surfaces.answered(installation, surface) {
            return Ok(());
        }
        let kind = area_of(&plugin.manifest, surface).ok_or(HostError::NotDeclared)?;
        if placement != Placement::Closed {
            if plugin.texts.is_none() && !self.surfaces.is_open(installation, surface) {
                return Err(HostError::NoTexts);
            }
            if !self.policy.allows(Capability::Surface) || !self.policy.allows(kind) {
                return Err(HostError::Policy);
            }
            if !self.allows(installation, kind, now) {
                return Err(HostError::NoGrant);
            }
            if self.surfaces.closing(installation, surface) {
                return Err(HostError::Closing);
            }
        }
        let at = (surface, kind);
        let surfaces = &mut self.surfaces;
        let told = surfaces.place(installation, at, placement, now.monotonic);
        self.moved(installation, surface, placement == Placement::Closed, told);
        if told == Some(true) && !self.surfaces.keeps(installation, surface) {
            self.activate(installation, StartReason::Demand, now);
        }
        Ok(())
    }

    /// The person did `event` in a surface of `installation`, or on its status item: `act` says
    /// which act, how long ago, in which tree and of which edition of the plugin. It waits for the
    /// plugin, which is started when it runs no instance; in a surface that is kept
    /// ([`Placement::Kept`]) nothing is, and the act is lost. Nothing happens when the plugin was
    /// updated since, when it may not run or have that surface, when the surface is not open, or
    /// when the latest tree has no use for it any more ([`UiHappened::fits`]). `event.dropped` is
    /// what the interface lost on the way here.
    pub fn happened(&mut self, installation: InstallationId, event: UiEvent, act: Act, now: Now) {
        self.queue_act(installation, event, &act, now);
        // Only now: the one that starts the plugin is the first its run hears.
        self.surfaces.known(installation, act.number);
    }

    fn queue_act(&mut self, installation: InstallationId, event: UiEvent, act: &Act, now: Now) {
        let Some(plugin) = self.registry.get(installation) else {
            return;
        };
        let kind = kind_of(&plugin.manifest, &event.surface);
        let status_item = kind == Some(Capability::StatusItem);
        // An act names a node, except one on the status item. A `visible` comes from `place`.
        let act_of_a_person = event.what.by_person();
        let well_placed = status_item == event.what.target().is_none();
        let known = level::available(event.what.kind().spec().since, plugin.manifest.level());
        let runs = plugin.run == Run::Enabled;
        let runs_one = plugin.instance.is_some();
        let current = act.edition == plugin.edition;
        let taken = act_of_a_person && well_placed && known && runs && current;
        if !taken || !kind.is_some_and(|kind| self.allows(installation, kind, now)) {
            return;
        }
        let UiEvent {
            surface,
            what,
            dropped,
        } = event;
        self.surfaces.lost(installation, &surface, dropped);
        let happened = Happened::act(surface.clone(), what, act, now.monotonic);
        if !self.surfaces.acted(installation, &happened) {
            return;
        }
        if !runs_one && self.surfaces.keeps(installation, &surface) {
            return self.surfaces.lost(installation, &surface, 1);
        }
        if let Some(plugin) = self.registry.get_mut(installation) {
            plugin.slow_ends = 0;
        }
        self.activate(installation, StartReason::Demand, now);
        let lost = self.outbox(installation, |outbox| outbox.act(happened));
        self.surfaces
            .lost(installation, &surface, lost.unwrap_or_default());
    }

    /// Takes everything the plugins and the host changed since the last call, in the order to
    /// follow it, but for what a plugin drew and set out of view.
    pub fn interface_changes(&mut self, now: Now) -> Vec<InterfaceChange> {
        let registry = &self.registry;
        let edition = |of| registry.get(of).map(|plugin| plugin.edition);
        self.surfaces.changes(now.monotonic, edition)
    }

    /// Whether [`Broker::interface_changes`] has anything that the interface wants now: that content
    /// is over, that a surface closed, one to bring into view, or something for a surface in view.
    /// What a plugin draws and sets out of view waits here, where only the latest of it is kept,
    /// until a surface is in view.
    pub fn tells_interface(&self) -> bool {
        self.surfaces.tells()
    }

    /// Which edition of its plugin `installation` is now, as [`InterfaceChange::Cleared`] tells it.
    pub fn edition(&self, installation: InstallationId) -> Option<Edition> {
        self.registry.get(installation).map(|plugin| plugin.edition)
    }

    /// The text tables of `installation`, read from the files the manifest of this `edition` of its
    /// plugin names: the application gives them after an installation and after each update, before
    /// it opens a surface; those of another edition are refused ([`HostError::Outdated`]). A tree
    /// that names a text they do not have is refused, and before them every tree is: a run that an
    /// update started meanwhile is told once more of each surface in view, to draw it again.
    pub fn set_texts(
        &mut self,
        installation: InstallationId,
        edition: Edition,
        texts: Arc<Texts>,
    ) -> Result<(), HostError> {
        let plugin = self.registry.get_mut(installation);
        let plugin = plugin.ok_or(HostError::Unknown)?;
        if plugin.edition != edition {
            return Err(HostError::Outdated);
        }
        let earlier = plugin.texts.replace(texts);
        if earlier.is_none() {
            let shown: Vec<SurfaceName> = self.surfaces.shown(installation).cloned().collect();
            for surface in shown {
                self.outbox(installation, |outbox| outbox.tell_again(&surface));
            }
        }
        Ok(())
    }

    /// The interface's language is now `locale`: the instances that start from here on are told.
    /// The running ones go on as they are, since ending them would end the work they have under
    /// way; the texts of their tables are the interface's to resolve.
    pub fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
    }
}

// ---- What the host decides ----------------------------------------------------------------

impl<D: Disk> Broker<D> {
    /// Whether `installation` may have surfaces of `kind` now (decided, nothing spent).
    fn allows(&self, installation: InstallationId, kind: Capability, now: Now) -> bool {
        self.policy.allows(Capability::Surface) && self.may_use(installation, kind, now).is_some()
    }

    /// `f` of the outbox of `installation`'s running instance, if it has one.
    fn outbox<T>(
        &mut self,
        installation: InstallationId,
        f: impl FnOnce(&mut Outbox) -> T,
    ) -> Option<T> {
        let running = self.registry.get(installation)?.instance?;
        let current = self.instances.get_mut(&running)?;
        Some(f(&mut current.outbox))
    }

    /// `surface` moved, for `installation`'s running instance: what the person did in one that
    /// `closed` leaves, and it is `told` that one came into view or left it.
    fn moved(
        &mut self,
        installation: InstallationId,
        surface: &SurfaceName,
        closed: bool,
        told: Option<bool>,
    ) {
        self.outbox(installation, |outbox| {
            if closed {
                outbox.forget_acts(surface);
            }
            if let Some(shown) = told {
                outbox.tell(surface, shown);
            }
        });
    }

    /// Closes every surface, status items included, that its plugin may no longer have or that its
    /// manifest no longer has, and while the policy refuses surfaces hides what the plugins set (see
    /// the module documentation). It also looks which plugins may have widgets
    /// ([`Standing::widgets`](super::Standing::widgets)).
    pub(super) fn recheck_surfaces(&mut self, now: Now) {
        for installation in self.registry.ids() {
            let widgets = self.allows(installation, Capability::Widget, now);
            if let Some(plugin) = self.registry.get_mut(installation) {
                plugin.widgets = widgets;
            }
        }
        self.recheck_items(now);
        for installation in self.surfaces.ids() {
            for (surface, kind) in self.surfaces.places(installation) {
                let plugin = self.registry.get(installation);
                let has = plugin.is_some_and(|p| kind_of(&p.manifest, &surface) == Some(kind));
                if !has || !self.allows(installation, kind, now) {
                    let told = self.surfaces.shut(installation, &surface).then_some(false);
                    self.moved(installation, &surface, true, told);
                }
            }
            if !self.policy.allows(Capability::Surface) {
                self.surfaces.hide(installation);
            }
        }
    }

    /// The same for the status items: no one opens them, so each plugin that has one is asked.
    fn recheck_items(&mut self, now: Now) {
        for installation in self.registry.ids() {
            let Some(plugin) = self.registry.get(installation) else {
                continue;
            };
            let items = plugin.manifest.contributions().status_items().iter();
            let mut items: BTreeSet<SurfaceName> = items.map(|item| item.name().clone()).collect();
            if !items.is_empty() && !self.allows(installation, Capability::StatusItem, now) {
                items.clear();
            }
            for lost in self.surfaces.keep_items(installation, items) {
                self.moved(installation, &lost, true, None);
            }
        }
    }

    /// Starts every plugin whose instance ended (a failure, a slow machine, a budget taken away, an
    /// update) while a surface of it is in view, so that no surface stays with what an ended
    /// instance drew, or with an act the instance did not take. Its failures suspend it as any
    /// other's, and nothing starts one the person stopped.
    pub(super) fn wake_wanted(&mut self, now: Now) {
        for installation in self.surfaces.ids() {
            let due = self.wakes_at(installation);
            if due.is_some_and(|due| due <= now.monotonic) {
                self.activate(installation, StartReason::Demand, now);
            }
        }
    }

    /// From when on the tick starts `installation` because of its surfaces: `None` while it runs,
    /// may not run, or nothing there wants it. It is due at once but after a failure or a slow end.
    pub(super) fn wakes_at(&self, installation: InstallationId) -> Option<Monotonic> {
        let plugin = self.registry.get(installation)?;
        let starts = plugin.run == Run::Enabled && plugin.instance.is_none();
        if !starts || !self.surfaces.wants(installation) {
            return None;
        }
        Some(plugin.rests_until().unwrap_or(Monotonic::ORIGIN))
    }

    /// `instance` takes `happened`, authorized as it is taken: `None` when it has no use any more
    /// or its plugin may not have the surface. That one left the view is always told: it is how a
    /// plugin learns that a surface is no longer its own.
    pub(super) fn deliver_happened(
        &mut self,
        instance: InstanceId,
        happened: Happened,
        now: Now,
    ) -> Option<ToGuest> {
        let installation = self.installation_of(instance)?;
        if !self.surfaces.has_use(installation, &happened, instance) {
            return None;
        }
        let left = matches!(happened.what, UiHappened::Visible { shown: false });
        if !left && !self.spend(installation, &happened.surface, now) {
            return None;
        }
        let dropped = self.surfaces.taken(installation, &happened);
        let current = self.instances.get_mut(&instance)?;
        let gesture = happened.did.map(|did| did.gesture);
        current.begin(Chain::new(), Handling::Interface, gesture);
        current.active = now.monotonic;
        Some(ToGuest::Event(Event::Ui(UiEvent {
            surface: happened.surface,
            what: happened.what,
            dropped,
        })))
    }

    /// Whether `installation` may be told of `surface`, its status item included, authorized as a
    /// request about it would be.
    fn spend(&mut self, installation: InstallationId, surface: &SurfaceName, now: Now) -> bool {
        let Some(plugin) = self.registry.get(installation) else {
            return false;
        };
        let kind = kind_of(&plugin.manifest, surface);
        self.policy.allows(Capability::Surface)
            && kind.is_some_and(|kind| self.permit_for(installation, kind, now).is_ok())
    }
}

// ---- What a plugin asks -------------------------------------------------------------------

impl<D: Disk> Broker<D> {
    /// The gate of a request about `surface`: the permission of that surface's own kind, with
    /// surfaces allowed at all; that it is a widget or a panel of the caller's own manifest; then
    /// `more`. Any other name is asked with `ui.surface` alone, and refused.
    fn gate_surface(
        &mut self,
        instance: InstanceId,
        surface: &SurfaceName,
        now: Now,
        more: impl FnOnce(&Self, InstallationId) -> Result<(), ReplyError>,
    ) -> Result<Permit, ReplyError> {
        let caller = self.installation_of(instance);
        let caller = caller.ok_or(ReplyError::Unavailable)?;
        let plugin = self.registry.get(caller).ok_or(ReplyError::Unavailable)?;
        let kind = area_of(&plugin.manifest, surface);
        let (need, about) = need_of(kind.unwrap_or(Capability::Surface));
        self.gate(instance, need, about, now, |broker| {
            if kind.is_none() {
                return Err(invalid(Pointer::root().key("surface")));
            }
            if !broker.policy.allows(Capability::Surface) {
                return Err(ReplyError::Denied(DenyReason::Policy));
            }
            more(broker, caller)
        })
    }

    /// The gesture of what `instance` is handling.
    fn gesture(&self, instance: InstanceId) -> Option<Gesture> {
        let current = self.instances.get(&instance)?;
        current.slice.as_ref()?.gesture
    }

    /// Whether `caller`'s tables have every text `tree` names.
    fn known_texts(&self, caller: InstallationId, tree: &Tree) -> Result<(), ReplyError> {
        let plugin = self.registry.get(caller);
        let texts = plugin.and_then(|plugin| plugin.texts.as_ref());
        match tree.unknown_text(texts.ok_or(ReplyError::Unavailable)?) {
            None => Ok(()),
            Some(at) => Err(invalid(Pointer::root().key("tree").join(&at))),
        }
    }

    /// `ui.render`, in a request of `bytes` bytes. Its tree is read once the surface may be drawn
    /// and there is room for it, and while what the instance had read since it last took a frame
    /// is no more than a plugin may show: it would only draw over itself, and reading costs more
    /// than writing. What is wrong in it is for its author: the answer says only where.
    pub(super) fn ui_render(
        &mut self,
        instance: InstanceId,
        render: &Render,
        bytes: usize,
        now: Now,
    ) -> Result<Json, ReplyError> {
        let surface = render.surface();
        let current = self.instances.get(&instance);
        let after = current.map_or(0, |one| one.trees).saturating_add(bytes);
        let (mut read, mut wrong, mut reads) = (None, None, false);
        let permit = self.gate_surface(instance, surface, now, |broker, caller| {
            let surfaces = &broker.surfaces;
            surfaces.may_render(caller, surface, bytes, now.monotonic)?;
            if after > limits::UI_TREES_BYTES {
                return Err(ReplyError::BudgetExceeded(Budget::UiTrees));
            }
            reads = true;
            let tree = render.tree().map_err(|(error, problem)| {
                wrong = problem.map(|problem| problem.name());
                error
            })?;
            let known = broker.known_texts(caller, &tree);
            known.inspect_err(|_| wrong = Some("TextMissing"))?;
            read = Some(tree);
            Ok(())
        });
        if let Some(current) = self.instances.get_mut(&instance).filter(|_| reads) {
            current.trees = after;
        }
        self.explain(instance, "ui.render", (&permit, wrong), now);
        let (permit, tree) = (permit?, read.ok_or(ReplyError::Unavailable)?);
        let drawing = Drawing {
            tree,
            bytes,
            run: instance,
        };
        self.surfaces
            .render(permit, surface, drawing, now.monotonic)
    }

    /// `ui.values`.
    pub(super) fn ui_values(
        &mut self,
        instance: InstanceId,
        source: &Name,
        values: UiValues,
        now: Now,
    ) -> Result<Json, ReplyError> {
        let place = |field: &FieldName| Pointer::root().key("values").key(field.as_str());
        let request = ("ui.values", source);
        self.sets(instance, request, |_, _| Ok(values), place, now)
    }

    /// `ui.append`. The whole text is made here, and from here on it is a value like any other: it
    /// passes each rule that one of `ui.values` does. What the pieces since the instance last took
    /// a frame made is no more than [`limits::UI_APPENDED_BYTES`]: a script that sends letter after
    /// letter would keep the host copying.
    pub(super) fn ui_append(
        &mut self,
        instance: InstanceId,
        (source, field): (&Name, FieldName),
        piece: (usize, &LongText),
        now: Now,
    ) -> Result<Json, ReplyError> {
        let mut made = self.instances.get(&instance).map_or(0, |one| one.texts);
        let grown = |broker: &Self, caller| {
            let most = limits::UI_APPENDED_BYTES.saturating_sub(made);
            let surfaces = &broker.surfaces;
            let text = surfaces.grown(caller, (source, &field), piece, most)?;
            if piece.1.units() > 0 {
                made += text.raw().len();
            }
            let text = Some(SourceValue::Text(text));
            Ok(UiValues::from([(field, text)]))
        };
        let place = |_: &FieldName| Pointer::root().key("text");
        let set = self.sets(instance, ("ui.append", source), grown, place, now);
        if let Some(current) = self.instances.get_mut(&instance) {
            current.texts = made;
        }
        set
    }

    /// Sets the values of `source` that `make` gives in the turn of the gate, where the request of
    /// `method` may still be refused: as `make` says, a member and what is wrong in it; at the
    /// `place` of a field that a status item may not show; or for want of room.
    fn sets(
        &mut self,
        instance: InstanceId,
        (method, source): (&str, &Name),
        make: impl FnOnce(&Self, InstallationId) -> Result<UiValues, Ungrown>,
        place: impl FnOnce(&FieldName) -> Pointer,
        now: Now,
    ) -> Result<Json, ReplyError> {
        let caller = self.installation_of(instance);
        let caller = caller.ok_or(ReplyError::Unavailable)?;
        let (need, about) = need_of(Capability::Surface);
        let (mut made, mut wrong) = (None, None);
        let permit = self.gate(instance, need, about, now, |broker| {
            let plugin = broker.registry.get(caller);
            let manifest = &plugin.ok_or(ReplyError::Unavailable)?.manifest;
            let mut refuse = |at: Pointer, why: &'static str| {
                wrong = Some(why);
                invalid(at)
            };
            let values = make(broker, caller).map_err(|ungrown| match ungrown {
                Ungrown::Wrong(at, why) => refuse(Pointer::root().key(at), why),
                Ungrown::NoRoom => ReplyError::BudgetExceeded(Budget::UiValues),
            })?;
            if let Some((field, why)) = bad_label(manifest, source, &values) {
                return Err(refuse(place(field), why));
            }
            broker.surfaces.may_set(caller, source, &values)?;
            made = Some(values);
            Ok(())
        });
        self.explain(instance, method, (&permit, wrong), now);
        let (permit, values) = (permit?, made.ok_or(ReplyError::Unavailable)?);
        self.surfaces.set(permit, source, values)
    }

    /// `ui.focus`.
    pub(super) fn ui_focus(
        &mut self,
        instance: InstanceId,
        surface: SurfaceName,
        target: Target,
        now: Now,
    ) -> Result<Json, ReplyError> {
        let gesture = self.gesture(instance);
        let permit = self.gate_surface(instance, &surface, now, |broker, caller| {
            let at = (&surface, &target);
            let surfaces = &broker.surfaces;
            surfaces.may_focus(caller, at, instance, gesture, now.monotonic)
        })?;
        self.surfaces
            .focus(permit, surface, target, gesture, now.monotonic)
    }

    /// `ui.show`.
    pub(super) fn ui_show(
        &mut self,
        instance: InstanceId,
        surface: SurfaceName,
        now: Now,
    ) -> Result<Json, ReplyError> {
        let gesture = self.gesture(instance);
        let permit = self.gate_surface(instance, &surface, now, |broker, caller| {
            broker.surfaces.may_show(caller, gesture, now.monotonic)
        })?;
        self.surfaces.show(permit, surface, gesture, now.monotonic)
    }

    /// Writes in the plugin's own log what was `wrong` in a request of `method`, when something
    /// was: its answer says only where, and a plugin that does not wait for it would see nothing at
    /// all. That is a fixed name, and the place holds only names of the contract, numbers and names
    /// of the plugin's fields, which are letters, digits and hyphens. It is a line as the plugin's
    /// own are: past their rate, or under a policy that refuses `log`, it is not written.
    fn explain(
        &mut self,
        instance: InstanceId,
        method: &str,
        (permit, wrong): (&Result<Permit, ReplyError>, Option<&str>),
        now: Now,
    ) {
        let Err(ReplyError::Invalid {
            field: Some(at), ..
        }) = permit
        else {
            return;
        };
        let line = wrong.map(|wrong| format!("{method} {at}: {wrong}"));
        if let Some(line) = line.and_then(|line| PluginText::new(&line, limits::LOG_UNITS)) {
            self.log_line(instance, LogLevel::Warn, line, now);
        }
    }
}
