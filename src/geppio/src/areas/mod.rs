//! The plugins' areas, as the window has them (`docs/architecture/plugins.md`, "The window's
//! areas"): what the plugins' thread tells is followed here, what the person does in an area is told
//! to it, and where the window has each area is said to it. The interface waits for none of that.
//!
//! It is an entity of its own beside the Workbench, so that following a plugin touches nothing of
//! the Workbench: a frame is drawn because an area changed.
//!
//! - **A tree is prepared off the interface's thread,** one at a time for the whole window, and
//!   shown in the next frame ([`jobs`]). What nothing shows any more is let go of there too, and a
//!   plugin's files are read there, in the way of no tree ([`files`]).
//! - **What is over is over at once:** what a plugin drew before it was stopped or updated is gone
//!   from the areas as soon as the window is told, a tree that is being prepared with it.
//! - **Nothing is said to the plugins' thread while a frame is drawn** ([`tells`]): a test build
//!   stops at the first message that is.
//! - **The focus** goes where a plugin asks only as the answer to the last thing that the person
//!   did, from one of its own areas to another ([`focus`]).
//! - **Which widgets there are** is known from the plugins' files ([`listed`]), and where each of
//!   them is from what the window draws ([`placed`]). While the layout is edited every area is
//!   locked: it draws, and nothing that is done there goes anywhere.
//! - **An empty place says why** ([`why`]), and a widget **comes into view** when its plugin asks for
//!   that as the answer to the last thing that the person did ([`into_view`]).

mod acts;
mod events;
mod files;
mod focus;
mod into_view;
mod jobs;
mod listed;
mod pace;
mod placed;
mod record;
mod tells;
#[cfg(any(test, feature = "automation"))]
mod traced;
mod why;

use std::collections::{BTreeMap, BTreeSet};

use geppio_app_core::plugins::{Plugins, Report, RequestNo};
use geppio_plugin_api::{Capability, Locale, SurfaceName};
use geppio_plugin_host::InstallationId;
use geppio_plugin_host::broker::{Edition, InterfaceChange, Placement, Standing};
use geppio_plugin_ui::{Run, Surface};
use gpui::{AnyWindowHandle, App, Context, IntoElement, Subscription, Task, Window};

pub(crate) use files::{Files, ReadFiles};
use focus::Asked;
pub(crate) use into_view::ShowAsked;
use jobs::Under;
pub(crate) use listed::ListChanged;
use listed::Listed;
pub(crate) use placed::{Placed, Seen};
use record::{Area, Latest, Left, Owner};
pub(crate) use tells::Drawing;
use tells::{Sent, Speaker};
use why::Standings;
pub(crate) use why::{Known, Why};

/// One area: a widget or a panel of an installed plugin.
pub(crate) type AreaKey = (InstallationId, SurfaceName);

/// The interface's language `of`, as plugins and their files name it.
pub(crate) fn locale(of: geppio_i18n::Locale) -> Locale {
    match of {
        geppio_i18n::Locale::En => Locale::En,
        geppio_i18n::Locale::PtBr => Locale::PtBr,
    }
}

/// The areas of every plugin, for one window.
pub(crate) struct Areas {
    speaker: Speaker,
    read: ReadFiles,
    window: AnyWindowHandle,
    locale: Locale,
    /// Whether the plugins' thread is to be told of the language.
    says_locale: bool,
    owners: BTreeMap<InstallationId, Owner>,
    standing: Standings,
    /// The plugins that a host refused as it started.
    refused: BTreeSet<InstallationId>,
    /// What was sent and is to be answered.
    sent: BTreeMap<RequestNo, Sent>,
    /// What is being prepared.
    under: Option<Under>,
    /// What goes on when the first of what waits for its pace may go.
    later: Option<Task<()>>,
    /// The plugin whose turn was the last.
    last: Option<InstallationId>,
    /// The area that the person acted in last, and whether it went before the others just now.
    acted: Option<AreaKey>,
    favoured: bool,
    /// Where a plugin asked the focus to go.
    focus: Option<Asked>,
    /// The layout is being edited.
    locked: bool,
    /// The widgets that the window was last told of, and whether something moved that they are
    /// listed by.
    listed: Vec<Listed>,
    relist: bool,
    /// The plugins' thread is over, and no other took its place: what is listed stays.
    over: bool,
    /// How many areas were named.
    named: u64,
    left: Left,
    _heard: [Subscription; 2],
    /// What times the frame that shows what a plugin drew.
    #[cfg(any(test, feature = "automation"))]
    pub(crate) paints: crate::channel::paint::Paints,
    /// What was prepared, in the order in which each began and showed.
    #[cfg(test)]
    prepared: Vec<(SurfaceName, bool)>,
    /// The area whose preparation a defect ends.
    #[cfg(test)]
    breaks: Option<SurfaceName>,
    /// How long each preparation takes.
    #[cfg(test)]
    takes: std::time::Duration,
}

