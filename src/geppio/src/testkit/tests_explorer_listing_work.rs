//! What a listing in progress costs the window, counted: a report asks the Explorer nothing
//! and draws one frame of the shown rows (none for a row off screen), the same in a tree of
//! 100,023 rows as in one of 1,023; a new progress row asks about that row alone, on a folded
//! folder, on an open one of 5,000 files, on the root and far below the view; it goes asking
//! nothing; Stop and a stopped listing's end ask nothing; the end of a completed refresh asks
//! nothing for an equal listing and reads a changed folder once, folded by the tree meanwhile
//! or not; and the window rests while the listing runs and after it.
use std::collections::HashMap;

use geppio_core::explorer::{ExplorerSession, NodeId, NodeKind};
use geppui::list::OVERSCAN;
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::tests_explorer::{
    Memory, element, focus_tree, id_of, node, open_project, row_of, showing,
};
use super::tests_explorer_listing::{
    expanded, folder_of, in_flight, line, listing_text, pause, report, resume,
};
use super::tests_explorer_work::wheel;
use super::tests_rest::assert_at_rest;
use crate::explorer_tree::Work;
use crate::workbench::Workbench;

/// The folder not listed yet, first under the root.
const PENDING: NodeId = NodeId(2);
/// The folder not listed yet, last under the root, far below the view.
const FAR: NodeId = NodeId(3);
/// The first open folder.
const OPEN: NodeId = NodeId(10);
/// The root.
const ROOT: NodeId = NodeId(1);

/// A root holding `pending`, then `folders` folders of `files` files each, all of them open,
/// then `far`; `pending` and `far` are not listed yet.
fn waiting(folders: u64, files: u64) -> ExplorerSession {
    let root = node(1, "project".into(), NodeKind::Directory);
    let folded = |id: NodeId, name: &str| node(id.0, name.into(), NodeKind::Directory);
    let folder = |f: u64| node(10 + f, format!("folder-{f:04}"), NodeKind::Directory);
    let top = std::iter::once(folded(PENDING, "pending"))
        .chain((0..folders).map(folder))
        .chain([folded(FAR, "zz-far")]);
    let mut listings = HashMap::new();
    listings.insert(ROOT, top.collect());
    for f in 0..folders {
        let file = |i: u64| {
            let name = format!("file-{i:05}.txt");
            node(1000 + f * files + i, name, NodeKind::File)
        };
        listings.insert(NodeId(10 + f), (0..files).map(file).collect());
    }
    let mut bridge = Memory { root, listings };
    let mut session = ExplorerSession::new();
    session.select(&mut bridge);
    for f in 0..folders {
        session.toggle(NodeId(10 + f), NodeKind::Directory, &mut bridge);
    }
    session
}

fn work(app: &ViewTest<Workbench>) -> Work {
    app.read(|wb, _| wb.explorer.tree.take_work())
}

/// The rows the last frame laid out, and those it showed.
fn laid(app: &ViewTest<Workbench>) -> (usize, usize) {
    app.read(|wb, _| {
        let list = wb.explorer.tree.state().list();
        (list.rendered_range().len(), list.visible_range().len())
    })
}

/// Whether the window asks for a frame.
fn frame_asked(app: &mut ViewTest<Workbench>) -> bool {
    app.cx().update(|window, cx| window.simulate_next_frame(cx)) > 0
}

/// What each step asked of the Explorer.
#[derive(Debug, PartialEq, Eq)]
struct Steps {
    /// The first report of the folded `pending`: its row shows.
    first: Work,
    /// Five reports more: a new count each, then one that changes nothing.
    later: Vec<Work>,
    /// A new count while the row is scrolled away.
    away: Work,
    stop: Work,
    /// The stopped listing's end.
    end: Work,
    /// Under a refresh: the open folder's row, the root's in its place, the root's end, and
    /// `far`'s row.
    open: Work,
    root: Work,
    root_end: Work,
    far: Work,
}

