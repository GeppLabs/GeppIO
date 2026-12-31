//! Generated steps of a person, of the interface and of two plugins that draw, against a small
//! model of who may see what and of what waits: surfaces placed and closed, acts that waited on
//! their way, plugins that sleep, fail, are slowed down, stopped, paused, updated and uninstalled
//! and installed again, text tables that come late, the policy refusing surfaces, the person taking
//! back what they allowed, and time moving. After every step:
//!
//! - what waits for a plugin is what the model says: each act that leaves is told, or gave its
//!   place to a later one that says all it said, or has no use any more in the tree its own run
//!   drew, or is the oldest of a full surface; that one, and no other, is counted as lost, and the
//!   next event of its surface says exactly how many there were;
//! - a plugin is told only what happened in an open surface of its own, or on its status item, in
//!   the order it happened, while it may run and have that surface; never of an act whose surface
//!   closed, whose tree was cleared since, or that was done on an earlier edition of the plugin;
//! - that a surface is in view it is told as it is at that moment, and once nothing waits for it,
//!   it knows where each of its surfaces is;
//! - what it asks is answered as the model says, however much it asks, though past its pace it
//!   takes nothing until it made up for that: it draws only in a surface that is open or that it
//!   was just allowed to ask for, and brings a surface into view or moves the focus only for an act
//!   it was told of, less than two seconds after the act, one surface for each act and none for an
//!   older one;
//! - what the interface has, once it looked, is the last tree the plugin rendered in each surface
//!   in view since it was last cleared, with the run that rendered it and the first act that run
//!   hears, later than all an earlier run was told; its latest values, when something of it is in
//!   view; none of either that came out of view; the last move of the focus
//!   it asked for, as soon as that surface is there; and nothing of a plugin reaches another's;
//! - the areas it shows, once it looked, are the open ones: it was told of each that the host closed,
//!   with its kind, and of each plugin that went, though that one is there again;
//! - a surface that its plugin may not have is not open, nor does it open before the interface
//!   answered that it closed;
//! - nothing panics.
//!
//! The runs count what is worth reaching ([`WORTH`]) and have to reach each many times.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use geppio_plugin_api::limits::{UI_ACT_MS, UI_ACTS};
use geppio_plugin_api::protocol::{Event, ReplyError, SourceValue, UiEvent, UiHappened};
use geppio_plugin_api::view::{NodeKey, Target};
use geppio_plugin_api::{Capability, FieldName, SurfaceName};
use serde_json::{Value, json};

use super::super::desk::*;
use super::super::*;
use super::follow;
use crate::authority::tests::Lcg;
use crate::broker::acts::Happened;
use crate::broker::waiting::Waiting;
use crate::broker::{
    Edition, EndCause, ITEM_BYTES, InterfaceChange, Placement, RESTART_WAITS_MS, Run as Running,
};
use crate::grant::Subject;

/// The two areas of each plugin, each with the capability of its kind.
const AREAS: [(&str, Capability); 2] = [
    ("agents", Capability::Panel),
    ("conversation", Capability::Widget),
];
/// The status item of each.
const STATUS: &str = "status";
/// The bytes of what each act that writes writes.
const TEXT: usize = 100;
/// The turns of a plugin that asks all the time: it asks in three of four.
const BUSY: usize = 200;
/// What a plugin asks for.
const DRAW: usize = 0;
const VALUES: usize = 1;
const FOCUS: usize = 2;
const SHOW: usize = 3;

/// What the runs have to reach, each of them so many times at least: about half of what they
/// reached as this was written.
const WORTH: [(&str, usize); 45] = [
    ("a move of the focus", 84),
    ("a permission taken back", 154),
    ("a place refused before it heard of the uninstall", 15),
    ("a place refused while it closes", 4),
    ("a status item closed", 158),
    ("a surface asked for", 259),
    ("a surface that opened with what was drawn before", 13),
    ("a tree", 1435),
    ("a tree before its surface opened", 126),
    ("a tree of a later run", 416),
    ("a tree that waits out of view", 504),
    ("an act in the place of another", 170),
    ("an act of no use any more", 24),
    ("an act of no use as it was done", 232),
    ("an act on a cleared tree", 6),
    ("an act on a plugin that went", 59),
    ("an act on an earlier edition", 550),
    ("an act that started a plugin", 419),
    ("an act that started nothing", 220),
    ("an act that was lost", 758),
    ("asked for an act that a later one overtook", 130),
    ("asked too late", 1622),
    ("asleep", 16),
    ("cleared", 523),
    ("closed by the host", 148),
    ("installed again before it looked", 130),
    ("knows where each is", 2503),
    ("past its pace", 1792),
    ("paused", 102),
    ("started again after a slow end", 15),
    ("started by the tick", 50),
    ("stopped", 96),
    ("surfaces refused by the policy", 106),
    ("suspended", 15),
    ("tables that came late", 69),
    ("told of a choice", 199),
    ("told of an act", 2223),
    ("told of an act on what an earlier run drew", 280),
    ("told of an act that waited for the next run", 235),
    ("told of an uninstall that took an area", 64),
    ("told of the status item", 905),
    ("told that acts were lost", 189),
    ("told where a surface is", 724),
    ("updated", 112),
    ("values told again once they were allowed", 11),
];

/// A surface of a plugin.
type Place = (InstallationId, SurfaceName);

/// An act of the person.
struct Did {
    place: Place,
    what: UiHappened,
    /// Until when it counts.
    until: Monotonic,
    /// The run whose tree it was done on, with the revision of that tree.
    on: Option<(InstanceId, u64)>,
    /// The run it was first given to.
    first: Option<InstanceId>,
    /// Nobody is to be told of it: its plugin could not run or have that surface, was another
    /// edition, or what it was done on closed or was cleared, then or since.
    over: bool,
}

/// A running plugin: the act it handles, the one it handled as it sent each request, and the
/// surfaces it was told are in view.
struct Side {
    guest: Guest,
    act: Option<u64>,
    asked: BTreeMap<RequestId, Option<u64>>,
    shown: BTreeSet<SurfaceName>,
}

/// The latest tree of a surface, as the plugin rendered it.
#[derive(Clone, Debug, PartialEq)]
struct Drawn {
    note: String,
    revision: u64,
    run: InstanceId,
}

/// The surface a plugin asked to bring into view.
struct Asked {
    surface: SurfaceName,
    act: u64,
    /// Whether the interface knows.
    taken: bool,
    /// What the plugin drew there before it opened.
    drawn: Option<Drawn>,
}

/// The last move of the focus a plugin asked for.
#[derive(Debug, PartialEq)]
struct Moved {
    surface: SurfaceName,
    target: Target,
    act: u64,
}

