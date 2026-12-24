//! The Explorer's listing in flight as the window shows it: once a large folder has been
//! listing for a moment ([`crate::explorer_listing::SHOWN_AFTER`]), its progress row under it
//! in the tree ("Listing… N items" with Stop, [`crate::explorer_tree`]); Stop; and the status
//! lines under the tree, where, when a listing that showed progress ends, its count shows
//! ("{0} items listed."). A quicker listing shows neither. That count, and why folders were
//! refused, which shows in the tree, are said as the operation ends, if a person asked for it
//! ([`Workbench::explorer_listing_end`]).
//!
//! Each operation gets its listing control ([`Listing`]): its ticket and stop flag. The
//! operation's listings write their progress to the window's slot ([`Progress`]); one task of
//! the window takes the last report at each wake-up, so a burst of reports costs one turn of
//! the UI thread, and applies it only while that report's operation is the one in flight: a
//! report from a superseded or finished operation is dropped. A report moves no row but the
//! progress row: the first one of a folder shows its line (asking about that row alone), the
//! next ones only change the line's count (drawn when the row is on screen), and the end of
//! an open folder's listing takes the row away (a folder listed for the first time keeps it
//! until the operation's end shows the folder as it then is). Stop acts
//! only on the operation whose row was drawn. A listing whose folder is not a row of the tree
//! yet, such as a new root's, shows the same "Listing… N items" with Stop on a line under the
//! tree until its operation ends. While neither shows, the status line under the tree says
//! "Loading…" until the operation ends.
use std::sync::Arc;

use geppio_core::explorer::{ExplorerError, ExplorerSession, NodeId};
use geppui::{Accessible, Announce, AutomationId, Metrics, button};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    Task, div,
};

use crate::explorer_listing::{Listing, Progress};
use crate::explorer_tree::Shown;
use crate::explorer_view::ExplorerUi;
use crate::i18n::{Msg, Text, TextArg, Tr};
use crate::workbench::Workbench;

/// The window's side of the Explorer's listings.
#[derive(Default)]
pub(crate) struct ListingUi {
    /// The slot every operation of this window reports to.
    progress: Arc<Progress>,
    /// The listing control of the operation in flight.
    current: Option<Listing>,
    /// The task that applies the reports, from the first operation on.
    follow: Option<Task<()>>,
    /// The last folder whose progress the operation in flight showed.
    showed: Option<NodeId>,
    /// The listing in flight whose folder is not a row of the tree (a new root's): its
    /// progress shows on a line under the tree, with Stop, until its operation ends.
    line: Option<Shown>,
    /// The count of the last operation's listing that showed progress, until the next
    /// operation starts.
    announced: Option<Text>,
    /// Tests: operations wait for this wake-up before they run.
    #[cfg(test)]
    gate: Option<Arc<crate::signal::Signal>>,
}

/// What the test state reads.
#[cfg(any(test, feature = "automation"))]
impl ListingUi {
    /// Stop asked for the operation in flight, or, after it, whether the panel of `session`
    /// says that a listing stopped.
    pub(crate) fn stopped(&self, session: &ExplorerSession) -> bool {
        self.current.as_ref().map_or_else(
            || session.error().map(Text::msg) == Some(Msg::ExplorerListingStopped),
            Listing::is_stopping,
        )
    }

    /// The count announced after the last operation's listing that showed progress.
    pub(crate) fn announced(&self) -> Option<&Text> {
        self.announced.as_ref()
    }

    /// The listing whose progress the line under the tree shows.
    pub(crate) fn line(&self) -> Option<Shown> {
        self.line
    }
}

impl ListingUi {
    /// Stops the listings of the operation in flight, if any (the window is closing).
    pub(crate) fn stop_in_flight(&self) {
        if let Some(listing) = &self.current {
            listing.stop();
        }
    }