/// The steps of two operations over `waiting(folders, files)`; with `rest`, the window is
/// checked at rest while the first one runs and after it (only in a test's first window: the
/// timers of every window of the test count).
fn steps(cx: &mut TestAppContext, (folders, files): (u64, u64), rest: bool) -> Steps {
    let mut app = showing(cx, waiting(folders, files));
    // The tooltip delay the opening click left lapses first.
    app.fire_timers();
    pause(&mut app);
    app.update(|wb, _, cx| wb.explorer_toggle(PENDING, NodeKind::Directory, cx));
    let listing = in_flight(&app);
    work(&app);
    report(&mut app, &listing, PENDING, 4096);
    let first = work(&app);
    let mut later = Vec::new();
    for n in 2..=6 {
        report(&mut app, &listing, PENDING, 4096 * n);
        let row = element(&mut app, &line(PENDING));
        assert_eq!(row.name, Some(listing_text(4096 * n)));
        let (laid, shown) = laid(&app);
        let step = work(&app);
        assert!(
            shown <= laid && laid <= shown + 2 * OVERSCAN,
            "{laid} {shown}"
        );
        assert_eq!(step.built, laid, "each frame builds what it lays out");
        later.push(step);
    }
    report(&mut app, &listing, PENDING, 4096 * 6);
    later.push(work(&app));
    // At rest while the listing runs, with motion on too.
    assert!(!frame_asked(&mut app));
    if rest {
        assert_at_rest(&mut app, &[]);
    }
    app.update_appearance(|appearance| appearance.reduced_motion = false);
    if rest {
        assert_at_rest(&mut app, &[]);
    }
    work(&app);
    // Stop, then the end of the stopped operation.
    let ticket = listing.ticket();
    app.update(|wb, _, cx| wb.explorer_stop_listing(ticket, cx));
    let stop = work(&app);
    pause_release(&mut app);
    let end = work(&app);
    assert!(listing.ended_stopped());
    assert_eq!(expanded(&app, PENDING), (false, false));
    assert!(!frame_asked(&mut app), "no frame asked for after the end");
    if rest {
        assert_at_rest(&mut app, &[]);
    }
    // A refresh, held back: the open folder's row, then the root's, then far below.
    app.update(|wb, _, cx| wb.explorer_refresh(cx));
    let refresh = in_flight(&app);
    work(&app);
    report(&mut app, &refresh, OPEN, 4096);
    let open = work(&app);
    assert!(app.exists(&line(OPEN)));
    report(&mut app, &refresh, ROOT, 4096);
    let root = work(&app);
    assert!(app.exists(&line(ROOT)) && !app.exists(&line(OPEN)));
    refresh.report_end(ROOT, 9000);
    app.settle();
    let root_end = work(&app);
    assert!(!app.exists(&line(ROOT)));
    report(&mut app, &refresh, FAR, 4096);
    let far = work(&app);
    assert_eq!(expanded(&app, FAR), (false, true));
    // Its row is off screen: a new count is kept and draws nothing; scrolled to, it shows.
    assert!(!app.exists(&line(FAR)));
    report(&mut app, &refresh, FAR, 8192);
    let away = work(&app);
    let count = app.read(|wb, _| wb.trace_explorer_listing()["count"].clone());
    assert_eq!(count, 8192);
    wheel(&mut app, -100_000_000.0);
    assert_eq!(element(&mut app, &line(FAR)).name, Some(listing_text(8192)));
    app.update(|wb, _, cx| wb.explorer_stop_listing(refresh.ticket(), cx));
    resume(&mut app);
    Steps {
        first,
        later,
        away,
        stop,
        end,
        open,
        root,
        root_end,
        far,
    }
}

/// Lets the operation held back run, holding the next ones back.
fn pause_release(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, _| wb.explorer.listing.release());
}