struct Run {
    broker: Broker<MemoryDisk>,
    now: Now,
    plugins: [InstallationId; 2],
    sides: BTreeMap<InstanceId, Side>,
    /// What the person allows.
    allowed: BTreeSet<(InstallationId, Capability)>,
    /// The hosting app refuses surfaces.
    refused: bool,
    /// The panel is in the manifest of each.
    panels: BTreeSet<InstallationId>,
    /// The text tables of each were given since its last update.
    tables: BTreeSet<InstallationId>,
    /// The open surfaces, and whether each is in view.
    open: BTreeMap<Place, bool>,
    /// Those of them that nothing starts because of.
    kept: BTreeSet<Place>,
    /// Those the host closed that the interface has not answered for, and whether it heard.
    closing: BTreeMap<Place, bool>,
    /// The plugins that may have their status item, and those that lost it since the interface
    /// looked.
    items: BTreeSet<InstallationId>,
    items_lost: BTreeSet<InstallationId>,
    /// Every act of the person: the first has the number 1.
    acts: Vec<Did>,
    /// The acts of each plugin that wait.
    waiting: BTreeMap<InstallationId, BTreeSet<u64>>,
    /// How many were lost in each surface since the last event there.
    lost: BTreeMap<Place, u64>,
    /// The last act each instance was told of, with whose it is.
    told: BTreeMap<InstanceId, (InstallationId, u64)>,
    /// The first act each instance was told of.
    heard: BTreeMap<InstanceId, u64>,
    /// The first act each instance hears, as its trees say.
    hears: BTreeMap<InstanceId, u64>,
    /// The last surface each asked for.
    asked: BTreeMap<InstallationId, Asked>,
    /// The act it was asked for.
    showed: BTreeMap<InstallationId, u64>,
    /// The last move of the focus each asked for that the interface did not hear of.
    moved: BTreeMap<InstallationId, Moved>,
    /// The last tree rendered in each open surface.
    drawn: BTreeMap<Place, Drawn>,
    /// The values each set, by field.
    values: BTreeMap<InstallationId, BTreeMap<FieldName, SourceValue>>,
    /// The last run of each whose trees were cleared.
    over: BTreeMap<InstallationId, InstanceId>,
    /// When a slow machine last ended a run of each.
    slowed: BTreeMap<InstallationId, Monotonic>,
    /// What the interface has: the trees, the values and the edition of each plugin, and which
    /// were updated since it looked.
    screens: BTreeMap<Place, Screen>,
    given: BTreeMap<InstallationId, BTreeMap<FieldName, SourceValue>>,
    editions: BTreeMap<InstallationId, Edition>,
    outdated: BTreeSet<InstallationId>,
    /// The areas it shows, and the plugins that were uninstalled since it looked.
    areas: BTreeSet<Place>,
    gone: BTreeSet<InstallationId>,
    /// Those whose values it forgot because the policy refused surfaces.
    hidden: BTreeSet<InstallationId>,
    seen: BTreeMap<&'static str, usize>,
}

fn manifest_of(plugin: usize, panel: bool) -> Manifest {
    let panels: &[&str] = if panel { &["agents"] } else { &[] };
    let surfaces: (&[&str], &[&str]) = (&["conversation"], panels);
    drawing(name_of(plugin), surfaces, json!([]), json!([]))
}

fn name_of(plugin: usize) -> &'static str {
    ["acme.agents", "acme.notes"][plugin]
}

fn installed(plugin: usize) -> crate::identity::Installation {
    installation(name_of(plugin), 7 + u8::from(plugin == 1))
}

fn field(name: &str) -> FieldName {
    FieldName::parse(name).unwrap()
}

/// What the plugins draw: [`board`], its text field and its list of the revision `revision`.
fn view(note: &str, revision: u64) -> Value {
    let mut view = board(note, revision);
    view["children"][3]["revision"] = json!(revision);
    view
}

/// What the person can do in an area: write in its text field, send that, press its button and
/// choose the row of its list. `text` is what they wrote.
fn deed(rng: &mut Lcg, text: &str) -> UiHappened {
    match rng.below(7) {
        0 | 1 => typed(text),
        2 | 3 => submitted(text),
        4 | 5 => click("send"),
        _ => UiHappened::Select {
            target: node("chats"),
            value: NodeKey::parse("c1").unwrap(),
        },
    }
}

impl Run {
    fn new() -> Run {
        let broker = Broker::new(setup(Policy::open()));
        let plugins = [0, 1].map(|plugin| installed(plugin).id());
        let mut run = Run {
            broker,
            now: now(),
            plugins,
            sides: BTreeMap::new(),
            allowed: BTreeSet::new(),
            refused: false,
            panels: BTreeSet::from(plugins),
            tables: BTreeSet::new(),
            open: BTreeMap::new(),
            kept: BTreeSet::new(),
            closing: BTreeMap::new(),
            items: BTreeSet::new(),
            items_lost: BTreeSet::new(),
            acts: Vec::new(),
            waiting: BTreeMap::new(),
            lost: BTreeMap::new(),
            told: BTreeMap::new(),
            heard: BTreeMap::new(),
            hears: BTreeMap::new(),
            asked: BTreeMap::new(),
            showed: BTreeMap::new(),
            moved: BTreeMap::new(),
            drawn: BTreeMap::new(),
            values: BTreeMap::new(),
            over: BTreeMap::new(),
            slowed: BTreeMap::new(),
            screens: BTreeMap::new(),
            given: BTreeMap::new(),
            editions: BTreeMap::new(),
            outdated: BTreeSet::from(plugins),
            areas: BTreeSet::new(),
            gone: BTreeSet::new(),
            hidden: BTreeSet::new(),
            seen: BTreeMap::new(),
        };
        for plugin in [0, 1] {
            let (one, manifest) = (installed(plugin), manifest_of(plugin, true));
            run.broker
                .install(one, manifest, Vec::new(), now())
                .unwrap();
            let id = plugins[plugin];
            run.give_tables(id);
            for kind in KINDS {
                run.allow(id, kind);
            }
        }
        run.recheck();
        run.look();
        run
    }

    fn saw(&mut self, what: &'static str) {
        *self.seen.entry(what).or_default() += 1;
    }

    /// Which of the two `installation` is, as it is written in what it draws.
    fn mark(&self, installation: InstallationId) -> String {
        let plugin = self.plugins.iter().position(|id| *id == installation);
        format!("<{}>", plugin.unwrap())
    }

    fn pick(&self, rng: &mut Lcg) -> (Place, Capability) {
        let (name, kind) = AREAS[rng.below(2)];
        ((self.plugins[rng.below(2)], surface(name)), kind)
    }

