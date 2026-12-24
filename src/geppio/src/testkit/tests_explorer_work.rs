//! The Explorer's counted work: what a wheel step asks and builds in a tree of 100,000 rows
//! (twenty large folders, or five hundred small ones) as in one of 1,000; what folding and
//! unfolding a folder asks; what one row more, or one renamed, asks, and where the view stays;
//! an operation that changes many folders at once; a tree at rest.
use std::collections::HashMap;

use geppio_core::explorer::{ExplorerNode, ExplorerSession, NodeId, NodeKind};
use geppui::list::OVERSCAN;
use geppui::testing::ViewTest;
use gpui::{Modifiers, ScrollDelta, ScrollEvent, TestAppContext, point, px};

use super::tests_explorer::{
    Memory, agree, cursor, focus_tree, id_of, node, open_project_with, row_of, showing,
};
use super::tests_rest::{MEMORY_TICK, assert_at_rest};
use crate::explorer_rows::ROW;
use crate::explorer_took::Part;
use crate::explorer_tree::{ID, INLINE, Work};
use crate::workbench::Workbench;

/// The probe folder's files.
const PROBE: u64 = 10;

/// A session of `folders` folders of `files` files each, then a folder `probe` of
/// [`PROBE`] files, every folder unfolded; and the memory it was listed from.
fn large(folders: u64, files: u64) -> (ExplorerSession, Memory) {
    let root = node(1, "project".into(), NodeKind::Directory);
    let mut listings = HashMap::new();
    let folder = |f: u64| node(2 + f, format!("folder-{f:04}"), NodeKind::Directory);
    let mut top: Vec<_> = (0..folders).map(folder).collect();
    top.push(node(2 + folders, "probe".into(), NodeKind::Directory));
    listings.insert(NodeId(1), top);
    for f in 0..folders {
        let file = |i: u64| {
            let name = format!("file-{i:05}.txt");
            node(1000 + f * files + i, name, NodeKind::File)
        };
        listings.insert(NodeId(2 + f), (0..files).map(file).collect());
    }
    let probe = |i: u64| node(1_000_000 + i, format!("p{i:02}.txt"), NodeKind::File);
    listings.insert(NodeId(2 + folders), (0..PROBE).map(probe).collect());
    let mut bridge = Memory { root, listings };
    let mut session = ExplorerSession::new();
    session.select(&mut bridge);
    for f in 0..=folders {
        session.toggle(NodeId(2 + f), NodeKind::Directory, &mut bridge);
    }
    (session, bridge)
}

fn rows(folders: u64, files: u64) -> usize {
    (1 + folders * (files + 1) + 1 + PROBE) as usize
}

fn work(app: &ViewTest<Workbench>) -> Work {
    app.read(|wb, _| wb.explorer.tree.take_work())
}

/// A wheel step over the tree, at its left edge, its vertical middle.
pub(super) fn wheel(app: &mut ViewTest<Workbench>, dy: f32) {
    let tree = app.bounds(ID);
    let at = point(tree.left() + px(4.0), tree.center().y);
    app.cx().simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.0), px(dy))),
        modifiers: Modifiers::none(),
        ..Default::default()
    });
    app.settle();
}

/// One wheel step's work, the renders it should take, and the rows its frame laid out and
/// showed.
#[derive(Debug, PartialEq, Eq)]
struct Step {
    work: Work,
    expected: usize,
    laid: usize,
    shown: usize,
}