    /// Runs `f` off the UI thread.
    pub(crate) fn spawn<R: Send + 'static>(
        &self,
        cx: &mut Context<Workbench>,
        f: impl FnOnce() -> R + Send + 'static,
    ) -> Task<R> {
        #[cfg(test)]
        let gate = self.gate.clone();
        cx.background_executor().spawn(async move {
            #[cfg(test)]
            if let Some(gate) = gate {
                gate.wait().await;
            }
            f()
        })
    }
}

/// How many refused folders are said by their names: more are said by their number.
const NAMED: usize = 3;

/// Why `folders` of `session` were refused: a text for each reason, with the folders it is about.
pub(crate) fn refusals(folders: &[NodeId], session: &ExplorerSession, tr: Tr) -> Vec<Text> {
    let mut reasons: Vec<(Text, Vec<NodeId>)> = Vec::new();
    for &folder in folders {
        let Some(why) = session.error_of(folder).map(ExplorerError::text) else {
            continue;
        };
        match reasons.iter_mut().find(|(reason, _)| *reason == why) {
            Some((_, folders)) => folders.push(folder),
            None => reasons.push((why, vec![folder])),
        }
    }
    let name = |folder: &NodeId| session.node(*folder).map(|node| tr.arg(&node.label()));
    let said = |(why, folders): (Text, Vec<NodeId>)| {
        let which = if folders.len() > NAMED {
            Text::with(Msg::ExplorerFolders, [TextArg::grouped(folders.len())]).into()
        } else {
            let names: Vec<SharedString> = folders.iter().filter_map(name).collect();
            TextArg::from(names.join(", "))
        };
        Text::with(Msg::ExplorerRowTitle, [which, why.into()])
    };
    reasons.into_iter().map(said).collect()
}