    // ---- The model: who may have what, and what no longer counts ----

    /// Whether the manifest of `of` has its surface of `kind`.
    fn has(&self, of: InstallationId, kind: Capability) -> bool {
        kind != Capability::Panel || self.panels.contains(&of)
    }

    /// Whether `of` may have surfaces of `kind`.
    fn may(&self, of: InstallationId, kind: Capability) -> bool {
        !self.refused && self.allowed.contains(&(of, kind))
    }

    /// What was drawn, asked for and done in the surfaces that `gone` picks no longer counts.
    fn forget(&mut self, gone: impl Fn(&Place) -> bool) {
        self.drawn.retain(|place, _| !gone(place));
        let asks = |of: &InstallationId, surface: &SurfaceName| gone(&(*of, surface.clone()));
        self.asked.retain(|of, asked| !asks(of, &asked.surface));
        self.moved.retain(|of, moved| !asks(of, &moved.surface));
        for did in &mut self.acts {
            did.over |= gone(&did.place);
        }
        let acts = &self.acts;
        for waiting in self.waiting.values_mut() {
            waiting.retain(|number| !gone(&acts[*number as usize - 1].place));
        }
    }

    /// What `of` drew was cleared, with all that waited for it: it was stopped, paused, suspended
    /// or updated.
    fn clear(&mut self, of: InstallationId) {
        let own = self.drawn.iter().filter(|((whose, _), _)| *whose == of);
        let last = own.map(|(_, drawn)| drawn.run).max();
        if let Some(run) = self.over.get(&of).copied().max(last) {
            self.over.insert(of, run);
        }
        self.forget(|(other, _)| *other == of);
        self.lost.retain(|(other, _), _| *other != of);
        self.values.remove(&of);
        self.hidden.remove(&of);
    }

    /// The surfaces that no plugin may have any more close, and the status items.
    fn recheck(&mut self) {
        for of in self.plugins {
            for (name, kind) in AREAS {
                let place = (of, surface(name));
                if !(self.has(of, kind) && self.may(of, kind)) {
                    self.forget(|other| *other == place);
                    if self.open.remove(&place).is_some() {
                        self.closing.insert(place, false);
                    }
                }
            }
            if self.may(of, Capability::StatusItem) {
                self.items_lost.remove(&of);
                self.items.insert(of);
            } else if self.items.remove(&of) {
                self.items_lost.insert(of);
                self.forget(|other| *other == (of, surface(STATUS)));
            }
        }
        if self.refused {
            self.lost.clear();
        }
    }

    /// The surface `place`, when its plugin asked for it and the act still counts.
    fn awaited(&self, place: &Place) -> Option<&Asked> {
        let asked = self.asked.get(&place.0)?;
        (asked.surface == place.1 && self.counts(asked.act)).then_some(asked)
    }

    /// Whether the button of `of` is off.
    fn off(&self, of: InstallationId) -> bool {
        let own = self.values.get(&of);
        own.and_then(|own| own.get(&field("busy"))) == Some(&SourceValue::Flag(true))
    }

    /// Whether the latest tree of its surface has use for `did` when `taker` comes to it, or, with
    /// none, as it is queued. Only the run that drew what the person acted on is asked: no other
    /// knew of that act as it drew.
    fn useful(&self, did: &Did, taker: Option<InstanceId>) -> bool {
        let Some((run, revision)) = did.on.filter(|(run, _)| taker.is_none_or(|by| by == *run))
        else {
            return true;
        };
        let Some(drawn) = self.drawn.get(&did.place) else {
            return false;
        };
        drawn.run != run
            || match did.what {
                UiHappened::Activate { .. } => !self.off(did.place.0),
                UiHappened::Submit { .. } => true,
                _ => drawn.revision == revision,
            }
    }

    /// The acts of `of` that wait, as the broker holds them.
    fn waits(&self, of: InstallationId) -> BTreeSet<u64> {
        let running = self.broker.instance_of(of);
        let outbox = running.map(|id| &self.broker.instances[&id].outbox);
        let queued = outbox.into_iter().flat_map(|outbox| outbox.iter());
        let queued = queued.filter_map(|item| match item {
            Waiting::Happened(happened) => Some(&**happened),
            _ => None,
        });
        let acts = queued.chain(self.broker.surfaces.left(of));
        acts.filter_map(|act| act.did.map(|did| did.gesture.act))
            .collect()
    }

    /// The acts of `of` that waited and do no more, the oldest first.
    fn left(&mut self, of: InstallationId) -> Vec<u64> {
        let waits = self.waits(of);
        let waiting = self.waiting.entry(of).or_default();
        let left = waiting.difference(&waits).copied().collect();
        waiting.retain(|number| waits.contains(number));
        left
    }

    // ---- The person and the interface ----

    /// The person does something in a surface, open or not, or on a status item; now and then more
    /// in a row than waits.
    fn act(&mut self, rng: &mut Lcg) {
        let (mut place, mut kind) = self.pick(rng);
        if rng.below(6) == 0 {
            (place.1, kind) = (surface(STATUS), Capability::StatusItem);
        }
        let times = if rng.below(40) == 0 { 2 * UI_ACTS } else { 1 };
        for _ in 0..times {
            self.act_in(&place, kind, rng);
        }
    }