/// What each of 40 wheel steps of 10px asked of the Explorer over `large(folders, files)`.
/// A step draws the scroll's frame; when the row under the resting pointer changes, its
/// hover fill and tooltip go to the row now there, which draws one frame more.
fn scroll_work(cx: &mut TestAppContext, folders: u64, files: u64) -> Vec<Step> {
    let mut app = showing(cx, large(folders, files).0);
    assert_eq!(
        app.read(|wb, _| wb.explorer.tree.state().shown()),
        rows(folders, files)
    );
    let tree = app.bounds(ID);
    let pointer = f64::from(f32::from(tree.center().y - tree.top()));
    let scroll =
        |app: &ViewTest<Workbench>| app.read(|wb, _| wb.explorer.tree.state().list().scroll_top());
    let under = |scroll: f64| ((pointer + scroll) / f64::from(ROW)).floor();
    // The first wheel after the pointer arrived also draws for its arrival.
    wheel(&mut app, -10.0);
    work(&app);
    (0..40)
        .map(|_| {
            let before = scroll(&app);
            wheel(&mut app, -10.0);
            let after = scroll(&app);
            let (laid, shown) = app.read(|wb, _| {
                let list = wb.explorer.tree.state().list();
                (list.rendered_range().len(), list.visible_range().len())
            });
            Step {
                work: work(&app),
                expected: 1 + usize::from(under(before) != under(after)),
                laid,
                shown,
            }
        })
        .collect()
}

#[gpui::test]
fn scrolling_the_tree_reads_only_shown_rows(cx: &mut TestAppContext) {
    // 100,032 rows: the root, 20 folders of 5,000 files, and the probe.
    let large = scroll_work(cx, 20, 5000);
    for step in &large {
        let Step {
            work,
            expected,
            laid,
            shown,
        } = step;
        assert_eq!(
            (work.asked, work.syncs),
            (0, 0),
            "no question, no sync: {step:?}"
        );
        assert_eq!(work.renders, *expected, "one render per frame: {step:?}");
        assert!(shown <= laid && *laid <= shown + 2 * OVERSCAN, "{step:?}");
        assert_eq!(
            work.built,
            work.renders * laid,
            "each frame builds what it lays out"
        );
        assert_eq!((work.names, work.described), (work.built, work.built));
    }
    assert!(large.iter().any(|s| s.expected == 1) && large.iter().any(|s| s.expected == 2));
    // 100,012 rows: 500 folders of 199 files, and the probe.
    let small_folders = scroll_work(cx, 500, 199);
    assert_eq!(large, small_folders, "the same work for many small folders");
    // 1,032 rows.
    let small = scroll_work(cx, 20, 50);
    assert_eq!(large, small, "the same work for 1,032 rows and for 100,032");
}

/// What folding and then unfolding the probe folder asked, with the keys, in
/// `large(folders, files)`.
fn fold_and_unfold(cx: &mut TestAppContext, folders: u64, files: u64) -> (Work, Work) {
    let mut app = showing(cx, large(folders, files).0);
    let probe = NodeId(2 + folders);
    focus_tree(&mut app);
    app.update(|wb, _, cx| {
        wb.explorer.tree.select(probe);
        cx.notify();
    });
    app.press("down up");
    work(&app);
    app.press("left");
    let fold = work(&app);
    assert!(!app.read(|wb, _| wb.explorer.session().is_expanded(probe)));
    app.press("right");
    let unfold = work(&app);
    assert!(app.read(|wb, _| wb.explorer.session().is_expanded(probe)));
    agree(&app);
    (fold, unfold)
}

#[gpui::test]
fn folding_and_unfolding_a_folder_asks_about_its_rows_alone(cx: &mut TestAppContext) {
    let (fold, unfold) = fold_and_unfold(cx, 20, 5000);
    // A fold asks nothing; an unfold asks for the number of the folder's children, then for all
    // of them at once; each is one sync.
    assert_eq!((fold.asked, fold.syncs), (0, 1), "{fold:?}");
    assert_eq!(
        (unfold.asked, unfold.syncs),
        (1 + PROBE as usize, 1),
        "{unfold:?}"
    );
    assert_eq!(
        (fold, unfold),
        fold_and_unfold(cx, 20, 50),
        "the same at 1,032 rows as at 100,032"
    );
}

/// The first folder of [`large`], whose files the tests below change.
const FOLDER: NodeId = NodeId(2);

/// The id of a file made in the tests below, which no session of [`large`] has.
const MADE: NodeId = NodeId(3_000_000);

/// [`MADE`], called `name`.
fn made(name: &str) -> ExplorerNode {
    node(MADE.0, name.into(), NodeKind::File)
}

