//! What is worked out for the areas on another thread: one tree at a time for the whole window,
//! with what its plugin set meanwhile. The area that the person acted in last goes first, but never
//! twice in a row while something else waits; then the plugins go in turns, one tree each. So about
//! one new tree comes in a frame, and a plugin that draws without end holds back nobody.
//!
//! No area takes more than its pace ([`super::pace`]), however fast its plugin draws, and no tree
//! waits for that of another area. What the person does in one gives all those of its plugin some
//! back.
//!
//! What comes while something is prepared or waits is merged: the latest tree of each area, the last
//! value of each field. What is over meanwhile is not shown, whatever became of its preparation.
//!
//! A text that a tree shows with its format, or as code, is read here too ([`Readers`]): what came of
//! it goes with the values, so a tree never shows before the texts in it. A turn reads only so much;
//! the rest of a long text comes in the next turns of its plugin, for which that waits for no pace.
//!
//! One preparation serves the whole window, so it reads no file ([`super::files`]), and a defect
//! that ends it costs no other plugin anything, and nothing of the others in the same turn: the area
//! it was for is empty until its next tree, what the plugin set is lost for its areas, or its texts are
//! read again from their beginning when it sets or draws something.

use std::collections::BTreeMap;
use std::ops::Bound;
use std::sync::Arc;
use std::time::{Duration, Instant};

use geppio_plugin_api::protocol::UiValues;
use geppio_plugin_api::{Locale, Name, SurfaceName, Texts};
use geppio_plugin_host::InstallationId;
use geppio_plugin_ui::{Prepared, Readers, Reads, Values};
use gpui::{Context, SharedString, Window};

use super::Areas;
use super::record::{Latest, Owner};
use crate::crash;

/// What is being prepared, and for whom.
pub(super) struct Under {
    of: InstallationId,
    /// The area, and the number of its tree among those that came; `None` when only values are
    /// worked out, or once the area shows nothing of its plugin any more.
    area: Option<(SurfaceName, u64)>,
    /// Whether what the plugin set still counts.
    values: bool,
}

impl Under {
    /// What `installation` drew in `surface` is over, or with `None` all that it drew and set. The
    /// work goes on to its end, since only one goes on at a time, and nothing of that is shown.
    pub(super) fn drops(&mut self, installation: InstallationId, surface: Option<&SurfaceName>) {
        if self.of != installation {
            return;
        }
        match surface {
            None => (self.area, self.values) = (None, false),
            Some(surface) => drop(self.area.take_if(|(own, _)| own == surface)),
        }
    }
}

/// What to prepare: a tree, what a plugin set, and what is to be read of that.
struct Job {
    tree: Option<Draws>,
    values: Arc<Values>,
    changes: Option<BTreeMap<Name, UiValues>>,
    readers: Readers,
    /// What the other areas of the plugin show with a format.
    reads: Vec<Reads>,
}

/// A tree to prepare, and what it is drawn by.
struct Draws {
    latest: Latest,
    id: SharedString,
    texts: Arc<Texts>,
    locale: Locale,
    /// Whether a defect ends it.
    #[cfg(test)]
    breaks: bool,
}

/// What came of it.
#[derive(Default)]
struct Done {
    tree: Option<Arc<Prepared>>,
    values: Option<Arc<Values>>,
    readers: Readers,
}

impl Job {
    /// Off the interface's thread. It lets go of what it was given there too.
    fn run(self) -> Done {
        let Job {
            tree,
            values,
            changes,
            mut readers,
            mut reads,
        } = self;
        let changes = changes.and_then(|own| crash::contained(|| values.with(&own)));
        let tree = tree.and_then(|own| crash::contained(|| Arc::new(own.prepare())));
        reads.extend(tree.as_ref().map(|own| own.written().clone()));
        let read = crash::contained(|| {
            let read = readers.read(changes.as_ref().unwrap_or(&values), &reads);
            (read, readers)
        });
        let (read, readers) = read.unwrap_or_default();
        Done {
            tree,
            values: read.or(changes).map(Arc::new),
            readers,
        }
    }
}

impl Draws {
    fn prepare(self) -> Prepared {
        #[cfg(test)]
        assert!(!self.breaks, "a defect of the tests");
        let Latest { tree, run } = self.latest;
        Prepared::new(&tree, &self.texts, self.locale, &self.id, run)
    }
}

/// The plugin after `last` that has something to prepare at `now`, the first of all after the last of
/// them.
fn next_after(
    owners: &BTreeMap<InstallationId, Owner>,
    last: Option<InstallationId>,
    now: Instant,
) -> Option<InstallationId> {
    let from = last.map_or(Bound::Unbounded, Bound::Excluded);
    let all = owners.range((from, Bound::Unbounded)).chain(owners);
    let mut all = all.filter(|(_, owner)| is_due(owner, now));
    all.next().map(|(of, _)| *of)
}

/// Whether something of `owner` may be prepared at `now`.
fn is_due(owner: &Owner, now: Instant) -> bool {
    owner.waits(now) == Some(Duration::ZERO)
}