    /// One act of the person in `place`, a surface of `kind`, some told late, some after others
    /// that were lost on the way.
    fn act_in(&mut self, place: &Place, kind: Capability, rng: &mut Lcg) {
        let of = place.0;
        // It shows nothing of a plugin it has not heard of.
        let Some(edition) = self.editions.get(&of).copied() else {
            return;
        };
        let ago_ms = [0, 0, 0, 500, 1_900, 2_500][rng.below(6)];
        let dropped = if rng.below(20) == 0 { 3 } else { 0 };
        let number = self.acts.len() as u64 + 1;
        let is_item = kind == Capability::StatusItem;
        let text = format!("{}{number}", self.mark(of));
        let what = if is_item {
            item()
        } else {
            deed(rng, &format!("{text:.<TEXT$}"))
        };
        let screen = self.screens.get(place).cloned();
        let screen = screen.unwrap_or_else(|| Screen::of_file(edition));
        if self.gone.contains(&of) && self.areas.contains(place) {
            self.saw("an act on a plugin that went");
        }
        // What the plugin is to hear of, and what of that is about something there.
        let runs = self.broker.run_state(of) == Some(Running::Enabled);
        let current = !self.outdated.contains(&of);
        let hears = runs && current && self.has(of, kind) && self.may(of, kind);
        let cleared = screen.run.is_some() && screen.run <= self.over.get(&of).copied();
        let there = is_item || self.open.contains_key(place);
        let revision = screen.tree.find(&node("draft")).unwrap().revision();
        let did = Did {
            place: place.clone(),
            what: what.clone(),
            until: self.now.monotonic.after(UI_ACT_MS.saturating_sub(ago_ms)),
            on: screen.run.zip(revision).filter(|_| !is_item),
            first: None,
            over: !hears || cleared || !there,
        };
        let useful = !did.over && self.useful(&did, None);
        // Nothing starts because of an act in a surface that is kept: without a run it is lost.
        let unheard = useful && self.kept.contains(place) && self.broker.instance_of(of).is_none();
        if unheard {
            *self.lost.entry(place.clone()).or_default() += 1;
            self.saw("an act that started nothing");
        } else {
            self.saw_act(&did, (current, cleared && there && hears));
        }
        let queued = useful && !unheard;
        self.acts.push(Did {
            over: did.over || unheard,
            ..did
        });
        if hears && dropped > 0 {
            *self.lost.entry(place.clone()).or_default() += dropped;
        }
        let act = screen.act(&what, number, ago_ms);
        let event = UiEvent {
            surface: place.1.clone(),
            what,
            dropped,
        };
        self.broker.happened(of, event, act, self.now);
        let first = self.broker.instance_of(of);
        assert!(!unheard || first.is_none(), "it starts nothing");
        self.acts[number as usize - 1].first = first;
        let left = self.left(of);
        assert!(queued || left.is_empty(), "{left:?} left for nothing");
        if queued {
            self.waiting.entry(of).or_default().insert(number);
        }
        for earlier in left {
            self.gave_way(earlier, number);
        }
    }

    /// Counts what `did` is an example of: one done while the plugin was `current` or not, or on a
    /// tree that was `cleared`.
    fn saw_act(&mut self, did: &Did, (current, cleared): (bool, bool)) {
        if !current {
            self.saw("an act on an earlier edition");
        } else if cleared {
            self.saw("an act on a cleared tree");
        } else if !did.over && !self.useful(did, None) {
            self.saw("an act of no use as it was done");
        } else if !did.over && self.broker.instance_of(did.place.0).is_none() {
            self.saw("an act that started a plugin");
        }
    }

    /// The act `earlier`, which waited, left as `number` came: that one took its place, or it was
    /// the oldest of a full surface and is lost.
    fn gave_way(&mut self, earlier: u64, number: u64) {
        let [old, new] = [earlier, number].map(|number| self.did(number));
        assert_eq!(old.place, new.place, "nothing of another surface leaves");
        let place = new.place.clone();
        // Nothing of the plugin's came between the two, or it would have jumped over that.
        let next = self.waiting[&place.0].range(earlier..).next();
        if new.what.replaces(&old.what) && next == Some(&number) {
            self.saw("an act in the place of another");
            return;
        }
        let there = self.waiting[&place.0].iter();
        let there: Vec<u64> = there
            .copied()
            .filter(|number| self.did(*number).place == place)
            .collect();
        assert_eq!(there.len(), UI_ACTS, "lost with room left");
        assert!(there.iter().all(|other| *other > earlier), "not the oldest");
        *self.lost.entry(place).or_default() += 1;
        self.saw("an act that was lost");
    }

    /// The interface places a surface.
    fn place(&mut self, rng: &mut Lcg) {
        let (place, kind) = self.pick(rng);
        let (shown, kept) = (Placement::Shown, Placement::Kept);
        let placement = [shown, shown, kept, Placement::Hidden, Placement::Closed][rng.below(5)];
        let ran = self.broker.instance_of(place.0);
        let placed = self.broker.place(place.0, &place.1, placement, self.now);
        if placement != shown {
            assert_eq!(self.broker.instance_of(place.0), ran, "{placement:?}");
        }
        let closes = placement == Placement::Closed;
        let known = self.open.contains_key(&place) || self.tables.contains(&place.0);
        let opens = known && self.has(place.0, kind) && self.may(place.0, kind);
        let closing = self.closing.get(&place).copied();
        let answers = closes && closing == Some(true);
        let taken = match placement {
            Placement::Closed => answers || self.has(place.0, kind),
            _ => opens && closing.is_none() && !self.gone.contains(&place.0),
        };
        assert_eq!(placed.is_ok(), taken, "{place:?} {placement:?}: {placed:?}");
        if !taken {
            assert!(!self.open.contains_key(&place), "{place:?}");
            if opens && self.gone.contains(&place.0) {
                self.saw("a place refused before it heard of the uninstall");
            } else if opens && !closes {
                self.saw("a place refused while it closes");
            }
        } else if answers {
            self.closing.remove(&place);
        } else if closes {
            // It keeps nothing of a surface it closed.
            self.forget(|other| *other == place);
            self.open.remove(&place);
            self.areas.remove(&place);
            self.screens.remove(&place);
        } else {
            // One that was open stays as it was when it goes out of view.
            let stays = placement == Placement::Hidden && self.open.contains_key(&place);
            if placement == kept {
                self.kept.insert(place.clone());
            } else if !stays {
                self.kept.remove(&place);
            }
            self.opens(place, placement != Placement::Hidden);
        }
    }

    /// `place` is open: when it was not, with what its plugin drew there since it asked for it.
    fn opens(&mut self, place: Place, shown: bool) {
        let drawn = self.awaited(&place).and_then(|asked| asked.drawn.clone());
        if let Some(drawn) = drawn.filter(|_| !self.open.contains_key(&place)) {
            self.drawn.insert(place.clone(), drawn);
            self.saw("a surface that opened with what was drawn before");
        }
        let asked = self.asked.get(&place.0);
        if shown && asked.is_some_and(|asked| asked.taken && asked.surface == place.1) {
            self.asked.remove(&place.0);
        }
        self.areas.insert(place.clone());
        self.open.insert(place, shown);
    }

    fn allow(&mut self, of: InstallationId, kind: Capability) {
        let give = Give::Capability {
            capability: kind,
            scope: None,
            lifetime: Lifetime::UntilRevoked,
        };
        if self.broker.give(of, give, self.now).is_ok() {
            self.allowed.insert((of, kind));
        }
    }

    fn give_tables(&mut self, of: InstallationId) {
        let edition = self.broker.edition(of).unwrap();
        let given = self.broker.set_texts(of, edition, Arc::new(texts()));
        given.unwrap();
        self.tables.insert(of);
    }

