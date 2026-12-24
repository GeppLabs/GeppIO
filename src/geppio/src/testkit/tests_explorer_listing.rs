//! The Explorer's listing in flight: its progress row under the folder with Stop, Stop and the
//! window's close ending it with no held node changed, the row going when the folder's listing
//! ends, reports from an operation that ended or was superseded dropped, the status line under
//! the tree, and the count said there when a listing that showed progress ends; and the row
//! that a quick listing does not show. What a report costs is counted in
//! `tests_explorer_listing_work`.
//!
//! Each operation is held back as it starts ([`ListingUi::pause`]) and gets its reports through
//! its own listing control, as its listing would send them, so every step is deterministic. A
//! Stop in these tests is therefore heard before the operation's first listing starts, which
//! is refused as stopped without reading anything; the page hook's stop, at a page and at an
//! entry, and the reports a listing sends are proven on disk in `explorer_fs`.
//!
//! [`ListingUi::pause`]: crate::explorer_progress::ListingUi::pause
use std::time::Duration;

use geppio_core::explorer::limits::PAGE;
use geppio_core::explorer::{ExplorerError, ExplorerFs, Flow, NodeId};
use geppui::Announce;
use geppui::testing::ViewTest;
use gpui::{Role, SharedString, TestAppContext};
use serde_json::json;

use super::tests::assert_ids_are_sound;
use super::tests_explorer::{TR, agree, element, focus_tree, id_of, open_project, refused, row_of};
use super::tests_said::{Voice, says, so};
use crate::explorer_listing::{Listing, PROGRESS};
use crate::explorer_tree::{ID, INLINE};
use crate::explorer_view::Closing;
use crate::i18n::{Msg, Text, TextArg};
use crate::workbench::Workbench;

/// Makes `name/` with `files` files in the project folder.
pub(super) fn folder_of(project: &std::path::Path, name: &str, files: usize) {
    let folder = project.join(name);
    std::fs::create_dir(&folder).expect("a folder of the test project");
    for i in 0..files {
        std::fs::write(folder.join(format!("f{i:03}.txt")), "").expect("a file of the project");
    }
}

/// Holds every operation back as it starts.
pub(super) fn pause(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, _| wb.explorer.listing.pause());
}

/// Lets the operation held back run, holding the next ones back too; then settles.
pub(super) fn release(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, _| wb.explorer.listing.release());
}

/// Lets the operation held back run, and the next ones at once; then settles.
pub(super) fn resume(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, _| wb.explorer.listing.resume());
}

/// The listing control of the operation in flight.
pub(super) fn in_flight(app: &ViewTest<Workbench>) -> Listing {
    let current = app.read(|wb, _| wb.explorer.listing.current());
    current.expect("an operation in flight")
}

/// `listing` reports `count` entries of `folder`, as its listing would; then settles.
pub(super) fn report(
    app: &mut ViewTest<Workbench>,
    listing: &Listing,
    folder: NodeId,
    count: usize,
) {
    listing.report(folder, count);
    app.settle();
}

/// The test state's listing: folder, count, stopped and announced.
fn state(app: &ViewTest<Workbench>) -> serde_json::Value {
    app.read(|wb, _| wb.trace_explorer_listing())
}

/// The text of the status line under the tree (`explorer-feedback`), which is only read; none when
/// the line is not there.
pub(super) fn status(app: &mut ViewTest<Workbench>) -> Option<SharedString> {
    let (how, text) = says(app, "explorer-feedback")?;
    assert_eq!(how, Announce::Quiet, "{text}");
    Some(text)
}

pub(super) fn line(folder: NodeId) -> String {
    format!("{ID}-row-{}", folder.0 | INLINE)
}

pub(super) fn stop(folder: NodeId) -> String {
    format!("explorer-stop-{}", folder.0)
}

pub(super) fn listing_text(count: usize) -> SharedString {
    TR.text(&Text::count_grouped(
        count,
        Msg::ExplorerListingOne,
        Msg::ExplorerListingOther,
    ))
}

