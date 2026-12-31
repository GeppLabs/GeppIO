//! What the window keeps of each plugin and of each of its areas: what it was told last, what it
//! told, and what is on its way to be drawn.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use geppio_plugin_api::protocol::UiValues;
use geppio_plugin_api::{Name, SurfaceName, Tree};
use geppio_plugin_host::broker::{Edition, InstanceId, Placement};
use geppio_plugin_ui::{Readers, Reads, Run, Surface, Values};
use gpui::{App, BackgroundExecutor, SharedString};

use super::files::{Files, ReadView};
use super::pace::Pace;

/// What nothing shows any more. To let go of a large tree takes time that is not the interface's,
/// so what leaves the record is gathered here and goes to another thread, one batch for each report.
#[derive(Default)]
pub(super) struct Left(Vec<Box<dyn Send>>);

impl Left {
    pub(super) fn add<T: Send + 'static>(&mut self, what: T) {
        self.0.push(Box::new(what));
    }

    /// Lets go of all of it on a thread of `executor`.
    pub(super) fn go(&mut self, executor: &BackgroundExecutor) {
        if !self.0.is_empty() {
            let left = std::mem::take(&mut self.0);
            executor.spawn(async move { drop(left) }).detach();
        }
    }
}

/// How far a plugin's text tables are on their way to the plugins' thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Given {
    /// They are to be sent once they are read.
    #[default]
    Waits,
    /// They were sent, or refused: another edition of the plugin is told of soon.
    Sent,
}

/// A plugin, as the window has it.
#[derive(Default)]
pub(super) struct Owner {
    /// Which edition of it the host told of last; `None` while no host has it.
    pub(super) edition: Option<Edition>,
    /// The files of that edition, once they are read, and whether they are being read.
    pub(super) files: Option<Files>,
    pub(super) awaited: bool,
    pub(super) texts: Given,
    /// What the plugin set, as its areas draw it.
    pub(super) values: Arc<Values>,
    /// What it set since: the last value of each field. The next preparation takes all of it, and
    /// each is short work for the processor alone. What comes meanwhile is bounded by how fast a
    /// plugin may ask, and by what the host keeps of it at a time.
    pub(super) changes: BTreeMap<Name, UiValues>,
    /// How often that goes: one for all its areas.
    pace: Pace,
    /// What reads the texts that its trees show with a format, but while a turn has it; and whether
    /// something of them is left for the next turn, or was let go of.
    readers: Readers,
    is_behind: bool,
    /// Its areas, those that the window closed and the host does not know of yet with them.
    pub(super) areas: BTreeMap<SurfaceName, Area>,
    /// The areas whose latest tree waits to be prepared, the one that waits longest first.
    pub(super) waiting: VecDeque<SurfaceName>,
    /// The areas whose view files are to be read, in this order, and whether one is being read: one
    /// at a time, so that however many areas open the disk takes one thread for each plugin.
    pub(super) unread: VecDeque<SurfaceName>,
    pub(super) reading: bool,
    /// The surfaces that the host closed, until it has the answer; and whether that is on its way.
    pub(super) closed: BTreeMap<SurfaceName, bool>,
}

/// A tree to show, and the run that gave it.
#[derive(Clone)]
pub(super) struct Latest {
    pub(super) tree: Arc<Tree>,
    pub(super) run: Run,
}

/// The view file of an area.
#[derive(Default)]
pub(super) enum View {
    /// The area did not need it since it opened.
    #[default]
    Unread,
    /// It is to be read, or is being read.
    Asked,
    /// As it was read; `None` when the plugin has none.
    Read(Option<Arc<Tree>>),
}

/// Whose tree the person acted on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Saw {
    /// The view file.
    File,
    /// This run of the plugin.
    Run(InstanceId),
    /// A run from before the last two that drew here: what it drew is not on screen.
    Earlier,
}

/// An area of a plugin.
pub(super) struct Area {
    /// The id that its elements start with. It is made of a number of its own, never of a name that
    /// a plugin gives: two of them may give the same.
    pub(super) id: SharedString,
    /// Where the window has it.
    pub(super) wanted: Placement,
    /// Where the host knows it to be.
    pub(super) told: Placement,
    /// Whether a placement of it is on its way.
    pub(super) going: bool,
    /// It opened again before the host heard that the window had closed it, and the host is to hear
    /// that first: it has what was drawn there, which is gone here, and would not hand it over once
    /// more.
    pub(super) closing: bool,
    /// The host refused the last one: nothing is said again before something that may change that.
    pub(super) refused: bool,
    /// What draws it: there is one while the area is open and the files of its plugin are read. It
    /// is of one edition of the plugin.
    pub(super) surface: Option<Surface>,
    /// The latest tree, prepared or not.
    pub(super) latest: Option<Latest>,
    /// How often the plugin draws here, and whether the latest tree counts in that: its first one
    /// does not, nor its view file, nor the same tree in another language.
    pace: Pace,
    is_paced: bool,
    /// Its view file, for as long as it is open.
    pub(super) view: View,
    /// How many trees came, the view file each time that it shows again among them, and which of
    /// them shows.
    pub(super) came: u64,
    pub(super) shown: u64,
    /// What the last tree that was prepared shows of what its plugin set, with a format.
    pub(super) reads: Reads,
    /// The last two runs whose trees came, the later first: one of them drew what is on screen.
    runs: [Option<InstanceId>; 2],
    /// What the person did here that the plugin was never told of.
    pub(super) lost: u64,
}