/// [`FOLDER`] is listed again after `change`, and the focus goes to `focus`, if any: what that
/// asked of the Explorer.
fn relist(
    app: &mut ViewTest<Workbench>,
    memory: &mut Memory,
    focus: Option<NodeId>,
    change: impl FnOnce(&mut Vec<ExplorerNode>),
) -> Work {
    change(memory.listings.get_mut(&FOLDER).expect("its files"));
    work(app);
    app.update(|wb, _, cx| {
        wb.explorer.update(None, |s| {
            s.load(FOLDER, memory);
            s.set_focus(focus);
        });
        cx.notify();
    });
    let asked = work(app);
    agree(app);
    asked
}

/// A file made in the middle of a folder, renamed to its end, then gone, as a write's listing
/// or a refresh brings them: each asks about the row that came, if one did, and about no other,
/// in a folder of 20,000 files as in one of 50.
#[gpui::test]
fn one_row_made_or_renamed_asks_about_itself_alone(cx: &mut TestAppContext) {
    for files in [50, 20_000] {
        let (session, mut memory) = large(2, files);
        let mut app = showing(cx, session);
        let middle = files as usize / 2;
        let came = relist(&mut app, &mut memory, Some(MADE), |nodes| {
            nodes.insert(middle, made(&format!("file-{:05}b.txt", middle - 1)));
        });
        assert_eq!(cursor(&app), Some(MADE));
        // The row, and whether it has children.
        assert_eq!((came.asked, came.syncs), (2, 1), "{files}: {came:?}");
        let moved = relist(&mut app, &mut memory, Some(MADE), |nodes| {
            nodes.remove(middle);
            nodes.push(made("zz.txt"));
        });
        assert_eq!(cursor(&app), Some(MADE), "the cursor goes with it");
        assert_eq!((moved.asked, moved.syncs), (2, 1), "{files}: {moved:?}");
        let gone = relist(&mut app, &mut memory, None, |nodes| {
            nodes.pop();
        });
        assert_eq!((gone.asked, gone.syncs), (0, 1), "{files}: {gone:?}");
    }
}

/// A file made and one renamed with the name form, in a project on the disk: the window takes each
/// write's result by asking about its row alone.
#[gpui::test]
fn a_write_from_the_name_form_asks_about_its_row_alone(cx: &mut TestAppContext) {
    let mut opened = open_project_with(cx, true, 6);
    let (app, project) = opened.parts();
    // Twice: the root, folded and unfolded again, has the cursor.
    app.click(&row_of(app, "<root>"));
    app.click(&row_of(app, "<root>"));
    app.click("explorer-new-file");
    app.type_text("f02b.txt");
    work(app);
    app.click("explorer-name-submit");
    let made = work(app);
    assert_eq!(made.asked, 2, "{made:?}");
    assert!(project.join("f02b.txt").exists());
    let file = id_of(app, "f02b.txt");
    focus_tree(app);
    app.press("f2");
    app.update(|wb, _, cx| {
        let field = &wb.explorer.form_field;
        field.update(cx, |field, cx| field.set_text("zz.txt", cx));
    });
    work(app);
    app.click("explorer-name-submit");
    let renamed = work(app);
    assert_eq!(renamed.asked, 2, "{renamed:?}");
    assert_eq!(id_of(app, "zz.txt"), file);
    agree(app);
}

/// The only file of a folder, renamed: the folder is without rows for a moment, so it is asked
/// about them (whether it has any, their number, the file), and it stays unfolded.
#[gpui::test]
fn the_only_file_of_a_folder_renamed_shows_under_its_new_name(cx: &mut TestAppContext) {
    let (session, mut memory) = large(1, 1);
    let mut app = showing(cx, session);
    let file = NodeId(1000);
    let asked = relist(&mut app, &mut memory, Some(file), |nodes| {
        nodes[0] = node(file.0, "zz.txt".into(), NodeKind::File);
    });
    assert_eq!((asked.asked, asked.syncs), (3, 1), "{asked:?}");
    assert_eq!(cursor(&app), Some(file));
    assert_eq!(id_of(&app, "zz.txt"), file);
}