impl Areas {
    /// No area yet, for `window`, whose frames `drawing` tells of, and the plugins of `plugins`,
    /// whose files `read` reads. The thread behind it was started with the language that is
    /// installed now.
    pub(crate) fn new(
        plugins: Plugins,
        read: ReadFiles,
        window: (AnyWindowHandle, Drawing),
        cx: &mut Context<Self>,
    ) -> Self {
        let (window, drawing) = window;
        let own = cx.weak_entity();
        let language = crate::i18n::on_install(cx, move |of, cx| {
            let _ = own.update(cx, |areas, cx| areas.language(locale(of), cx));
        });
        Areas {
            speaker: Speaker::new(plugins, drawing),
            read,
            window,
            locale: locale(crate::i18n::choice(cx).locale()),
            says_locale: false,
            owners: BTreeMap::new(),
            standing: Standings::default(),
            refused: BTreeSet::new(),
            sent: BTreeMap::new(),
            under: None,
            later: None,
            last: None,
            acted: None,
            favoured: false,
            focus: None,
            locked: false,
            listed: Vec::new(),
            relist: false,
            over: false,
            named: 0,
            left: Left::default(),
            _heard: [language, acts::count_keys(cx)],
            #[cfg(any(test, feature = "automation"))]
            paints: crate::channel::paint::Paints::default(),
            #[cfg(test)]
            prepared: Vec::new(),
            #[cfg(test)]
            breaks: None,
            #[cfg(test)]
            takes: std::time::Duration::ZERO,
        }
    }

    /// Follows what the plugins' thread told.
    pub(crate) fn follow(&mut self, report: Report, window: &mut Window, cx: &mut Context<Self>) {
        // First of all: what is over is over for everything after it, and what is beside it is of a
        // host started since.
        if report.over.is_some() {
            self.is_over(cx);
        }
        for (installation, _) in report.refused {
            self.refused.insert(installation);
            cx.notify();
        }
        for (no, answer) in report.answers {
            self.answered(no, &answer, cx);
        }
        for change in report.interface {
            self.change(change, cx);
        }
        // It may come before what it goes with: while the window did not take the last of what
        // plugins drew, the host keeps that a surface closed, and says how a plugin stands.
        for (installation, standing) in report.standing {
            self.stands(installation, standing, cx);
        }
        self.settle_focus(window, cx);
        self.go_on(cx);
    }

    /// How `installation` stands moved; `None` when it is there no more. When it may have no widgets
    /// now, none of its areas shows anything of it, before the host says that they closed too. One
    /// that may have them again shows its view files.
    fn stands(
        &mut self,
        installation: InstallationId,
        standing: Option<Standing>,
        cx: &mut Context<Self>,
    ) {
        let before = self.standing.may(&installation);
        if self.standing.told(installation, standing) {
            // Whoever draws its areas locks them or opens them again, or says why they are empty.
            cx.notify();
        }
        let may = self.standing.may(&installation);
        if may {
            self.over = false;
        }
        let again = may && !before;
        self.relist = true;
        let Some(owner) = self.owners.get_mut(&installation) else {
            return;
        };
        owner.retries();
        let all: Vec<_> = owner.areas.keys().cloned().collect();
        if again {
            for surface in &all {
                owner.shows_file(surface, may, &mut self.left);
            }
        }
        if !may {
            for surface in all {
                self.empties(installation, &surface, cx);
            }
        }
    }