    /// One change of the host.
    fn change(&mut self, rng: &mut Lcg) {
        let plugin = rng.below(2);
        let of = self.plugins[plugin];
        let now = self.now;
        match rng.below(20) {
            0 => {
                self.broker.stop(of, now).unwrap();
                self.clear(of);
                self.saw("stopped");
            }
            1 => {
                self.broker.pause(of, now).unwrap();
                self.clear(of);
                self.saw("paused");
            }
            2 => self.update(plugin, rng),
            3 => {
                let refusing = Policy::open().denying(Capability::Surface);
                self.broker.set_policy(refusing, now);
                self.refused = true;
                self.saw("surfaces refused by the policy");
            }
            4..=6 => {
                self.broker.set_policy(Policy::open(), now);
                self.refused = false;
            }
            7 | 8 => {
                let kind = KINDS[rng.below(3)];
                let subject = Subject::Capability(kind);
                let revoked = self.broker.revoke(of, &subject, now).is_ok();
                assert_eq!(self.allowed.remove(&(of, kind)), revoked);
                if revoked {
                    self.saw("a permission taken back");
                }
            }
            9..=11 => {
                for kind in KINDS {
                    self.allow(of, kind);
                }
            }
            12..=14 => {
                self.broker.resume(of).unwrap();
                self.slowed.remove(&of);
            }
            15 | 16 => self.reinstall(plugin, rng),
            _ => {
                if !self.tables.contains(&of) {
                    self.give_tables(of);
                    self.saw("tables that came late");
                }
            }
        }
        self.recheck();
    }

    /// The plugin is updated, with its panel or without, its tables given at once or later.
    fn update(&mut self, plugin: usize, rng: &mut Lcg) {
        let (of, panel) = (self.plugins[plugin], rng.below(2) == 0);
        let (one, manifest) = (installed(plugin), manifest_of(plugin, panel));
        let updated = self.broker.update(of, one, manifest, Vec::new(), self.now);
        updated.unwrap();
        self.clear(of);
        self.is_new(of, panel, rng);
        self.saw("updated");
    }

    /// The plugin has another edition, its tables given at once or later.
    fn is_new(&mut self, of: InstallationId, panel: bool, rng: &mut Lcg) {
        self.outdated.insert(of);
        self.tables.remove(&of);
        if rng.below(2) == 0 {
            self.give_tables(of);
        }
        if panel {
            self.panels.insert(of);
        } else {
            self.panels.remove(&of);
        }
    }

    /// The plugin is uninstalled and installed again, now and then after the interface looked. The
    /// person allows it its surfaces anew, or does not yet.
    fn reinstall(&mut self, plugin: usize, rng: &mut Lcg) {
        let (of, panel) = (self.plugins[plugin], rng.below(4) > 0);
        let gone = self.broker.uninstall(of, DataChoice::Keep, self.now);
        gone.unwrap();
        self.clear(of);
        self.allowed.retain(|(whose, _)| *whose != of);
        self.open.retain(|(whose, _), _| *whose != of);
        self.closing.retain(|(whose, _), _| *whose != of);
        self.told.retain(|_, (whose, _)| *whose != of);
        self.items.remove(&of);
        self.items_lost.remove(&of);
        self.outdated.remove(&of);
        self.showed.remove(&of);
        self.slowed.remove(&of);
        self.over.remove(&of);
        self.gone.insert(of);
        if rng.below(3) == 0 {
            self.recheck();
            self.look();
        } else {
            self.saw("installed again before it looked");
        }
        let (one, manifest) = (installed(plugin), manifest_of(plugin, panel));
        let installed = self.broker.install(one, manifest, Vec::new(), self.now);
        installed.unwrap();
        self.is_new(of, panel, rng);
        if rng.below(3) > 0 {
            for kind in KINDS {
                self.allow(of, kind);
            }
        }
    }

    /// Some time passes, and the host's tick comes.
    fn pass(&mut self, rng: &mut Lcg) {
        let ms = [50, 300, 1_000, 40_000][rng.below(4)];
        self.now = self.now.after(ms);
        let ran = self.plugins.map(|of| self.broker.instance_of(of));
        self.broker.tick(self.now);
        for (of, ran) in self.plugins.into_iter().zip(ran) {
            if ran.is_none() && self.broker.instance_of(of).is_some() {
                assert!(self.wakes(of), "nothing asked for it");
                self.saw("started by the tick");
                let [_, wait] = RESTART_WAITS_MS;
                if let Some(slowed) = self.slowed.remove(&of) {
                    assert!(self.now.monotonic >= slowed.after(wait), "too soon");
                    self.saw("started again after a slow end");
                }
            }
            let end = self.broker.ends(of).last();
            let end = end.filter(|end| ran == Some(end.instance));
            if end.is_some_and(|end| end.cause == EndCause::Idle) {
                self.saw("asleep");
            }
        }
    }

    /// Whether something of `of` starts it by itself: a surface in view, or an act that waits, in one
    /// that is not kept.
    fn wakes(&self, of: InstallationId) -> bool {
        let shown = self.open.iter().filter(|(_, in_view)| **in_view);
        let shown = shown.map(|(place, _)| place);
        let waiting = self.waiting.get(&of).into_iter().flatten();
        let acted = waiting.map(|number| &self.did(*number).place);
        let mut all = shown.chain(acted).filter(|place| place.0 == of);
        all.any(|place| !self.kept.contains(place))
    }

    // ---- The plugins ----

    /// A running plugin takes some of what waits for it and asks for some things.
    fn take(&mut self, rng: &mut Lcg) {
        let live = self.broker.live();
        if live.is_empty() {
            return;
        }
        let id = live[rng.below(live.len())];
        let of = self.broker.installation_of(id).unwrap();
        let mut side = self.sides.remove(&id).unwrap_or_else(|| Side {
            guest: Guest { id, next: 0 },
            act: None,
            asked: BTreeMap::new(),
            shown: BTreeSet::new(),
        });
        match rng.below(30) {
            0 => {
                let ended = self.broker.dispatch(id, b"{}", self.now);
                assert_eq!(ended, Ok(Dispatched::Ended));
                if self.broker.run_state(of) == Some(Running::Suspended) {
                    self.clear(of);
                    self.saw("suspended");
                }
                return;
            }
            1 => {
                self.broker.end(id, EndCause::Slow, self.now);
                self.slowed.insert(of, self.now.monotonic);
                return;
            }
            _ => {}
        }
        // Now and then it asks for more at once than its pace allows.
        let turns = if rng.below(200) == 0 {
            BUSY
        } else {
            1 + rng.below(4)
        };
        for _ in 0..turns {
            let slowed = self.broker.throttled(id, self.now);
            let frame = side.guest.next(&mut self.broker, self.now);
            let mut left = self.left(of);
            match frame {
                None if slowed => self.saw("past its pace"),
                None => self.informed(of, &side),
                Some(ToGuest::Init(_)) => {
                    side.guest.send(&mut self.broker, &ToHost::Started);
                }
                Some(ToGuest::Event(Event::Ui(event))) => {
                    side.act = self.event(&mut side.shown, (id, of), event);
                    left.retain(|number| Some(*number) != side.act);
                }
                Some(ToGuest::Reply { id, .. }) => side.act = side.asked.remove(&id).unwrap(),
                Some(other) => panic!("nobody sent it {other:?}"),
            }
            for number in left {
                let useful = self.useful(self.did(number), Some(id));
                assert!(!useful, "{number} left untold");
                self.saw("an act of no use any more");
            }
            if rng.below(4) > 0 {
                self.ask(&mut side, of, rng);
            }
        }
        self.sides.insert(id, side);
    }