/// A folder where one row came while its progress row shows: the progress row has the first place
/// among the folder's, so they are read again, and all of them stay when it goes.
#[gpui::test]
fn one_row_made_while_the_progress_row_shows_takes_its_own_place(cx: &mut TestAppContext) {
    let (session, mut memory) = large(1, 50);
    let mut app = showing(cx, session);
    let listing = crate::explorer_tree::Shown {
        ticket: 1,
        folder: FOLDER,
        count: 4096,
    };
    app.update(|wb, _, cx| {
        assert!(wb.explorer.tree.show_listing(listing));
        cx.notify();
    });
    let nodes = memory.listings.get_mut(&FOLDER).expect("its files");
    nodes.insert(25, made("file-00024b.txt"));
    app.update(|wb, _, cx| {
        wb.explorer.update(None, |s| {
            s.load(FOLDER, &mut memory);
        });
        let state = wb.explorer.tree.state();
        let folder = state.index_of(FOLDER.0).expect("its row");
        let below = [1, 2].map(|at| state.row(folder + at).map(|(key, _)| key));
        let expected = [FOLDER.0 | INLINE, 1000].map(Some);
        assert_eq!(below, expected, "the progress row, then the first file");
        assert!(wb.explorer.tree.end_listing());
        cx.notify();
    });
    agree(&app);
}

/// The project of [`large`], two folders of 50 files, with [`FOLDER`] moved into a folder
/// `outer`, those three unfolded; and the memory it was listed from.
fn nested() -> (ExplorerSession, Memory) {
    let (_, mut memory) = large(2, 50);
    let outer = node(4_000_000, "outer".into(), NodeKind::Directory);
    let id = outer.id;
    let top = memory.listings.get_mut(&NodeId(1)).expect("the root's");
    let folder = std::mem::replace(&mut top[0], outer);
    assert_eq!(folder.id, FOLDER);
    memory.listings.insert(id, vec![folder]);
    let mut session = ExplorerSession::new();
    session.select(&mut memory);
    for folder in [id, FOLDER, NodeId(3)] {
        session.toggle(folder, NodeKind::Directory, &mut memory);
    }
    (session, memory)
}

/// A folder inside another shows a row that came as one of the root does. Listed again while the
/// folder above it is folded, together with one that shows, it asks nothing, and its new row shows
/// when the one above unfolds.
#[gpui::test]
fn a_folder_inside_another_shows_its_new_row_at_once_or_when_that_one_unfolds(
    cx: &mut TestAppContext,
) {
    let (session, mut memory) = nested();
    let mut app = showing(cx, session);
    let shows =
        |app: &ViewTest<Workbench>| app.read(|wb, _| wb.explorer.tree.state().index_of(MADE.0));
    let came = relist(&mut app, &mut memory, None, |nodes| {
        nodes.push(made("zz.txt"));
    });
    assert_eq!((came.asked, came.syncs), (2, 1), "{came:?}");
    assert!(shows(&app).is_some(), "at once");
    let gone = relist(&mut app, &mut memory, None, |nodes| {
        nodes.pop();
    });
    assert_eq!((gone.asked, gone.syncs), (0, 1), "{gone:?}");
    app.click(&row_of(&app, "outer"));
    for (folder, id) in [(FOLDER, MADE.0), (NodeId(3), MADE.0 + 1)] {
        let nodes = memory.listings.get_mut(&folder).expect("its files");
        nodes.push(node(id, "zz.txt".into(), NodeKind::File));
    }
    work(&app);
    app.update(|wb, _, cx| {
        wb.explorer.update(None, |s| {
            for folder in [FOLDER, NodeId(3)] {
                s.load(folder, &mut memory);
            }
        });
        cx.notify();
    });
    let both = work(&app);
    assert_eq!((both.asked, both.syncs), (2, 1), "{both:?}");
    assert_eq!(both.relisted, 1, "the one that shows, alone");
    agree(&app);
    assert_eq!(shows(&app), None, "under the folded one");
    app.click(&row_of(&app, "outer"));
    agree(&app);
    assert!(shows(&app).is_some(), "once it unfolds");
}