impl Area {
    pub(super) fn new(id: SharedString) -> Area {
        Area {
            id,
            wanted: Placement::Closed,
            told: Placement::Closed,
            going: false,
            closing: false,
            refused: false,
            surface: None,
            latest: None,
            pace: Pace::default(),
            is_paced: false,
            view: View::Unread,
            came: 0,
            shown: 0,
            reads: Reads::default(),
            runs: [None; 2],
            lost: 0,
        }
    }

    /// `latest` is what it shows once it is prepared, in the place of what was not prepared yet.
    pub(super) fn takes(&mut self, latest: Latest, by: Option<InstanceId>, left: &mut Left) {
        // While it has a view file to show no run drew here.
        self.is_paced = self.runs[0].is_some();
        if by.is_some() && self.runs[0] != by {
            self.runs = [by, self.runs[0]];
        }
        self.came += 1;
        if let Some(before) = self.latest.replace(latest) {
            left.add(before.tree);
        }
    }

    /// Nothing that a run drew here counts any more: the area is empty.
    pub(super) fn empties(&mut self, left: &mut Left, cx: &mut App) {
        self.runs = [None; 2];
        self.shown = self.came;
        self.reads = Reads::default();
        if let Some(latest) = self.latest.take() {
            left.add(latest.tree);
        }
        if let Some(surface) = &self.surface {
            surface.show(None, cx);
        }
    }

    /// Nothing draws it any more.
    pub(super) fn ends(&mut self, left: &mut Left, cx: &mut App) {
        self.empties(left, cx);
        if let View::Read(view) = std::mem::take(&mut self.view) {
            left.add(view);
        }
        self.lost = 0;
        if let Some(surface) = self.surface.take() {
            surface.set(Arc::default(), cx);
        }
    }

    /// The host knows it to be at `placement`.
    pub(super) fn is_told(&mut self, placement: Placement) {
        self.told = placement;
        if placement == Placement::Closed {
            self.closing = false;
        }
    }

    /// How long after `now` its latest tree may be prepared.
    fn waits(&self, now: Instant) -> Duration {
        if self.is_paced {
            self.pace.waits(now)
        } else {
            Duration::ZERO
        }
    }

    /// Its latest tree is prepared from `now` on.
    pub(super) fn goes(&mut self, now: Instant) {
        if std::mem::take(&mut self.is_paced) {
            self.pace.goes(now);
        }
    }

    /// Where the host is to hear that it is next, if that is not on its way.
    pub(super) fn next(&self) -> Option<Placement> {
        let next = if self.closing {
            Placement::Closed
        } else {
            self.wanted
        };
        (next != self.told && !self.going && !self.refused).then_some(next)
    }

    /// Whose tree it is that the run of the number `run` gave.
    pub(super) fn saw(&self, run: u64) -> Saw {
        if run == Run::FILE.number {
            return Saw::File;
        }
        let mut runs = self.runs.iter().flatten();
        let own = runs.find(|own| own.number() == run);
        own.map_or(Saw::Earlier, |own| Saw::Run(*own))
    }
}

impl Owner {
    /// Something changed that may give a refused placement another answer.
    pub(super) fn retries(&mut self) {
        for area in self.areas.values_mut() {
            area.refused = false;
        }
    }

    /// The latest tree of `surface` waits to be prepared.
    pub(super) fn waits_for(&mut self, surface: &SurfaceName) {
        if !self.waiting.contains(surface) {
            self.waiting.push_back(surface.clone());
        }
    }

    /// How long after `now` it has a turn: nothing when it has one at once, and `None` when nothing
    /// waits.
    pub(super) fn waits(&self, now: Instant) -> Option<Duration> {
        if self.is_behind {
            return Some(Duration::ZERO);
        }
        self.waits_to_bring(now)
    }

    /// Whether a turn at `now` may have something that it drew or set.
    pub(super) fn brings(&self, now: Instant) -> bool {
        self.waits_to_bring(now) == Some(Duration::ZERO)
    }

    /// How long after `now` something of it may be prepared: nothing when it may at once, and `None`
    /// when nothing waits. What was set and the trees go together: all of its trees wait until what was
    /// set may go, or one would be there before the values that it shows; and that waits until the first
    /// of the trees may go.
    fn waits_to_bring(&self, now: Instant) -> Option<Duration> {
        let trees = self.waiting.iter().filter_map(|own| self.areas.get(own));
        let values = (!self.changes.is_empty()).then(|| self.pace.waits(now));
        trees.map(|area| area.waits(now)).min().max(values)
    }