    /// Nothing waits for the instance `side` of `of`: it knows where each of its surfaces is.
    fn informed(&mut self, of: InstallationId, side: &Side) {
        for (name, _) in AREAS {
            let place = (of, surface(name));
            let in_view = self.open.get(&place) == Some(&true);
            assert_eq!(side.shown.contains(&place.1), in_view, "{name}");
        }
        self.saw("knows where each is");
    }

    /// Checks an event that `run`, of `of`, is told, and gives the act it is. `known` are the
    /// surfaces it was told are in view.
    fn event(
        &mut self,
        known: &mut BTreeSet<SurfaceName>,
        (run, of): (InstanceId, InstallationId),
        event: UiEvent,
    ) -> Option<u64> {
        assert_eq!(self.broker.run_state(of), Some(Running::Enabled));
        let place = (of, event.surface);
        let lost = self.lost.remove(&place).unwrap_or(0);
        assert_eq!(event.dropped, lost, "in {place:?}");
        if lost > 0 {
            self.saw("told that acts were lost");
        }
        let gesture = self.broker.instances[&run].slice.as_ref();
        let gesture = gesture.and_then(|slice| slice.gesture);
        if let UiHappened::Visible { shown: told } = event.what {
            assert_eq!(gesture, None);
            let shown = self.open.get(&place).copied();
            assert_eq!(told, shown.unwrap_or(false), "as it is now");
            if told {
                known.insert(place.1);
            } else {
                known.remove(&place.1);
            }
            self.saw("told where a surface is");
            return None;
        }
        let number = gesture.expect("an act of the person").act;
        for (_, earlier) in self.told_by(of) {
            assert!(earlier < number, "in order, and once");
        }
        let hears = self.hears.get(&run).copied();
        assert!(hears.is_none_or(|first| first <= number), "said by a tree");
        self.heard.entry(run).or_insert(number);
        let did = self.did(number);
        assert_eq!((&did.place, &did.what), (&place, &event.what), "another");
        assert!(!did.over, "it closed, or its tree was cleared");
        assert!(self.useful(did, Some(run)), "it has no use any more");
        let kinds = [
            (place.1.as_str() == STATUS).then_some("told of the status item"),
            matches!(did.what, UiHappened::Select { .. }).then_some("told of a choice"),
            did.on
                .is_some_and(|(on, _)| on != run)
                .then_some("told of an act on what an earlier run drew"),
            (did.first != Some(run)).then_some("told of an act that waited for the next run"),
            Some("told of an act"),
        ];
        for kind in kinds.into_iter().flatten() {
            self.saw(kind);
        }
        self.told.insert(run, (of, number));
        Some(number)
    }

    /// The last act each run of `of` was told.
    fn told_by(&self, of: InstallationId) -> impl Iterator<Item = (InstanceId, u64)> {
        let runs = self.told.iter().filter(move |(_, (whose, _))| *whose == of);
        runs.map(|(run, (_, act))| (*run, *act))
    }

    /// `of` asks for something while it handles an act, or something else.
    fn ask(&mut self, side: &mut Side, of: InstallationId, rng: &mut Lcg) {
        let (name, kind) = AREAS[rng.below(2)];
        let place = (of, surface(name));
        let pick = rng.below(4);
        let drawn = Drawn {
            note: format!("{}{}", self.mark(of), rng.below(3)),
            revision: u64::from(rng.below(4) == 0),
            run: side.guest.id,
        };
        let text = SourceValue::text(&drawn.note).unwrap();
        let sets = match rng.below(4) {
            0 => vec![("note", None)],
            1 => vec![("busy", Some(SourceValue::Flag(true)))],
            2 => vec![
                ("busy", Some(SourceValue::Flag(false))),
                ("note", Some(text)),
            ],
            _ => vec![("note", Some(text))],
        };
        let target = node(["draft", "send"][rng.below(2)]);
        let call = match pick {
            DRAW => render(name, view(&drawn.note, drawn.revision)),
            VALUES => values_of(sets.clone()),
            FOCUS => MethodCall::UiFocus {
                surface: place.1.clone(),
                target: target.clone(),
            },
            _ => show(name),
        };
        let expected = self.expected(side, pick, (&place, kind));
        let request = side.guest.request_at(&mut self.broker, call, self.now);
        side.asked.insert(request, side.act);
        let answer = self.answer(side.guest.id, request);
        assert_eq!(said(&answer), expected, "{pick} in {place:?}: {answer:?}");
        if answer.is_err() {
            self.refused(side.act, pick, &place);
            return;
        }
        let act = side.act;
        match pick {
            DRAW => self.rendered(place, drawn),
            VALUES => {
                let own = self.values.entry(of).or_default();
                for (name, value) in sets {
                    match value {
                        Some(value) => own.insert(field(name), value),
                        None => own.remove(&field(name)),
                    };
                }
            }
            FOCUS => {
                let moved = Moved {
                    surface: place.1,
                    target,
                    act: act.expect("only for an act of the person"),
                };
                self.moved.insert(of, moved);
            }
            _ => self.shows(place, act.expect("only for an act of the person")),
        }
    }

    /// Counts why a plugin that handles `act` was refused `pick` of `place`, when that is worth it.
    fn refused(&mut self, act: Option<u64>, pick: usize, place: &Place) {
        let Some(act) = act.filter(|_| pick >= FOCUS) else {
            return;
        };
        if !self.counts(act) {
            self.saw("asked too late");
        } else if pick == SHOW && self.showed.get(&place.0).is_some_and(|last| act < *last) {
            self.saw("asked for an act that a later one overtook");
        }
    }

    /// The plugin rendered `drawn` in `place`, open or asked for.
    fn rendered(&mut self, place: Place, drawn: Drawn) {
        if self.open.contains_key(&place) {
            self.drawn.insert(place, drawn);
            self.saw("a tree");
        } else {
            let asked = self.asked.get_mut(&place.0).expect("it asked for it");
            asked.drawn = Some(drawn);
            self.saw("a tree before its surface opened");
        }
    }