/// The rows the last frame showed: the first one, and whether [`MADE`] is among them.
fn in_view(app: &ViewTest<Workbench>) -> (Option<NodeId>, bool) {
    app.read(|wb, _| {
        let state = wb.explorer.tree.state();
        let shown = state.list().visible_range();
        let mut rows = shown.filter_map(|row| state.row(row).map(|(key, _)| NodeId(key)));
        let first = rows.next();
        (first, first == Some(MADE) || rows.any(|id| id == MADE))
    })
}

/// A row that comes above the view leaves the rows on screen where they are; one that takes
/// the focus, as a file just made does, scrolls into view.
#[gpui::test]
fn a_row_added_above_the_view_moves_the_view_only_to_show_itself(cx: &mut TestAppContext) {
    for focus in [None, Some(MADE)] {
        let (session, mut memory) = large(1, 5000);
        let mut app = showing(cx, session);
        wheel(&mut app, -30_000.0);
        let (first, _) = in_view(&app);
        assert_ne!(first, Some(NodeId(1)), "scrolled away from the top");
        relist(&mut app, &mut memory, focus, |nodes| {
            nodes.insert(0, made("a.txt"));
        });
        let (now, shown) = in_view(&app);
        assert_eq!(shown, focus.is_some());
        assert_eq!(now == first, focus.is_none(), "{now:?}");
    }
}

/// The first file on screen, renamed to the end of a long folder, is still on screen, with the
/// focus.
#[gpui::test]
fn the_first_file_on_screen_stays_in_view_when_it_is_renamed(cx: &mut TestAppContext) {
    let (session, mut memory) = large(1, 5000);
    let mut app = showing(cx, session);
    // The file that the test follows, among the others.
    relist(&mut app, &mut memory, Some(MADE), |nodes| {
        nodes.insert(2_000, made("file-01999b.txt"));
    });
    let row =
        |app: &ViewTest<Workbench>| app.read(|wb, _| wb.explorer.tree.state().index_of(MADE.0));
    let at = row(&app).expect("a row");
    app.update(|wb, _, cx| {
        let list = wb.explorer.tree.state().list();
        list.scroll_to(at, geppui::ScrollTo::Top);
        cx.notify();
    });
    assert_eq!(in_view(&app), (Some(MADE), true), "the first on screen");
    relist(&mut app, &mut memory, Some(MADE), |nodes| {
        nodes.remove(2_000);
        nodes.push(made("zz.txt"));
    });
    assert!(row(&app).is_some_and(|now| now > at + 2_000), "far away");
    assert!(in_view(&app).1, "and on screen");
    assert_eq!(cursor(&app), Some(MADE));
}

/// The folders that one operation changes are changed one by one while the rows below them move
/// ten times at most: once for a file that came, twice for a renamed one. The tree then asks
/// about the rows that came alone. Past that it reads all its rows again, once.
#[gpui::test]
fn an_operation_reads_the_tree_again_only_past_ten_moves(cx: &mut TestAppContext) {
    let cases = [
        (50, false, 10, false),
        (5000, false, 11, true),
        (5000, true, 5, false),
        (50, true, 6, true),
    ];
    for (files, renamed, changed, whole) in cases {
        let (session, mut memory) = large(20, files);
        let mut app = showing(cx, session);
        // Folders listed again in one operation, each with one file more, or with its last file
        // renamed.
        for f in 0..changed {
            let listed = memory.listings.entry(NodeId(2 + f)).or_default();
            if renamed {
                listed.pop();
            }
            listed.push(node(2_000_000 + f, "zz.txt".into(), NodeKind::File));
        }
        work(&app);
        app.update(|wb, _, cx| {
            wb.explorer.update(None, |s| {
                for f in 0..changed {
                    s.load(NodeId(2 + f), &mut memory);
                }
            });
            cx.notify();
        });
        let work = work(&app);
        assert_eq!(work.syncs, 1);
        agree(&app);
        let shown = app.read(|wb, _| wb.explorer.tree.state().shown());
        let more = if renamed { 0 } else { changed as usize };
        assert_eq!(shown, rows(20, files) + more);
        // Every row, and how many the top of the tree, the root and its 21 folders have; or each
        // row that came, and whether it has children.
        let asked = if whole {
            shown + 23
        } else {
            2 * changed as usize
        };
        assert_eq!(work.asked, asked, "{changed} of {files} files: {work:?}");
    }
}

