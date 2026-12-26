//! What is worked out for the areas on another thread: one tree at a time for the whole window,
//! with what its plugin set meanwhile. The area that the person acted in last goes first, but never
//! twice in a row while something else waits; then the plugins go in turns, one tree each. So about
//! one new tree comes in a frame, and a plugin that draws without end holds back nobody.
//!
//! What comes while something is prepared is merged: the latest tree of each area, the last value
//! of each field. What is over meanwhile is not shown, whatever became of its preparation.
//!
//! One preparation serves the whole window, so it reads no file ([`super::files`]), and a defect
//! that ends it costs no other plugin anything: the area it was for is empty until its next tree,
//! or, when it was in what the plugin set, that is lost for its areas.

use std::collections::BTreeMap;
use std::ops::Bound;
use std::sync::Arc;

use geppio_plugin_api::protocol::UiValues;
use geppio_plugin_api::{Locale, Name, SurfaceName, Texts};
use geppio_plugin_host::InstallationId;
use geppio_plugin_ui::{Prepared, Values};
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

/// What to prepare: a tree, and what a plugin set.
struct Job {
    tree: Option<Draws>,
    values: Option<(Arc<Values>, BTreeMap<Name, UiValues>)>,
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
}

impl Job {
    /// Off the interface's thread. It lets go of what it was given there too.
    fn run(self) -> Done {
        let mut done = Done::default();
        // What comes first stays, whatever becomes of the rest.
        let _ = crash::contained(|| {
            let Job { tree, values } = self;
            done.values = values.map(|(values, changes)| Arc::new(values.with(&changes)));
            done.tree = tree.map(|draws| Arc::new(draws.prepare()));
        });
        done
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

/// The plugin after `last` that has something to prepare, the first of all after the last of them.
fn next_after(
    owners: &BTreeMap<InstallationId, Owner>,
    last: Option<InstallationId>,
) -> Option<InstallationId> {
    let from = last.map_or(Bound::Unbounded, Bound::Excluded);
    let mut all = owners.range((from, Bound::Unbounded)).chain(owners);
    all.find(|(_, owner)| owner.waits()).map(|(of, _)| *of)
}

impl Areas {
    /// Begins the next of what waits, unless one is under way.
    pub(super) fn prepares(&mut self, cx: &mut Context<Self>) {
        if self.under.is_some() {
            return;
        }
        let Some((under, job)) = self.next_job() else {
            return;
        };
        #[cfg(test)]
        if let Some((surface, _)) = &under.area {
            self.prepared.push((surface.clone(), false));
        }
        self.under = Some(under);
        let work = async move { job.run() };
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

    /// The next of what waits: whose it is, and what.
    fn next_job(&mut self) -> Option<(Under, Job)> {
        let turn = next_after(&self.owners, self.last)?;
        let acted = self.acted.as_ref().filter(|(of, surface)| {
            let own = self.owners.get(of);
            !self.favoured && own.is_some_and(|own| own.waiting.contains(surface))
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
        let surface = surface.or_else(|| owner.waiting.front().cloned());
        let tree = surface.and_then(|surface| {
            owner.waiting.retain(|waits| *waits != surface);
            let texts = owner.files.as_ref()?.texts.clone();
            let area = owner.areas.get(&surface)?;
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
        let changes = std::mem::take(&mut owner.changes);
        let values = (!changes.is_empty()).then(|| (owner.values.clone(), changes));
        let job = Job { tree, values };
        let values = true;
        Some((Under { of, area, values }, job))
    }

    /// What was under way is prepared: it shows, unless it is over, and the next one begins.
    fn is_prepared(&mut self, done: Done, window: &mut Window, cx: &mut Context<Self>) {
        let under = self.under.take();
        let owner = under.and_then(|under| Some((self.owners.get_mut(&under.of)?, under)));
        let Some((owner, under)) = owner else {
            self.left.add((done.tree, done.values));
            return self.go_on(cx);
        };
        let (values, over) = (done.values, !under.values);
        if over {
            self.left.add(values);
        } else if let Some(values) = values {
            for surface in owner
                .areas
                .values()
                .filter_map(|area| area.surface.as_ref())
            {
                self.left.add(surface.set(values.clone(), cx));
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
                self.left.add(surface.show(done.tree, cx));
            }
            None => self.left.add(done.tree),
        }
        self.settle_focus(window, cx);
        self.go_on(cx);
    }
}