    /// The plugin asked for `place` for the act `act`. One that still waits to be opened keeps what
    /// was drawn there.
    fn shows(&mut self, place: Place, act: u64) {
        let drawn = self.awaited(&place).and_then(|asked| asked.drawn.clone());
        let asked = Asked {
            drawn: drawn.filter(|_| !self.open.contains_key(&place)),
            surface: place.1,
            act,
            taken: false,
        };
        self.asked.insert(place.0, asked);
        self.showed.insert(place.0, act);
    }

    /// What `side` is to be answered when it asks `pick` of `place`, a surface of its own of `kind`.
    fn expected(
        &self,
        side: &Side,
        pick: usize,
        (place, kind): (&Place, Capability),
    ) -> &'static str {
        let of = place.0;
        let has = self.has(of, kind);
        let denied = has && !self.allowed.contains(&(of, kind));
        if self.refused || (pick != VALUES && denied) {
            return "denied";
        }
        if pick != VALUES && !has {
            return "invalid";
        }
        let act = side.act.filter(|act| self.counts(*act));
        let (open, awaited) = (self.open.get(place).copied(), self.awaited(place));
        let drawn = match open {
            Some(_) => self.drawn.get(place),
            None => awaited.and_then(|asked| asked.drawn.as_ref()),
        };
        let done = match pick {
            DRAW => (open.is_some() || awaited.is_some()) && self.tables.contains(&of),
            VALUES => true,
            FOCUS => {
                let in_view = open == Some(true) || awaited.is_some();
                let own = drawn.is_some_and(|drawn| drawn.run == side.guest.id);
                in_view && own && act.is_some()
            }
            _ => act.is_some_and(|act| self.showed.get(&of).is_none_or(|last| act > *last)),
        };
        if done { "null" } else { "unavailable" }
    }

    /// What the broker answered to `request` of `run`: the last thing that waits for it.
    fn answer(&self, run: InstanceId, request: RequestId) -> Result<Json, ReplyError> {
        let waits = self.broker.instances[&run].outbox.iter().last();
        let Some(Waiting::Answer { bytes, .. }) = waits else {
            panic!("no answer: {waits:?}");
        };
        match ToGuest::decode(bytes).unwrap() {
            ToGuest::Reply { id, outcome } if id == request => outcome,
            other => panic!("not the answer: {other:?}"),
        }
    }

    // ---- What is checked ----

    /// The act `number`.
    fn did(&self, number: u64) -> &Did {
        &self.acts[number as usize - 1]
    }

    /// Whether the act `number` still counts.
    fn counts(&self, number: u64) -> bool {
        self.now.monotonic < self.did(number).until
    }

    /// For how long the act `number` still counts, in ms.
    fn act_left(&self, number: u64) -> u64 {
        self.did(number).until.since(self.now.monotonic)
    }

    /// The interface answers for the surfaces it heard were closed.
    fn answers(&mut self) {
        for (place, told) in self.closing.clone() {
            if told {
                let closed = Placement::Closed;
                let answered = self.broker.place(place.0, &place.1, closed, self.now);
                assert_eq!(answered, Ok(()), "{place:?}");
                self.closing.remove(&place);
            }
        }
    }

    /// The interface takes what changed, then has what the model says.
    fn look(&mut self) {
        for change in self.broker.interface_changes(self.now) {
            self.take_change(change);
        }
        assert!(self.gone.is_empty(), "it has to hear of each uninstall");
        assert!(self.outdated.is_empty(), "it has to hear of each edition");
        assert!(self.areas.iter().eq(self.open.keys()), "the open areas");
        assert!(self.items_lost.is_empty(), "and of each status item lost");
        assert!(self.closing.values().all(|told| *told), "and of each area");
        let mut asked = self.asked.values();
        let heard = asked.all(|asked| asked.taken || !self.counts(asked.act));
        assert!(heard, "it has to hear of what was asked for");
        let moved = std::mem::take(&mut self.moved).into_iter();
        let waits = moved.filter(|(of, moved)| {
            let place = (*of, moved.surface.clone());
            let in_view = self.open.get(&place) == Some(&true);
            let due = in_view && self.drawn.contains_key(&place);
            let counts = self.counts(moved.act);
            assert!(!(due && counts), "it has to hear of {moved:?}");
            counts && !in_view && self.awaited(&place).is_some()
        });
        self.moved = waits.collect();
        let mut late = 0;
        for (place, in_view) in &self.open {
            let shown = self.screens.get(place);
            let shown = shown.map(|screen| (Arc::clone(&screen.tree), screen.run));
            let drawn = self.drawn.get(place).map(|drawn| {
                let tree = Arc::new(tree(view(&drawn.note, drawn.revision)));
                (tree, Some(drawn.run))
            });
            if *in_view {
                assert_eq!(shown, drawn, "{place:?}");
            } else {
                late += usize::from(shown != drawn);
            }
        }
        for of in self.plugins {
            let has = self.given.get(&of).filter(|given| !given.is_empty());
            let held = self.values.get(&of).filter(|own| !own.is_empty());
            if self.refused || self.sees(of) {
                assert_eq!(has, held.filter(|_| !self.refused), "the values");
            }
        }
        for _ in 0..late {
            self.saw("a tree that waits out of view");
        }
    }

    /// Whether something of `of` in view may show what it set.
    fn sees(&self, of: InstallationId) -> bool {
        let mut open = self.open.iter();
        open.any(|((own, _), in_view)| *own == of && *in_view)
    }

    fn take_change(&mut self, change: InterfaceChange) {
        match change {
            InterfaceChange::Cleared {
                installation,
                edition: None,
            } => {
                assert!(self.gone.remove(&installation), "nobody uninstalled it");
                let shows = self.areas.len();
                self.areas.retain(|(of, _)| *of != installation);
                if self.areas.len() < shows {
                    self.saw("told of an uninstall that took an area");
                }
                self.screens.retain(|(of, _), _| *of != installation);
                self.given.remove(&installation);
                self.editions.remove(&installation);
            }
            InterfaceChange::Cleared {
                installation,
                edition,
            } => {
                assert!(!self.gone.contains(&installation), "that it went is first");
                assert_eq!(edition, self.broker.edition(installation));
                let edition = edition.expect("each is installed");
                if self.editions.insert(installation, edition) != Some(edition) {
                    assert!(self.outdated.remove(&installation), "nobody updated it");
                }
                self.screens.retain(|(of, _), _| *of != installation);
                let given = self.given.remove(&installation).unwrap_or_default();
                let holds = self.values.get(&installation);
                let holds = holds.is_some_and(|own| !own.is_empty());
                if self.refused && holds && !given.is_empty() {
                    self.hidden.insert(installation);
                }
                self.saw("cleared");
            }
            InterfaceChange::Closed {
                installation,
                surface,
                kind,
            } => self.take_closed((installation, surface), kind),
            InterfaceChange::Show {
                installation,
                surface,
                act,
                left_ms,
            } => {
                assert_eq!(left_ms, self.act_left(act), "until its end");
                assert!(self.counts(act));
                let asked = self.asked.get_mut(&installation).expect("it asked");
                assert_eq!((&asked.surface, asked.act), (&surface, act), "the last");
                assert!(!std::mem::replace(&mut asked.taken, true), "once");
                self.saw("a surface asked for");
            }
            InterfaceChange::Tree {
                installation,
                surface,
                tree,
                run,
                hears_from,
            } => {
                assert!(tree.canonical_json().contains(&self.mark(installation)));
                let screen = Screen {
                    tree,
                    run: Some(run),
                    edition: self.editions[&installation],
                };
                self.take_tree((installation, surface), screen, (run, hears_from));
            }
            InterfaceChange::Values {
                installation,
                values,
                ..
            } => {
                assert!(self.sees(installation), "nothing in view may show one");
                let given = self.given.entry(installation).or_default();
                for (name, value) in values {
                    match value {
                        Some(value) => given.insert(name, value),
                        None => Some(given.remove(&name).expect("it had one")),
                    };
                }
                if self.hidden.remove(&installation) {
                    self.saw("values told again once they were allowed");
                }
            }
            InterfaceChange::Focus {
                installation,
                surface,
                target,
                act,
                left_ms,
            } => {
                assert_eq!(left_ms, self.act_left(act), "until its end");
                let place = (installation, surface.clone());
                assert_eq!(self.open.get(&place), Some(&true), "in view");
                assert!(self.screens[&place].tree.find(&target).is_some());
                assert!(self.counts(act));
                let moved = Moved {
                    surface,
                    target,
                    act,
                };
                assert_eq!(self.moved.remove(&installation), Some(moved), "the last");
                self.saw("a move of the focus");
            }
        }
    }

    /// The interface hears that the host closed `place`, a surface of `kind`.
    fn take_closed(&mut self, place: Place, kind: Capability) {
        let of_area = AREAS.iter().find(|(name, _)| *name == place.1.as_str());
        let expected = of_area.map_or(Capability::StatusItem, |(_, kind)| *kind);
        assert_eq!(kind, expected, "{place:?}");
        if kind == Capability::StatusItem {
            assert!(self.items_lost.remove(&place.0), "nobody took it away");
            self.saw("a status item closed");
            return;
        }
        let told = self.closing.get_mut(&place).expect("nobody closed it");
        assert!(!std::mem::replace(told, true), "once");
        self.areas.remove(&place);
        self.screens.remove(&place);
        self.saw("closed by the host");
    }

    /// The interface hears of the tree on `screen`, which `run` drew in `place`.
    fn take_tree(&mut self, place: Place, screen: Screen, (run, hears_from): (InstanceId, u64)) {
        assert_eq!(self.open.get(&place), Some(&true), "in view");
        let earlier = self.told_by(place.0).filter(|(told, _)| *told < run);
        let earlier = earlier.map(|(_, act)| act).max();
        let told = earlier.is_some_and(|act| act >= hears_from);
        assert!(!told, "told to another");
        let heard = self.heard.get(&run).copied();
        let missed = heard.is_some_and(|act| act < hears_from);
        assert!(!missed, "told to this one");
        assert!(hears_from <= self.acts.len() as u64 + 1, "none is later");
        let first = *self.hears.entry(run).or_insert(hears_from);
        assert_eq!(first, hears_from, "the same with each of its trees");
        if earlier.is_some() {
            self.saw("a tree of a later run");
        }
        self.screens.insert(place, screen);
    }

    /// What waits for each plugin is what the model says, and bounded: its acts and one `visible`
    /// for each surface.
    fn bounded(&self) {
        for of in self.plugins {
            let expected = self.waiting.get(&of).cloned().unwrap_or_default();
            assert_eq!(self.waits(of), expected);
            for name in [STATUS, "agents", "conversation"] {
                let there = expected.iter().map(|number| self.did(*number));
                let there = there.filter(|did| did.place.1.as_str() == name);
                assert!(there.count() <= UI_ACTS, "{name}");
            }
            let own = ITEM_BYTES + size_of::<Happened>();
            let act = "conversation".len() + "draft".len() + TEXT + own;
            assert!(self.broker.acts_bytes(of) <= expected.len() * act);
        }
        for instance in self.broker.instances.values() {
            let told = instance.outbox.iter().filter_map(|item| match item {
                Waiting::Happened(happened) if happened.did.is_none() => Some(&happened.surface),
                _ => None,
            });
            let told: Vec<_> = told.collect();
            let surfaces: BTreeSet<_> = told.iter().collect();
            assert_eq!(told.len(), surfaces.len(), "one for each surface");
        }
    }
}