impl Areas {
    /// Begins the next of what waits, unless one is under way or none may go yet.
    pub(super) fn prepares(&mut self, cx: &mut Context<Self>) {
        if self.under.is_some() {
            return;
        }
        let now = cx.background_executor().now();
        let Some((under, job)) = self.next_job(now) else {
            return self.comes_back(now, cx);
        };
        #[cfg(test)]
        if let Some((surface, _)) = &under.area {
            self.prepared.push((surface.clone(), false));
        }
        self.under = Some(under);
        let work = async move { job.run() };
        #[cfg(test)]
        let work = {
            let takes = cx.background_executor().timer(self.takes);
            async move {
                takes.await;
                work.await
            }
        };
        let work = cx.background_executor().spawn(work);
        let window = self.window;
        cx.spawn(async move |this, cx| {
            let done = work.await;
            // Nothing is shown once the window is gone.
            let _ = window.update(cx, |_, window, cx| {
                let _ = this.update(cx, |areas, cx| areas.is_prepared(done, window, cx));
            });
        })
        .detach();
    }

    /// Comes back once the first of what waits may go. No timer runs while nothing waits.
    fn comes_back(&mut self, now: Instant, cx: &mut Context<Self>) {
        let waits = self.owners.values().filter_map(|owner| owner.waits(now));
        self.later = waits.min().map(|wait| {
            let timer = cx.background_executor().timer(wait);
            cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |areas, cx| areas.prepares(cx));
            })
        });
    }

    /// The person did something in an area of `installation`: so `many` times more what its plugin
    /// draws and sets waits for nothing.
    pub(super) fn gives_back(
        &mut self,
        installation: InstallationId,
        many: u32,
        cx: &mut Context<Self>,
    ) {
        if let Some(owner) = self.owners.get_mut(&installation) {
            owner.gives_back(many);
            self.prepares(cx);
        }
    }

    /// The next of what may go at `now`: whose it is, and what.
    fn next_job(&mut self, now: Instant) -> Option<(Under, Job)> {
        let turn = next_after(&self.owners, self.last, now)?;
        let acted = self.acted.as_ref().filter(|(of, surface)| {
            let own = self.owners.get(of);
            !self.favoured && own.is_some_and(|own| own.brings(now) && own.may_draw(surface, now))
        });
        let (of, surface) = match acted {
            Some((of, surface)) => (*of, Some(surface.clone())),
            None => (turn, None),
        };
        self.favoured = surface.is_some();
        if !self.favoured {
            self.last = Some(of);
        }
        let locale = self.locale;
        let owner = self.owners.get_mut(&of)?;
        // A turn that is only for the rest of a text brings nothing before its time.
        let brings = owner.brings(now);
        let surface = surface.or_else(|| {
            let mut waiting = owner.waiting.iter().filter(|_| brings);
            waiting.find(|own| owner.may_draw(own, now)).cloned()
        });
        let tree = surface.and_then(|surface| {
            owner.waiting.retain(|waits| *waits != surface);
            let texts = owner.files.as_ref()?.texts.clone();
            let area = owner.areas.get_mut(&surface)?;
            area.goes(now);
            let draws = Draws {
                latest: area.latest.clone()?,
                id: area.id.clone(),
                texts,
                locale,
                #[cfg(test)]
                breaks: self.breaks.as_ref() == Some(&surface),
            };
            Some(((surface, area.came), draws))
        });
        let (area, tree) = tree.unzip();
        let changes = if brings { owner.sets(now) } else { None };
        let others = owner.areas.iter();
        let others = others.filter(|(own, _)| area.as_ref().is_none_or(|(area, _)| area != *own));
        let job = Job {
            tree,
            values: owner.values.clone(),
            changes,
            reads: others.map(|(_, own)| own.reads.clone()).collect(),
            readers: owner.reads(),
        };
        let values = true;
        Some((Under { of, area, values }, job))
    }

    /// What was under way is prepared: it shows, unless it is over, and the next one begins.
    fn is_prepared(&mut self, done: Done, window: &mut Window, cx: &mut Context<Self>) {
        let under = self.under.take();
        let owner = under.and_then(|under| Some((self.owners.get_mut(&under.of)?, under)));
        let Some((owner, under)) = owner else {
            self.left.add((done.tree, done.values, done.readers));
            return self.go_on(cx);
        };
        // Whether anything on screen is another now.
        let mut shows = false;
        let mut values = done.values;
        if under.values {
            owner.has_read(done.readers);
        } else {
            self.left.add((values.take(), done.readers));
        }
        if let Some(values) = values {
            for surface in owner
                .areas
                .values()
                .filter_map(|area| area.surface.as_ref())
            {
                surface.set(values.clone(), cx);
                shows = true;
            }
            self.left.add(std::mem::replace(&mut owner.values, values));
        }
        #[cfg(test)]
        if let Some((surface, _)) = &under.area {
            self.prepared.push((surface.clone(), true));
        }
        let area = under.area.and_then(|(surface, number)| {
            let area = owner.areas.get_mut(&surface)?;
            Some((area.surface.clone()?, area, number))
        });
        match area {
            Some((surface, area, number)) => {
                area.shown = number;
                let reads = done.tree.as_ref().map(|own| own.written().clone());
                area.reads = reads.unwrap_or_default();
                surface.show(done.tree, cx);
                shows = true;
            }
            None => self.left.add(done.tree),
        }
        if shows {
            self.is_timed();
        }
        self.settle_focus(window, cx);
        self.go_on(cx);
    }
}