/// The file with the cursor went, with the folder it was in: the cursor goes to the nearest
/// folder above that is still there. So it does in an operation that changed many folders,
/// after which the tree reads its rows again.
#[gpui::test]
fn the_cursor_of_an_item_that_went_is_on_the_nearest_folder_left(cx: &mut TestAppContext) {
    let (left, deep, file) = (NodeId(5), NodeId(900), NodeId(901));
    for changed in [1, 12] {
        let (mut session, mut memory) = large(20, 5);
        let without = memory.listings[&left].clone();
        let folder = node(deep.0, "deep".into(), NodeKind::Directory);
        let last = node(file.0, "last.txt".into(), NodeKind::File);
        memory.listings.entry(left).or_default().push(folder);
        memory.listings.insert(deep, vec![last]);
        session.load(left, &mut memory);
        session.toggle(deep, NodeKind::Directory, &mut memory);
        let mut app = showing(cx, session);
        app.update(|wb, _, cx| {
            wb.explorer.tree.select(file);
            cx.notify();
        });
        assert_eq!(cursor(&app), Some(file));
        memory.listings.insert(left, without);
        for other in (10..).take(changed - 1) {
            let more = node(2_000_000 + other, "zz.txt".into(), NodeKind::File);
            memory.listings.entry(NodeId(other)).or_default().push(more);
        }
        app.update(|wb, _, cx| {
            wb.explorer.update(None, |s| {
                for id in (10..).take(changed - 1).chain([left.0]) {
                    s.load(NodeId(id), &mut memory);
                }
            });
            cx.notify();
        });
        agree(&app);
        assert_eq!(cursor(&app), Some(left), "{changed} folders changed");
    }
}

#[gpui::test]
fn the_state_lists_the_first_rows_and_the_tree_says_where_it_is(cx: &mut TestAppContext) {
    use crate::explorer_trace::TRACED_ROWS;
    use serde_json::json;
    let listed = |app: &ViewTest<Workbench>| {
        let state = app.read(|wb, _| wb.trace_explorer());
        state["rows"].as_array().cloned().unwrap_or_default()
    };
    // 24 rows: every one, in order, with its name, level, kind and unfolded state.
    let small = showing(cx, large(2, 5).0);
    let all = listed(&small);
    assert_eq!(all.len(), rows(2, 5));
    assert_eq!(all[1], json!(["folder-0000", 2, "directory", true]));
    assert_eq!(all[2], json!(["file-00000.txt", 3, "file", false]));
    // 100,032 rows: the first ones alone.
    let mut app = showing(cx, large(20, 5000).0);
    let first = listed(&app);
    assert_eq!(first.len(), TRACED_ROWS);
    assert_eq!(first[1], json!(["folder-0000", 2, "directory", true]));
    assert_eq!(first[255], json!(["file-00253.txt", 3, "file", false]));
    // The tree says how many rows it shows, where it is in its range and what it built.
    let tree = |app: &ViewTest<Workbench>| app.read(|wb, _| wb.trace_explorer_tree());
    let at_top = tree(&app);
    assert_eq!(at_top["rows"], rows(20, 5000));
    assert_eq!(at_top["top"], 0.0);
    let max = at_top["max"].as_f64().unwrap_or_default();
    assert!(max > f64::from(ROW) * 99_000.0, "{at_top}");
    let length = |range: &serde_json::Value| {
        let at = |i: usize| range[i].as_u64().unwrap_or_default();
        at(1).saturating_sub(at(0))
    };
    let (shown, built) = (length(&at_top["shown"]), length(&at_top["built"]));
    assert!(shown > 0 && shown <= built && built <= shown + 2 * OVERSCAN as u64);
    wheel(&mut app, -300.0);
    let moved = tree(&app);
    assert_eq!(
        (&moved["top"], &moved["max"]),
        (&json!(300.0), &at_top["max"])
    );
    assert!(moved["shown"][0].as_u64() > at_top["shown"][0].as_u64());
    // The application's state, which the test channel and the trace read, holds both: the
    // first rows and the tree's place.
    let state = app.update(|wb, window, cx| wb.app_state(0.0, window, cx));
    let listed = state["explorer"]["rows"].as_array().map_or(0, Vec::len);
    assert_eq!(listed, TRACED_ROWS);
    assert_eq!(state["explorerTree"], moved);
}