impl Workbench {
    /// The listing control of the operation `ticket`, which starts now: an operation still in
    /// flight is superseded and stops at its next page, its progress row goes, and the last
    /// count announced is cleared.
    pub(crate) fn explorer_listing_start(
        &mut self,
        ticket: u64,
        cx: &mut Context<Self>,
    ) -> Listing {
        let ui = &mut self.explorer;
        ui.listing.stop_in_flight();
        ui.tree.end_listing();
        ui.tree.took().started();
        let state = &mut ui.listing;
        (state.showed, state.announced, state.line) = (None, None, None);
        let listing = Listing::new(ticket, state.progress.clone());
        state.current = Some(listing.clone());
        if state.follow.is_none() {
            let signal = state.progress.signal();
            state.follow = Some(cx.spawn(async move |this, cx| {
                loop {
                    signal.wait().await;
                    if this
                        .update(cx, |this, cx| this.explorer_progressed(cx))
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        }
        listing
    }

    /// Applies the last report while its operation is the one in flight: the folder's
    /// progress row shows, or its count changes, or, when the folder's listing ended, the row
    /// goes; a folder that is not a row shows its progress on the line under the tree. The
    /// window draws again only when one of them did.
    fn explorer_progressed(&mut self, cx: &mut Context<Self>) {
        let ui = &mut self.explorer;
        let Some(report) = ui.listing.progress.take() else {
            return;
        };
        let current = ui.listing.current.as_ref().map(Listing::ticket);
        if current != Some(report.ticket) || !ui.busy {
            return;
        }
        let showing = |ui: &ExplorerUi| ui.tree.listing().map(|shown| shown.folder);
        let shown = Shown {
            ticket: report.ticket,
            folder: report.folder,
            count: report.count,
        };
        let lined = ui
            .listing
            .line
            .is_some_and(|line| line.folder == report.folder);
        let changed = if lined {
            // The line stays until the operation ends, with the last count.
            let changed = ui.listing.line != Some(shown);
            ui.listing.line = Some(shown);
            changed
        } else if report.ended {
            // A folder listed for the first time (folded in the session) keeps its row until
            // the operation's end opens it, or closes it: no frame shows it closed between.
            let first = !ui.session().is_expanded(report.folder);
            !first && showing(ui) == Some(report.folder) && ui.tree.end_listing()
        } else {
            let changed = ui.tree.show_listing(shown);
            ui.listing.showed = Some(report.folder);
            if showing(ui) == Some(report.folder) {
                // One listing shows at a time: another folder's line goes.
                changed | ui.listing.line.take().is_some()
            } else {
                // Not a row of the tree yet: the line under the tree shows it.
                ui.listing.line = Some(shown);
                true
            }
        };
        if changed {
            cx.notify();
        }
    }

    /// Stop on the progress row of the operation `ticket` (its button, or Enter on its
    /// line): while that operation is the one in flight, its listing ends at its next entry
    /// or page and changes no held node or id.
    pub(crate) fn explorer_stop_listing(&mut self, ticket: u64, cx: &mut Context<Self>) {
        let ui = &self.explorer.listing;
        if let Some(listing) = ui.current.as_ref().filter(|l| l.ticket() == ticket) {
            listing.stop();
            cx.notify();
        }
    }

    /// The operation `ticket` ended with the session `next`, before the window shows it: its
    /// progress row goes, and when its last listing that showed progress ended listed, its
    /// count shows. When the person asked for the operation (`asked`) the count is said, and
    /// before it, at once, which folders were refused and why. The timed runs hear first that
    /// the window has its result: what the tree does for it comes after (`noted_us` in
    /// `docs/development/testing.md`).
    pub(crate) fn explorer_listing_end(
        &mut self,
        ticket: u64,
        next: &ExplorerSession,
        asked: bool,
        cx: &mut Context<Self>,
    ) {
        let ui = &mut self.explorer;
        if ui.listing.current.as_ref().map(Listing::ticket) != Some(ticket) {
            return;
        }
        self.automation.shown(crate::automation::Shown::Explorer);
        let ui = &mut self.explorer;
        let ended = ui.listing.current.take();
        ui.tree.end_listing();
        ui.listing.line = None;
        let stopped = ended.as_ref().is_some_and(Listing::ended_stopped);
        ui.listing.announced = ui
            .listing
            .showed
            .take()
            .filter(|folder| !stopped && next.error_of(*folder).is_none())
            .and_then(|folder| next.children(folder))
            .map(|listed| {
                Text::count_grouped(
                    listed.len(),
                    Msg::ExplorerListedOne,
                    Msg::ExplorerListedOther,
                )
            });
        if !asked {
            return;
        }
        let count = ui.listing.announced.clone();
        let folders = ended.as_ref().map(Listing::refused).unwrap_or_default();
        for text in refusals(&folders, next, crate::i18n::tr(cx)) {
            self.say(Announce::Alert, &text, cx);
        }
        if let Some(count) = count {
            self.say(Announce::Status, &count, cx);
        }
    }

    /// The Explorer's status line under the tree: while an operation runs, "Loading…", unless a
    /// folder's progress row or the line of a listing whose folder is not a row shows it;
    /// otherwise the panel's message, else the count of the last listing that showed progress,
    /// else no line.
    pub(crate) fn explorer_feedback(&self, tr: Tr) -> Option<SharedString> {
        let ui = &self.explorer;
        if ui.busy {
            let progress = ui.tree.listing().or(ui.listing.line);
            return progress.is_none().then(|| tr.t(Msg::ExplorerLoading));
        }
        let session = ui.session();
        session
            .error()
            .or(ui.listing.announced.as_ref())
            .map(|text| tr.text(text))
    }

    /// The status lines under the tree: while an operation runs, the progress of a listing
    /// whose folder is not a row of the tree ([`Self::explorer_listing_line`]); the
    /// Explorer's line ([`Self::explorer_feedback`], `explorer-feedback`), then the last write's
    /// notice (`explorer-write-feedback`). They are only read: the window said each when it
    /// came. The static copy (`ids` off) repeats no id; `live` is false for it and while Edit
    /// locks the widget, when Stop does not act.
    pub(crate) fn explorer_status_lines(
        &self,
        (ids, live): (bool, bool),
        (height, m): (f32, Metrics),
        tr: Tr,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let progress = (self.explorer.listing.line)
            .filter(|_| self.explorer.busy)
            .map(|shown| self.explorer_listing_line(shown, (ids, live), (m, tr), cx));
        let line = |id: &'static str, text: SharedString| {
            let line = div()
                .flex_none()
                .max_h(m.px((height * 0.2).min(64.0)))
                .overflow_hidden()
                .px(m.px(8.0))
                .py(m.px(2.0))
                .text_size(m.px(11.0))
                .line_height(m.px(15.0));
            if ids {
                (Announce::Quiet.show(line.automation_id(id), text)).into_any_element()
            } else {
                line.child(text).into_any_element()
            }
        };
        let notice = self.explorer.session().mutation_notice();
        let notice = notice.map(|text| line("explorer-write-feedback", tr.text(text)));
        let feedback = self.explorer_feedback(tr);
        let feedback = feedback.map(|text| line("explorer-feedback", text));
        progress.into_iter().chain(feedback).chain(notice).collect()
    }

    /// The line under the tree that shows the progress of a listing whose folder is not a
    /// row of the tree yet, such as a new root's (`explorer-listing`, named by its text):
    /// "Listing… N items" and Stop (`explorer-stop-N`, for the folder's id), drawn as a
    /// folder's progress row in the tree is. Stop acts only on the listing of the operation
    /// whose line this is. It is only read: the count is said when the listing ends.
    fn explorer_listing_line(
        &self,
        shown: Shown,
        (ids, live): (bool, bool),
        (m, tr): (Metrics, Tr),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = geppui::theme(cx);
        let one = Msg::ExplorerListingOne;
        let text = tr.text(&Text::count_grouped(
            shown.count,
            one,
            Msg::ExplorerListingOther,
        ));
        let stop = tr.t(Msg::ExplorerStop);
        // The static copy draws the button's label alone: no control, no id to repeat.
        let control = if ids {
            let ticket = shown.ticket;
            button(SharedString::from(format!(
                "explorer-stop-{}",
                shown.folder.0
            )))
            .plain()
            .label(stop)
            .text(12.0, 400.0)
            .foreground(t.text_muted)
            .disabled(!live)
            .on_click(cx.listener(move |this, _, _, cx| this.explorer_stop_listing(ticket, cx)))
            .into_any_element()
        } else {
            div().text_size(m.px(12.0)).child(stop).into_any_element()
        };
        let line = if ids {
            div()
                .automation_id("explorer-listing")
                .accessible(gpui::Role::Group, text.clone())
        } else {
            div().id("explorer-listing")
        };
        line.flex_none()
            .w_full()
            .flex()
            .flex_wrap()
            .items_end()
            .gap(m.px(4.0))
            .px(m.px(10.0))
            .py(m.px(6.0))
            .text_color(t.text_muted)
            .child(div().child(text))
            .child(control)
            .into_any_element()
    }
}

#[cfg(test)]
impl ListingUi {
    /// Holds every operation back as it starts, until it is released.
    pub(crate) fn pause(&mut self) {
        self.gate = Some(Arc::default());
    }

    /// Lets the operation held back run; the next ones are held back too.
    pub(crate) fn release(&self) {
        if let Some(gate) = &self.gate {
            gate.notify();
        }
    }

    /// Lets the operation held back run, and the next ones at once.
    pub(crate) fn resume(&mut self) {
        if let Some(gate) = self.gate.take() {
            gate.notify();
        }
    }

    /// The listing control of the operation in flight.
    pub(crate) fn current(&self) -> Option<Listing> {
        self.current.clone()
    }
}