#[gpui::test]
fn a_progress_report_draws_one_frame_of_the_shown_rows_and_asks_nothing(cx: &mut TestAppContext) {
    // 100,023 rows: the root, `pending`, 20 folders of 5,000 files, and `far`.
    let large = steps(cx, (20, 5000), true);
    // A new row asks about itself alone: a folded folder unfolds to show it (its children,
    // the row, whether it has any); an open folder or the root gets it as its first child
    // (the row, whether it has any). None is a sync. (Its frame draws once more when the row
    // is measured at its own height.)
    assert_eq!((large.first.asked, large.first.syncs), (3, 0), "{large:?}");
    assert_eq!((large.open.asked, large.open.syncs), (2, 0), "{large:?}");
    assert_eq!((large.root.asked, large.root.syncs), (2, 0), "{large:?}");
    assert_eq!((large.far.asked, large.far.syncs), (3, 0), "{large:?}");
    // A new count: no question, no sync, one frame. The same count: nothing at all.
    for step in &large.later[..5] {
        assert_eq!(
            (step.asked, step.syncs, step.renders),
            (0, 0, 1),
            "{step:?}"
        );
        assert_eq!((step.names, step.described), (step.built, step.built));
    }
    assert_eq!(
        large.later[5],
        Work::default(),
        "a report that changes nothing"
    );
    assert_eq!(large.away, Work::default(), "a new count off screen");
    // A row going asks nothing; Stop draws once; the end is one sync that asks nothing.
    assert_eq!((large.root_end.asked, large.root_end.syncs), (0, 0));
    assert_eq!(
        (large.stop.asked, large.stop.syncs, large.stop.renders),
        (0, 0, 1)
    );
    assert_eq!(
        (large.end.asked, large.end.syncs),
        (0, 1),
        "{:?}",
        large.end
    );
    // 1,023 rows: the same work.
    let small = steps(cx, (20, 50), false);
    assert_eq!(large, small, "the same at 1,023 rows as at 100,023");
}

/// A refresh, held back, of the project with `big` open, showing `big`'s progress row (and,
/// with `fold`, the tree folding `big` meanwhile): what its end asked of the Explorer.
fn refresh_end(app: &mut ViewTest<Workbench>, big: NodeId, fold: bool) -> Work {
    app.click("explorer-refresh");
    let refresh = in_flight(app);
    report(app, &refresh, big, 4096);
    assert!(app.exists(&line(big)));
    if fold {
        focus_tree(app);
        app.update(|wb, _, cx| {
            wb.explorer.tree.select(big);
            cx.notify();
        });
        app.press("left");
        assert_eq!(
            expanded(app, big),
            (true, false),
            "the tree alone folded it"
        );
    }
    work(app);
    pause_release(app);
    work(app)
}

#[gpui::test]
fn the_end_of_a_refresh_reads_a_changed_folder_once(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    folder_of(&project, "big", 20);
    app.click("explorer-refresh");
    let big = id_of(app, "big");
    app.click(&row_of(app, "big"));
    pause(app);
    // A listing equal to the one shown: the row goes, nothing is asked.
    let equal = refresh_end(app, big, false);
    assert_eq!((equal.asked, equal.syncs), (0, 1), "{equal:?}");
    let add = |name: &str| {
        std::fs::write(project.join("big").join(name), "").expect("a file more");
    };
    // One file more: its row alone (the row, and whether it has children).
    add("new0.txt");
    let one = refresh_end(app, big, false);
    assert_eq!((one.asked, one.syncs), (2, 1), "{one:?}");
    // Two more: one read of `big` (whether it has children, their number, each child and
    // whether it has children).
    add("new1.txt");
    add("new2.txt");
    let changed = refresh_end(app, big, false);
    assert_eq!(
        (changed.asked, changed.syncs),
        (2 + 2 * 23, 1),
        "{changed:?}"
    );
    // One more, with `big` folded by the tree meanwhile: the finishing sync unfolds it with
    // its new rows, one read for both.
    add("new3.txt");
    let folded = refresh_end(app, big, true);
    assert_eq!((folded.asked, folded.syncs), (2 + 2 * 24, 1), "{folded:?}");
    assert_eq!(expanded(app, big), (true, true));
    assert!(!app.exists(&line(big)));
    resume(app);
    super::tests_explorer::agree(app);
}