/// The state says how long the tree has held the interface's thread in all: each change adds to
/// one sum and each progress row shown or taken away to the other; a scroll adds nothing.
#[gpui::test]
fn the_state_adds_up_how_long_the_tree_held_the_thread(cx: &mut TestAppContext) {
    let (session, mut memory) = large(20, 5000);
    let mut app = showing(cx, session);
    let took = |app: &ViewTest<Workbench>| {
        let state = app.read(|wb, _| wb.trace_explorer_tree());
        ["syncUs", "progressUs"].map(|sum| state[sum].as_u64().expect("microseconds"))
    };
    let mut before = took(&app);
    assert!(before[0] > 0, "100,032 rows read");
    wheel(&mut app, -300.0);
    assert_eq!(took(&app), before, "a scroll");
    let mut grew = |app: &ViewTest<Workbench>, sum: usize, what: &str| {
        let now = took(app);
        assert!(now[sum] > before[sum], "{what}: {now:?} after {before:?}");
        assert_eq!(now[1 - sum], before[1 - sum], "{what}: the other sum");
        before = now;
    };
    for what in ["folded", "unfolded"] {
        app.update(|wb, _, cx| {
            wb.explorer.update(None, |s| {
                s.toggle(FOLDER, NodeKind::Directory, &mut memory);
            });
            cx.notify();
        });
        grew(&app, 0, what);
    }
    let listing = crate::explorer_tree::Shown {
        ticket: 1,
        folder: FOLDER,
        count: 4096,
    };
    app.update(|wb, _, _| assert!(wb.explorer.tree.show_listing(listing)));
    grew(&app, 1, "the progress row shown");
    app.update(|wb, _, _| assert!(wb.explorer.tree.end_listing()));
    grew(&app, 1, "the progress row gone");
}

/// The state says the longest that the tree has held the interface's thread at once since the
/// last operation started: what it does in one turn counts together, what it does after a frame
/// drew it counts apart, and an operation looks for the longest anew.
#[gpui::test]
fn the_state_says_the_longest_the_tree_held_the_thread_at_once(cx: &mut TestAppContext) {
    let mut opened = open_project_with(cx, true, 6);
    let (app, _) = opened.parts();
    let times = |app: &ViewTest<Workbench>| app.read(|wb, _| wb.explorer.tree.took().times());
    let long = std::time::Duration::from_secs(3600);
    let listing = crate::explorer_tree::Shown {
        ticket: 1,
        folder: id_of(app, "<root>"),
        count: 4096,
    };
    for _ in 0..2 {
        // The progress row comes and goes in one turn, an hour of work besides.
        app.update(|wb, _, cx| {
            let tree = &mut wb.explorer.tree;
            tree.took().add(Part::Change, long);
            assert!(tree.show_listing(listing) && tree.end_listing());
            cx.notify();
        });
    }
    let after = times(app);
    assert!(after.changes >= 2 * long, "{after:?}");
    assert!(after.longest_stop > long, "one turn: {after:?}");
    assert!(after.longest_stop < 2 * long, "a frame between: {after:?}");
    let state = app.read(|wb, _| wb.trace_explorer_tree());
    let longest = u64::try_from(after.longest_stop.as_micros()).ok();
    assert_eq!(state["longestStopUs"].as_u64(), longest);
    app.click("explorer-refresh");
    let after = times(app);
    assert!(after.longest_stop < long, "an operation: {after:?}");
}