fn listed_text(count: usize) -> SharedString {
    TR.text(&Text::count_grouped(
        count,
        Msg::ExplorerListedOne,
        Msg::ExplorerListedOther,
    ))
}

fn listed(app: &ViewTest<Workbench>, folder: NodeId) -> Option<usize> {
    app.read(|wb, _| wb.explorer.session().children(folder).map(<[_]>::len))
}

/// Whether the session and the tree show `folder` unfolded.
pub(super) fn expanded(app: &ViewTest<Workbench>, folder: NodeId) -> (bool, bool) {
    app.read(|wb, _| {
        let tree = wb.explorer.tree.state().is_expanded(folder.0);
        (wb.explorer.session().is_expanded(folder), tree)
    })
}

fn cursor(app: &ViewTest<Workbench>) -> Option<u64> {
    app.read(|wb, _| wb.explorer.tree.state().list().cursor().map(|(k, _)| k))
}

#[gpui::test]
fn the_stop_button_ends_a_listing_and_the_folder_stays_closed(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    folder_of(&project, "big", 20);
    app.click("explorer-refresh");
    let big = id_of(app, "big");
    pause(app);
    app.click(&row_of(app, "big"));
    assert!(app.read(|wb, _| wb.explorer.busy));
    let listing = in_flight(app);
    assert_eq!(status(app), Some(TR.t(Msg::ExplorerLoading)));
    assert!(!app.exists(&line(big)));
    // The first report: the folder shows its progress row, a tree item the keys reach, with
    // Stop named after the folder, in place of the status line.
    report(app, &listing, big, 8);
    let row = element(app, &line(big));
    assert_eq!((row.role, row.level), (Some(Role::TreeItem), Some(3)));
    assert_eq!(row.name, Some(listing_text(8)));
    let button = element(app, &stop(big));
    assert_eq!(button.name, Some(TR.f(Msg::ExplorerStopListing, &["big"])));
    assert!(
        !button.states.contains(&"disabled"),
        "Stop acts while the Explorer is busy"
    );
    assert_eq!(status(app), None);
    let expected = json!({"folder": "big", "count": 8, "stopped": false, "announced": null});
    assert_eq!(state(app), expected);
    let whole = app.update(|wb, window, cx| wb.app_state(0.0, window, cx));
    assert_eq!(
        whole["explorerListing"], expected,
        "the application's state holds it"
    );
    assert_eq!(
        expanded(app, big),
        (false, true),
        "the tree unfolds it to show the row"
    );
    // A later report changes the count alone.
    report(app, &listing, big, 16);
    assert_eq!(element(app, &line(big)).name, Some(listing_text(16)));
    assert_ids_are_sound(app, "a listing in progress");
    // Stop: the operation's listing is refused as stopped and changes no held node.
    app.click(&stop(big));
    assert!(listing.is_stopping());
    assert_eq!(state(app)["stopped"], true);
    resume(app);
    assert!(listing.ended_stopped());
    assert!(!app.exists(&line(big)));
    assert_eq!(
        expanded(app, big),
        (false, false),
        "the folder stays closed"
    );
    assert_eq!(listed(app, big), None);
    let stopped = TR.t(Msg::ExplorerListingStopped);
    assert_eq!(status(app), Some(stopped));
    let expected = json!({"folder": null, "count": 0, "stopped": true, "announced": null});
    assert_eq!(state(app), expected);
    agree(app);
    // Opened again, it lists, and the message that it stopped goes with the line.
    app.click(&row_of(app, "big"));
    assert_eq!(listed(app, big), Some(20));
    assert_eq!(expanded(app, big), (true, true));
    assert_eq!(status(app), None);
    agree(app);
}