    /// The layout is being edited from now on, or not any more: whoever draws the areas locks them,
    /// or opens them again.
    pub(crate) fn lock(&mut self, locked: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.locked, locked) != locked {
            cx.notify();
        }
    }

    /// The window has its areas at `placements` from now on, and every other one is closed. It is
    /// said once a frame was drawn, never in one.
    pub(crate) fn want(
        &mut self,
        placements: &BTreeMap<AreaKey, Placement>,
        cx: &mut Context<Self>,
    ) {
        let open = |placement: &Placement| *placement != Placement::Closed;
        for (key, placement) in placements.iter().filter(|(_, placement)| open(placement)) {
            self.opens(key, *placement, cx);
        }
        let mut closed = Vec::new();
        for (installation, owner) in &self.owners {
            for (surface, area) in &owner.areas {
                let key = (*installation, surface.clone());
                if open(&area.wanted) && !placements.get(&key).is_some_and(open) {
                    closed.push(key);
                }
            }
        }
        for (installation, surface) in closed {
            self.empties(installation, &surface, cx);
            let owner = self.owners.get_mut(&installation);
            if let Some(area) = owner.and_then(|owner| owner.areas.get_mut(&surface)) {
                area.ends(&mut self.left, cx);
                area.wanted = Placement::Closed;
            }
        }
        self.go_on(cx);
    }

    /// What draws the area `key`: none while it is closed, or while the files of its plugin are not
    /// read.
    pub(crate) fn area(&self, key: &AreaKey) -> Option<Surface> {
        let (installation, surface) = key;
        let owner = self.owners.get(installation)?;
        owner.areas.get(surface)?.surface.clone()
    }

    /// The next frame shows what a plugin drew or set: test builds time it.
    fn is_timed(&self) {
        #[cfg(any(test, feature = "automation"))]
        self.paints.note(crate::automation::Shown::Plugin);
    }

    /// Whether something comes of what the person does in the area `key`.
    pub(crate) fn answers(&self, key: &AreaKey) -> bool {
        !self.locked && !self.standing.quiet(&key.0)
    }

    /// `surface` shows nothing, nor what is on its way there.
    fn empties(&mut self, installation: InstallationId, surface: &SurfaceName, cx: &mut App) {
        if let Some(under) = &mut self.under {
            under.drops(installation, Some(surface));
        }
        self.focus
            .take_if(|asked| asked.at.0 == installation && asked.at.1 == *surface);
        if let Some(owner) = self.owners.get_mut(&installation) {
            owner.closes(surface, &mut self.left, cx);
        }
    }

    /// The area `key` is at `placement`, which is not closed.
    fn opens(&mut self, key: &AreaKey, placement: Placement, cx: &mut Context<Self>) {
        let (installation, surface) = key;
        let owner = self.owners.entry(*installation).or_default();
        let area = owner.areas.entry(surface.clone()).or_insert_with(|| {
            self.named += 1;
            Area::new(format!("plugin-area-{}", self.named).into())
        });
        if std::mem::replace(&mut area.wanted, placement) == Placement::Closed {
            area.refused = false;
            area.closing = area.told != Placement::Closed;
            self.fills(key, cx);
        }
    }

    /// Gives an open area what draws it, once the files of its plugin are read, and its view file to
    /// show.
    fn fills(&mut self, key: &AreaKey, cx: &mut Context<Self>) {
        let (installation, surface) = key;
        let Some(owner) = self.owners.get_mut(installation) else {
            return;
        };
        let (Some(edition), Some(files)) = (owner.edition, &owner.files) else {
            return;
        };
        let area = owner.areas.get_mut(surface);
        let Some(area) = area.filter(|area| area.wanted != Placement::Closed) else {
            return;
        };
        if area.surface.is_none() {
            let name = files.name.get(self.locale).to_owned();
            let called = (area.id.clone(), name);
            let own = events::surface(called, key.clone(), edition, cx);
            own.set(owner.values.clone(), cx);
            area.surface = Some(own);
            // Whoever draws the window has something to put in the area's place.
            cx.notify();
        }
        let may = self.standing.may(installation);
        owner.shows_file(surface, may, &mut self.left);
    }

    /// The plugins' thread is over: nothing that it told counts, and nobody hears of an act.
    fn is_over(&mut self, cx: &mut Context<Self>) {
        self.over = true;
        self.sent.clear();
        self.standing.clear();
        // What is empty says why, also where nothing was drawn.
        cx.notify();
        self.says_locale = false;
        let all: Vec<_> = self.owners.keys().copied().collect();
        for installation in all {
            self.cleared(installation, None, cx);
        }
    }

    fn change(&mut self, change: InterfaceChange, cx: &mut Context<Self>) {
        match change {
            InterfaceChange::Cleared {
                installation,
                edition,
            } => self.cleared(installation, edition, cx),
            InterfaceChange::Closed {
                installation,
                surface,
                kind,
            } => {
                // A status item has no area, and no answer.
                if kind != Capability::StatusItem {
                    self.closed(installation, surface, cx);
                }
            }
            InterfaceChange::Tree {
                installation,
                surface,
                tree,
                run,
                hears_from,
            } => {
                let owner = self.owners.get_mut(&installation);
                let area = owner.and_then(|owner| {
                    let area = owner.areas.get_mut(&surface)?;
                    area.surface.as_ref()?;
                    let of = Run {
                        number: run.number(),
                        hears_from,
                    };
                    let latest = Latest {
                        tree: tree.clone(),
                        run: of,
                    };
                    area.takes(latest, Some(run), &mut self.left);
                    Some(owner)
                });
                match area {
                    Some(owner) => owner.waits_for(&surface),
                    // The window closed it since.
                    None => self.left.add(tree),
                }
            }
            InterfaceChange::Values {
                installation,
                source,
                values,
            } => {
                if let Some(owner) = self.owners.get_mut(&installation) {
                    owner.changes.entry(source).or_default().extend(values);
                }
            }
            InterfaceChange::Focus {
                installation,
                surface,
                target,
                act,
                left_ms,
            } => self.asks_focus((installation, surface), target, (act, left_ms), cx),
            InterfaceChange::Show {
                installation,
                surface,
                act,
                left_ms,
            } => Self::asks_show((installation, surface), (act, left_ms), cx),
        }
    }

    /// Nothing that the plugin drew and set until here counts, and it is `edition` now; `None` when
    /// it is there no more.
    fn cleared(
        &mut self,
        installation: InstallationId,
        edition: Option<Edition>,
        cx: &mut Context<Self>,
    ) {
        if let Some(under) = &mut self.under {
            under.drops(installation, None);
        }
        self.focus.take_if(|asked| asked.at.0 == installation);
        let owner = self.owners.entry(installation).or_default();
        let another = owner.edition != edition;
        let Some(edition) = edition else {
            owner.is_gone(&mut self.left, cx);
            let gone = owner.areas.is_empty();
            if gone {
                self.owners.remove(&installation);
            }
            self.sent.retain(|_, sent| sent.of != installation);
            if another {
                cx.notify();
            }
            return;
        };
        if another {
            owner.renews(Some(edition), &mut self.left, cx);
            cx.notify();
            self.reads(installation, edition, cx);
        } else {
            let may = self.standing.may(&installation);
            owner.is_over(may, &mut self.left, cx);
        }
    }

    /// The host closed a surface, and waits for the answer that it is closed here.
    fn closed(&mut self, installation: InstallationId, surface: SurfaceName, cx: &mut App) {
        self.empties(installation, &surface, cx);
        let owner = self.owners.entry(installation).or_default();
        if let Some(area) = owner.areas.get_mut(&surface) {
            area.is_told(Placement::Closed);
        }
        owner.closed.insert(surface, false);
    }

    /// The person reads `locale` from now on. The latest tree of each area is prepared again, and
    /// shows in the language before until it is; no plugin starts or ends for it.
    fn language(&mut self, locale: Locale, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.locale, locale) == locale {
            return;
        }
        self.says_locale = true;
        self.relist = true;
        for owner in self.owners.values_mut() {
            let name = owner.files.as_ref().map(|files| files.name.get(locale));
            let mut again = Vec::new();
            for (surface, area) in &mut owner.areas {
                if let (Some(own), Some(name)) = (&area.surface, name) {
                    own.rename(name.to_owned(), cx);
                }
                if area.latest.is_some() {
                    area.came += 1;
                    again.push(surface.clone());
                }
            }
            for surface in again {
                owner.waits_for(&surface);
            }
        }
        self.go_on(cx);
    }

    /// Lists the widgets when they moved, says what waits to be said, has read and prepared what
    /// waits for that, and lets go of what left.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        self.lists(cx);
        self.tells();
        self.reads_views(cx);
        self.prepares(cx);
        self.left.go(cx.background_executor());
    }
}

/// What the window puts first in all that it draws, for its areas: it counts the presses, and marks
/// in `drawing` that a frame is drawn until all of it is. It reads no entity: the window is drawn
/// again for the entities that it reads as it draws, and this is no reason to, in any build.
pub(crate) fn frame(
    drawing: &Drawing,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    if cfg!(debug_assertions) {
        let drawing = drawing.clone();
        drawing.set(true);
        window.defer(cx, move |_, _| drawing.set(false));
    }
    acts::presses()
}

#[cfg(test)]
mod tests;