#[gpui::test]
fn an_idle_explorer_asks_for_no_frame(cx: &mut TestAppContext) {
    let mut app = showing(cx, large(20, 5000).0);
    // Motion on, in the active window.
    app.update_appearance(|appearance| appearance.reduced_motion = false);
    app.activate();
    focus_tree(&mut app);
    app.press("down down pagedown");
    wheel(&mut app, -300.0);
    // The window's own motions after the first key end (they ease for some 200ms).
    app.advance(std::time::Duration::from_millis(400));
    let frames = app.cx().update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(frames, 0, "no frame was asked for");
    // What the steps left, 400ms on: the project memory's tick and its wait (1.1s and 0.2s
    // away), and a tooltip's delay that the scroll cancelled (nothing waits for it); time
    // moves to the tick.
    let fired = app.fire_timers();
    let tick = MEMORY_TICK[1] - std::time::Duration::from_millis(400);
    assert_eq!(
        (fired.awaited, fired.unawaited, fired.elapsed),
        (2, 1, tick),
        "{fired:?}"
    );
    // Then nothing but the tick stays armed (its rounds redraw the window: Issue #20 step 5
    // removes it), and no frame is asked for.
    assert_at_rest(&mut app, &[]);
    let frames = app.cx().update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(frames, 0, "still none");
}

/// The pointer crossing file rows, each of which shows its rename pencil while the pointer is
/// over it (a hover that changes the row's layout): each row it comes onto costs one render
/// of the rows laid out, asks the tree nothing and syncs nothing; the pencil shows there and
/// goes from the row it left.
#[gpui::test]
fn the_pointer_crossing_rows_draws_their_pencils_in_one_frame_each(cx: &mut TestAppContext) {
    let mut opened = open_project_with(cx, true, 6);
    let (app, _) = opened.parts();
    let names = [
        "f00.txt", "f01.txt", "f02.txt", "f03.txt", "f04.txt", "f05.txt",
    ];
    let pencil = |app: &mut ViewTest<Workbench>, name: &str| {
        let id = format!("explorer-rename-{}", id_of(app, name).0);
        app.bounds(&id).size.width
    };
    app.hover(&row_of(app, names[0]));
    work(app);
    let laid = app.read(|wb, _| wb.explorer.tree.state().list().rendered_range().len());
    for pair in names.windows(2) {
        let requested = app.frames_requested();
        app.hover(&row_of(app, pair[1]));
        let crossed = work(app);
        assert_eq!((crossed.asked, crossed.syncs), (0, 0), "{crossed:?}");
        assert_eq!((crossed.renders, crossed.built), (1, laid), "{crossed:?}");
        assert_eq!(
            app.frames_requested() - requested,
            1,
            "one frame per row crossed"
        );
        assert!(
            pencil(app, pair[1]) > px(0.0),
            "the pencil shows under the pointer"
        );
        assert_eq!(
            pencil(app, pair[0]),
            px(0.0),
            "and goes from the row it left"
        );
    }
}

/// What type-ahead read over `large(folders, files)`, from the project's row: a key that
/// matches nothing, then (once the typed text lapsed) a key that matches the next row, then
/// a second key that matches the row after it.
fn typed_work(cx: &mut TestAppContext, folders: u64, files: u64) -> [usize; 3] {
    let mut app = showing(cx, large(folders, files).0);
    focus_tree(&mut app);
    app.press("home");
    work(&app);
    let typed = |app: &mut ViewTest<Workbench>, keys: &str| {
        app.press(keys);
        work(app).folded
    };
    let miss = typed(&mut app, "z");
    app.advance(std::time::Duration::from_secs(1));
    // `folder-0000` is the next row; `file-00000.txt`, the row after it, is the first that
    // starts with `fi`.
    let near = typed(&mut app, "f");
    let next = typed(&mut app, "i");
    [miss, near, next]
}

#[gpui::test]
fn type_ahead_reads_the_rows_it_passes_and_a_miss_reads_each_row_once(cx: &mut TestAppContext) {
    for (folders, files) in [(20, 50), (20, 5000)] {
        let [miss, near, next] = typed_work(cx, folders, files);
        assert_eq!(miss, rows(folders, files), "a miss reads every row once");
        assert_eq!(
            (near, next),
            (1, 2),
            "a match reads the rows from the cursor to it"
        );
    }
}