/// A listing of thousands of entries shows nothing while it has not run for 200 ms: the status
/// line says "Loading…", and no count when it ends. One that has run for that long shows its
/// row at that page, and Stop there ends it at the next one. The clock moves 100 ms each time
/// a listing reads it.
#[gpui::test]
fn only_a_listing_that_takes_a_while_shows_its_progress_row(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    folder_of(&project, "quick", 20);
    folder_of(&project, "long", 20);
    app.click("explorer-refresh");
    let (quick, long) = (id_of(app, "quick"), id_of(app, "long"));
    let step = Duration::from_millis(100);
    let loading = Some(TR.t(Msg::ExplorerLoading));
    pause(app);
    app.click(&row_of(app, "quick"));
    let listing = in_flight(app).stepping(step);
    assert_eq!(listing.fs(Some(quick)).page(PROGRESS), Flow::Continue);
    app.settle();
    assert!(!app.exists(&line(quick)), "100 ms: no row");
    assert_eq!(status(app), loading);
    release(app);
    assert_eq!(listed(app, quick), Some(20));
    assert_eq!(status(app), None, "no count is said");
    // The pages of a longer one, taken while its operation is held back.
    app.click(&row_of(app, "long"));
    let listing = in_flight(app).stepping(step);
    let mut fs = listing.fs(Some(long));
    assert_eq!(fs.page(PROGRESS), Flow::Continue);
    app.settle();
    assert!(!app.exists(&line(long)), "100 ms: no row yet");
    assert_eq!(status(app), loading);
    assert_eq!(fs.page(PROGRESS + PAGE), Flow::Continue);
    app.settle();
    let row = element(app, &line(long));
    assert_eq!(row.name, Some(listing_text(PROGRESS + PAGE)), "200 ms");
    app.click(&stop(long));
    assert_eq!(fs.page(PROGRESS + 2 * PAGE), Flow::Stop);
    resume(app);
    assert!(!app.exists(&line(long)));
    assert_eq!(listed(app, long), None);
    let stopped = TR.t(Msg::ExplorerListingStopped);
    assert_eq!(status(app), Some(stopped));
    agree(app);
}

#[gpui::test]
fn enter_on_the_progress_row_stops_the_listing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    folder_of(&project, "big", 20);
    app.click("explorer-refresh");
    let big = id_of(app, "big");
    pause(app);
    app.click(&row_of(app, "big"));
    let listing = in_flight(app);
    report(app, &listing, big, 8);
    // The cursor goes down onto the row, while the Explorer is busy.
    focus_tree(app);
    app.press("down");
    assert_eq!(cursor(app), Some(big.0 | INLINE));
    app.press("enter");
    assert!(listing.is_stopping());
    resume(app);
    assert_eq!(expanded(app, big), (false, false));
    assert_eq!(
        cursor(app),
        Some(big.0),
        "the cursor went back to the folder"
    );
}

#[gpui::test]
fn closing_the_window_stops_a_listing_in_flight(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    folder_of(&project, "big", 20);
    app.click("explorer-refresh");
    let big = id_of(app, "big");
    pause(app);
    app.click(&row_of(app, "big"));
    let listing = in_flight(app);
    report(app, &listing, big, 8);
    // The close waits for the operation, whose listing it stops.
    let closes = app.update(|wb, window, cx| wb.close_requested(window, cx));
    assert!(!closes);
    assert_eq!(app.read(|wb, _| wb.explorer.closing), Closing::Waiting);
    assert!(listing.is_stopping());
    // The operation's listing is refused as stopped and changes no held node; the close
    // goes on, to remembering the project (held back as it starts).
    release(app);
    assert!(listing.ended_stopped());
    assert_eq!(listed(app, big), None);
    assert!(!app.read(|wb, _| wb.explorer.session().is_expanded(big)));
    assert_eq!(app.read(|wb, _| wb.explorer.closing), Closing::Saving);
    assert!(!app.exists(&line(big)));
}