    /// Whether the latest tree of `surface` waits, and for nothing but its turn.
    pub(super) fn may_draw(&self, surface: &SurfaceName, now: Instant) -> bool {
        let area = self.areas.get(surface);
        let area = area.filter(|_| self.waiting.contains(surface));
        area.is_some_and(|area| area.waits(now).is_zero())
    }

    /// Takes what it set since, to be worked out from `now` on.
    pub(super) fn sets(&mut self, now: Instant) -> Option<BTreeMap<Name, UiValues>> {
        let changes = std::mem::take(&mut self.changes);
        if changes.is_empty() {
            return None;
        }
        self.pace.goes(now);
        Some(changes)
    }

    /// What reads its texts goes into a turn.
    pub(super) fn reads(&mut self) -> Readers {
        self.is_behind = false;
        std::mem::take(&mut self.readers)
    }

    /// The turn is over, and `readers` read so far in it.
    pub(super) fn has_read(&mut self, readers: Readers) {
        self.is_behind |= readers.is_behind();
        self.readers = readers;
    }

    /// The person did something in an area of it, which gives back so `many` ([`super::pace::given_by`]).
    pub(super) fn gives_back(&mut self, many: u32) {
        self.pace.gives_back(many);
        for area in self.areas.values_mut() {
            area.pace.gives_back(many);
        }
    }

    /// `surface` shows its view file, if it is open and nothing else shows there; it is read first
    /// when it was not since the area opened. It shows only while the plugin `may` have widgets, as
    /// the window was told last, wherever the host has the area, and not once the host refused it,
    /// also when the file is read after that.
    pub(super) fn shows_file(&mut self, surface: &SurfaceName, may: bool, left: &mut Left) {
        let known = self.files.is_some();
        let area = self.areas.get_mut(surface).filter(|area| {
            let open = known && area.surface.is_some() && area.latest.is_none();
            open && may && !area.refused
        });
        let Some(area) = area else {
            return;
        };
        match &area.view {
            View::Unread => {
                area.view = View::Asked;
                if !self.unread.contains(surface) {
                    self.unread.push_back(surface.clone());
                }
            }
            View::Read(Some(tree)) => {
                let (tree, run) = (tree.clone(), Run::FILE);
                area.takes(Latest { tree, run }, None, left);
                self.waits_for(surface);
            }
            View::Asked | View::Read(None) => {}
        }
    }

    /// The area whose view file is to be read next, and what reads it: none while one is.
    pub(super) fn next_unread(&mut self) -> Option<(SurfaceName, ReadView)> {
        if self.reading {
            return None;
        }
        let read = &self.files.as_ref()?.view;
        // One that closed since needs none, and one that opened again may have it already.
        let areas = &self.areas;
        let asked = |surface: &SurfaceName| {
            let area = areas.get(surface);
            area.is_some_and(|area| matches!(area.view, View::Asked))
        };
        let next = std::iter::from_fn(|| self.unread.pop_front()).find(asked)?;
        self.reading = true;
        Some((next, read.clone()))
    }

    /// `surface` shows nothing: the host closed it, or the window did.
    pub(super) fn closes(&mut self, surface: &SurfaceName, left: &mut Left, cx: &mut App) {
        self.waiting.retain(|waits| waits != surface);
        if let Some(area) = self.areas.get_mut(surface) {
            // What it read is let go of in a turn.
            self.is_behind |= !area.reads.is_empty();
            area.empties(left, cx);
        }
    }

    /// What the plugin drew and set is over, and what waited with it. The areas stay where they are,
    /// and show the view files again, as [`Owner::shows_file`] says.
    pub(super) fn is_over(&mut self, may: bool, left: &mut Left, cx: &mut App) {
        left.add(std::mem::take(&mut self.changes));
        left.add(std::mem::take(&mut self.values));
        left.add(self.reads());
        self.waiting.clear();
        self.retries();
        for area in self.areas.values_mut() {
            area.empties(left, cx);
            if let Some(surface) = &area.surface {
                surface.set(Arc::default(), cx);
            }
        }
        let open: Vec<_> = self.areas.keys().cloned().collect();
        for surface in open {
            self.shows_file(&surface, may, left);
        }
    }

    /// The host has `edition` of it now, or none: nothing of the one before counts, its files with
    /// it, and nothing draws its areas until the files of this one are read.
    pub(super) fn renews(&mut self, edition: Option<Edition>, left: &mut Left, cx: &mut App) {
        left.add(self.files.take());
        self.is_over(false, left, cx);
        for area in self.areas.values_mut() {
            area.ends(left, cx);
        }
        self.unread.clear();
        self.awaited = edition.is_some();
        (self.edition, self.texts, self.reading) = (edition, Given::Waits, false);
    }

    /// The host has it no more, and nothing of what it was told is open there.
    pub(super) fn is_gone(&mut self, left: &mut Left, cx: &mut App) {
        self.renews(None, left, cx);
        self.closed.clear();
        self.areas
            .retain(|_, area| area.wanted != Placement::Closed);
        for area in self.areas.values_mut() {
            area.is_told(Placement::Closed);
            area.going = false;
        }
    }
}