/// The kind of `answer`, one within the budgets.
fn said(answer: &Result<Json, ReplyError>) -> &'static str {
    match answer {
        Ok(_) => "null",
        Err(ReplyError::Denied(_)) => "denied",
        Err(ReplyError::Invalid { .. }) => "invalid",
        Err(ReplyError::Unavailable) => "unavailable",
        Err(_) => "another",
    }
}

#[test]
fn generated_steps_keep_every_surface_to_its_plugin_and_every_act_to_its_time() {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for seed in 0..64u64 {
        let mut run = Run::new();
        follow(seed, 1_000, |rng| {
            match rng.below(16) {
                0..=4 => run.act(rng),
                5 | 6 => run.place(rng),
                7 => run.change(rng),
                8 => run.pass(rng),
                9 | 10 => {
                    // What it heard last it answers now, or some steps later.
                    if rng.below(3) > 0 {
                        run.answers();
                    }
                    run.look();
                }
                _ => run.take(rng),
            }
            run.bounded();
        });
        for (what, times) in run.seen {
            *seen.entry(what).or_default() += times;
        }
    }
    let too_few = WORTH.iter().filter(|(what, least)| {
        let times = seen.get(what).copied().unwrap_or(0);
        times < *least
    });
    let too_few: Vec<_> = too_few.collect();
    let unsaid = seen
        .keys()
        .filter(|what| WORTH.iter().all(|one| one.0 != **what));
    let unsaid: Vec<_> = unsaid.collect();
    assert!(too_few.is_empty() && unsaid.is_empty(), "{seen:#?}");
}