#[gpui::test]
fn progress_from_a_superseded_listing_is_dropped(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    folder_of(&project, "big", 20);
    app.click("explorer-refresh");
    let big = id_of(app, "big");
    pause(app);
    app.click(&row_of(app, "big"));
    let first = in_flight(app);
    report(app, &first, big, 8);
    assert_eq!(state(app)["count"], 8);
    // The operation ends: a report of it that comes late is dropped.
    release(app);
    assert_eq!(listed(app, big), Some(20));
    report(app, &first, big, 24);
    assert_eq!(state(app)["folder"], serde_json::Value::Null);
    // A refresh, held back: the first operation's reports are still dropped.
    app.click("explorer-refresh");
    let second = in_flight(app);
    assert_ne!(second.ticket(), first.ticket());
    report(app, &first, big, 32);
    assert_eq!(state(app)["folder"], serde_json::Value::Null);
    assert_eq!(status(app), Some(TR.t(Msg::ExplorerLoading)));
    // A report about a folder that is not a row shows on the line under the tree, with
    // Stop, in place of the status line.
    let elsewhere = NodeId(1 << 40);
    report(app, &second, elsewhere, 4);
    assert_eq!(state(app)["folder"], serde_json::Value::Null);
    assert_eq!(state(app)["count"], 4);
    assert!(app.exists(&stop(elsewhere)));
    assert_eq!(status(app), None);
    // Its own show, under the open folder and above its listing; the line goes.
    report(app, &second, big, 4);
    assert!(!app.exists(&stop(elsewhere)));
    assert_eq!(state(app)["count"], 4);
    assert_eq!(element(app, &line(big)).name, Some(listing_text(4)));
    assert!(
        app.exists(&row_of(app, "f000.txt")),
        "the listing stays below the row"
    );
    agree_but_the_row(app, big);
    // A Stop drawn for another operation does nothing to this one.
    app.update(|wb, _, cx| wb.explorer_stop_listing(first.ticket(), cx));
    assert!(!second.is_stopping());
    // A new operation supersedes the one in flight, as every operation's start does: the
    // listing in flight stops and its row goes; its reports are dropped from then on.
    let next = second.ticket() + 1;
    app.update(|wb, _, cx| {
        drop(wb.explorer_listing_start(next, cx));
        cx.notify();
    });
    assert!(second.is_stopping());
    assert!(!app.exists(&line(big)));
    report(app, &second, big, 8);
    assert_eq!(state(app)["folder"], serde_json::Value::Null);
    assert!(app.exists(&row_of(app, "f000.txt")));
    agree(app);
}

/// The tree shows the session's rows plus `folder`'s progress row, first under it.
#[track_caller]
fn agree_but_the_row(app: &ViewTest<Workbench>, folder: NodeId) {
    app.read(|wb, _| {
        let state = wb.explorer.tree.state();
        let at = state.index_of(folder.0).expect("the folder is shown");
        assert_eq!(
            state.row(at + 1).map(|(key, _)| key),
            Some(folder.0 | INLINE)
        );
    });
}

#[gpui::test]
fn a_listing_that_showed_progress_announces_its_count(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    folder_of(&project, "big", 20);
    folder_of(&project, "one", 1);
    refused(&project, "huge");
    app.click("explorer-refresh");
    let (big, one, huge) = (id_of(app, "big"), id_of(app, "one"), id_of(app, "huge"));
    let mut voice = Voice::of(app);
    pause(app);
    app.click(&row_of(app, "big"));
    let listing = in_flight(app);
    report(app, &listing, big, 8);
    assert_eq!(voice.said(app), [], "the progress is only read");
    // It ends listed: the status line shows how many items it listed, and the window says it.
    release(app);
    assert_eq!(listed(app, big), Some(20));
    assert_eq!(status(app), Some(listed_text(20)));
    let count = (Announce::Status, listed_text(20));
    assert_eq!(voice.said(app), [count]);
    assert_eq!(state(app)["announced"], json!(listed_text(20)));
    // The next operation clears it; one that showed no progress says nothing.
    resume(app);
    app.click("explorer-refresh");
    assert_eq!(status(app), None);
    assert_eq!(voice.said(app), []);
    // One item (`big` folded first, so the others are in view).
    app.click(&row_of(app, "big"));
    pause(app);
    app.click(&row_of(app, "one"));
    let listing = in_flight(app);
    report(app, &listing, one, 1);
    release(app);
    assert_eq!(status(app), Some(listed_text(1)));
    assert_eq!(listed_text(1), TR.f(Msg::ExplorerListedOne, &["1"]));
    assert_eq!(voice.said(app), [(Announce::Status, listed_text(1))]);
    // A listing that showed progress and was then refused has no count: its refusal shows under
    // the folder, and is said.
    app.click(&row_of(app, "huge"));
    let listing = in_flight(app);
    report(app, &listing, huge, 8);
    resume(app);
    assert!(app.read(|wb, _| wb.explorer.session().error_of(huge).is_some()));
    assert_eq!(status(app), None);
    assert_eq!(state(app)["announced"], serde_json::Value::Null);
    let why = ExplorerError::Unsupported.text();
    let refused = Text::with(Msg::ExplorerRowTitle, ["huge".into(), TextArg::from(why)]);
    assert_eq!(voice.said(app), [so(Announce::Alert, refused)]);
}

#[gpui::test]
fn a_stopped_refresh_keeps_an_open_folder_as_it_was(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    folder_of(&project, "big", 20);
    app.click("explorer-refresh");
    let big = id_of(app, "big");
    app.click(&row_of(app, "big"));
    assert_eq!(listed(app, big), Some(20));
    std::fs::write(project.join("big").join("new.txt"), "").expect("a file more");
    pause(app);
    app.click("explorer-refresh");
    let listing = in_flight(app);
    report(app, &listing, big, 8);
    assert_eq!(element(app, &line(big)).name, Some(listing_text(8)));
    agree_but_the_row(app, big);
    app.click(&stop(big));
    resume(app);
    // No count; the folder open with the rows it had; no progress row.
    assert_eq!(status(app), Some(TR.t(Msg::ExplorerListingStopped)));
    assert_eq!(state(app)["announced"], serde_json::Value::Null);
    assert_eq!(expanded(app, big), (true, true));
    assert_eq!(listed(app, big), Some(20));
    assert!(!app.exists(&line(big)));
    agree(app);
}

#[gpui::test]
fn a_folder_s_progress_row_goes_when_its_listing_ends(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    folder_of(&project, "big", 20);
    app.click("explorer-refresh");
    let big = id_of(app, "big");
    app.click(&row_of(app, "big"));
    pause(app);
    app.click("explorer-refresh");
    let listing = in_flight(app);
    report(app, &listing, big, 8);
    assert!(app.exists(&line(big)));
    // The open folder's listing ends while its operation goes on (a refresh lists the next
    // one): the row goes, "Loading…" says the operation runs, the folder stays open.
    listing.report_end(big, 20);
    app.settle();
    assert!(!app.exists(&line(big)));
    assert_eq!(state(app)["folder"], serde_json::Value::Null);
    assert_eq!(status(app), Some(TR.t(Msg::ExplorerLoading)));
    assert_eq!(expanded(app, big), (true, true));
    agree(app);
    // The end of another folder's listing takes no row away.
    report(app, &listing, big, 8);
    listing.report_end(NodeId(1 << 40), 3);
    app.settle();
    assert!(app.exists(&line(big)));
    // The operation ends listed: the count of the listing that showed progress shows.
    resume(app);
    assert_eq!(listed(app, big), Some(20));
    assert_eq!(status(app), Some(listed_text(20)));
    agree(app);
}

#[gpui::test]
fn a_first_listing_s_folder_never_shows_closed_between_its_end_and_the_finish(
    cx: &mut TestAppContext,
) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    folder_of(&project, "big", 20);
    app.click("explorer-refresh");
    let big = id_of(app, "big");
    pause(app);
    app.click(&row_of(app, "big"));
    let listing = in_flight(app);
    report(app, &listing, big, 8);
    // Its listing ends before the operation does (the Git look comes after it): the row
    // stays and the folder shows open, so no frame draws it closed in between.
    listing.report_end(big, 20);
    app.settle();
    assert!(app.exists(&line(big)));
    assert_eq!(expanded(app, big), (false, true));
    assert_eq!(state(app)["folder"], "big");
    // The operation ends: the folder opens with its listing in the same update.
    resume(app);
    assert_eq!(expanded(app, big), (true, true));
    assert!(!app.exists(&line(big)));
    assert_eq!(listed(app, big), Some(20));
    agree(app);
}
