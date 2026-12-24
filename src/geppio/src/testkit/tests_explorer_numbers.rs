//! The Explorer's numbers: the ceiling's and the depth's messages name their number with the
//! language's digit grouping; a new root's listing shows its progress with Stop on the line
//! under the tree, since the root is not a row yet; a folder of 20,000 files lists and
//! scrolls with the tree's work counted, the same as at 1,000 apart from the questions about
//! the folder's own rows.
use std::collections::HashMap;
use std::sync::Arc;

use geppio_core::explorer::limits::{DEPTH, TOTAL};
use geppio_core::explorer::{ExplorerBridge, ExplorerError, ExplorerNode, ExplorerSession};
use geppio_core::explorer::{Listed, NodeId, NodeKind};
use geppui::testing::ViewTest;
use gpui::{Role, SharedString, TestAppContext};

use super::tests::assert_ids_are_sound;
use super::tests_explorer::{
    Memory, TR, agree, element, id_of, node, open_project, open_project_with, row_of, showing,
};
use super::tests_explorer_listing::{
    folder_of, in_flight, line, listing_text, pause, release, report, resume, status, stop,
};
use super::tests_explorer_work::wheel;
use super::tests_rest::assert_at_rest;
use crate::explorer_tree::Work;
use crate::i18n::{Locale, Msg, Preference, Text, TextArg};
use crate::workbench::Workbench;

/// A bridge over [`Memory`] whose listings of some folders are refused.
struct Refusing {
    memory: Memory,
    refused: HashMap<NodeId, ExplorerError>,
}

impl ExplorerBridge for Refusing {
    fn select(&mut self) -> Result<Option<ExplorerNode>, ExplorerError> {
        self.memory.select()
    }
    fn list(&mut self, root: NodeId, id: NodeId) -> Result<Arc<Listed>, ExplorerError> {
        match self.refused.get(&id) {
            Some(error) => Err(*error),
            None => self.memory.list(root, id),
        }
    }
    fn release(&mut self, root: NodeId) -> Result<(), ExplorerError> {
        self.memory.release(root)
    }
}

/// A project whose folder `full` was refused at the ceiling and `deep` at the depth, both
/// unfolded to show it.
fn refusals() -> ExplorerSession {
    let root = node(1, "project".into(), NodeKind::Directory);
    let folders = vec![
        node(2, "deep".into(), NodeKind::Directory),
        node(3, "full".into(), NodeKind::Directory),
    ];
    let mut bridge = Refusing {
        memory: Memory {
            root,
            listings: HashMap::from([(NodeId(1), folders)]),
        },
        refused: HashMap::from([
            (NodeId(2), ExplorerError::Depth),
            (NodeId(3), ExplorerError::Limit),
        ]),
    };
    let mut session = ExplorerSession::new();
    session.select(&mut bridge);
    session.toggle(NodeId(2), NodeKind::Directory, &mut bridge);
    session.toggle(NodeId(3), NodeKind::Directory, &mut bridge);
    session
}

/// What is said of folders refused for two reasons: a message for each, with its own folders.
#[test]
fn each_reason_is_said_with_its_own_folders() {
    let both = [NodeId(2), NodeId(3)];
    let said = crate::explorer_progress::refusals(&both, &refusals(), TR);
    let of = |folder: &str, why: ExplorerError| {
        let folder = TextArg::from(folder.to_owned());
        Text::with(Msg::ExplorerRowTitle, [folder, why.text().into()])
    };
    let deep = of("deep", ExplorerError::Depth);
    assert_eq!(said, [deep, of("full", ExplorerError::Limit)]);
}

#[gpui::test]
fn the_ceiling_message_names_the_number_in_both_languages(cx: &mut TestAppContext) {
    for (preference, locale, ceiling) in [
        (Preference::PtBr, Locale::PtBr, "300.000"),
        (Preference::En, Locale::En, "300,000"),
    ] {
        let options = crate::options::Options {
            language: Some(preference),
            ..super::options()
        };
        let mut app = super::open_with(cx, options);
        app.click("app-geppio-code");
        app.update(|wb, _, cx| {
            wb.explorer.update(None, |s| s.replace_with(refusals()));
            cx.notify();
        });
        // The message by its id, with the number as the formatter writes it.
        let expected = |msg: Msg, n: usize| {
            let n = geppio_i18n::number(locale, n as u64);
            SharedString::from(geppio_i18n::format(locale, msg, &[&n]))
        };
        let full = element(&mut app, &line(NodeId(3)));
        assert_eq!(full.role, Some(Role::TreeItem));
        assert_eq!(full.name, Some(expected(Msg::ExplorerErrorLimit, TOTAL)));
        assert_eq!(geppio_i18n::number(locale, TOTAL as u64), ceiling);
        let deep = element(&mut app, &line(NodeId(2))).name;
        assert_eq!(deep, Some(expected(Msg::ExplorerErrorDepth, DEPTH - 1)));
        assert!(deep.is_some_and(|name| name.contains("31")));
        assert!(app.exists(&format!("explorer-retry-{}", 3)));
    }
}

/// The line under the tree that shows a listing whose folder is not a row.
const LISTING: &str = "explorer-listing";

#[gpui::test]
fn the_new_root_listing_shows_its_progress_and_stops(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let old = id_of(app, "<root>");
    // The folder opened again: a new root, which the tree does not show until its listing
    // ends.
    pause(app);
    app.click("explorer-pick");
    let listing = in_flight(app);
    assert_eq!(status(app), Some(TR.t(Msg::ExplorerLoading)));
    assert!(!app.exists(LISTING));
    // The window knows the new root only by the id its reports carry.
    let root = NodeId(1 << 40);
    report(app, &listing, root, 4096);
    let shown = element(app, LISTING);
    assert_eq!(shown.name, Some(listing_text(4096)));
    assert_eq!(
        listing_text(4096),
        TR.f(Msg::ExplorerListingOther, &["4.096"])
    );
    // It takes the place of the status line, and is only read while the listing goes on.
    assert_eq!((status(app), shown.live), (None, None));
    let button = element(app, &stop(root));
    assert_eq!(button.role, Some(Role::Button));
    assert!(!button.states.contains(&"disabled"));
    assert_ids_are_sound(app, "the new root's listing on the line under the tree");
    report(app, &listing, root, 8192);
    assert_eq!(element(app, LISTING).name, Some(listing_text(8192)));
    // A Stop drawn for another operation does nothing to this one.
    app.update(|wb, _, cx| wb.explorer_stop_listing(listing.ticket() + 1, cx));
    assert!(!listing.is_stopping());
    // Stop: the listing ends at its next entry or page, here before it reads anything.
    app.click(&stop(root));
    assert!(listing.is_stopping());
    resume(app);
    assert!(!app.exists(LISTING));
    let (new, open) = app.read(|wb, _| {
        let session = wb.explorer.session();
        let root = session.root().map(|root| root.id);
        (root, root.is_some_and(|root| session.is_expanded(root)))
    });
    assert!(new.is_some() && new != Some(old), "the new root shows");
    assert!(!open, "stopped, it shows collapsed");
    assert_eq!(status(app), Some(TR.t(Msg::ExplorerListingStopped)));
    agree(app);
}

/// While Edit locks the Workbench's Explorer widget, the Stop of the line under the tree is
/// off and a press on it stops nothing; once Edit ends, it stops the listing.
#[gpui::test]
fn the_new_root_listing_s_stop_is_off_in_edit(cx: &mut TestAppContext) {
    let mut opened = open_project_with(cx, false, 0);
    let (app, _) = opened.parts();
    pause(app);
    app.click("explorer-pick");
    let listing = in_flight(app);
    let root = NodeId(1 << 40);
    report(app, &listing, root, 4096);
    app.click("edit-layout");
    assert!(app.read(|wb, _| wb.editing()));
    let button = element(app, &stop(root));
    assert!(button.states.contains(&"disabled"), "{:?}", button.states);
    app.click(&stop(root));
    assert!(!listing.is_stopping(), "a press on it stops nothing");
    app.click("edit-cancel");
    assert!(!element(app, &stop(root)).states.contains(&"disabled"));
    app.click(&stop(root));
    assert!(listing.is_stopping());
    resume(app);
    assert!(!app.exists(LISTING));
}

/// The count said when a listing that showed its progress ends is grouped as the language
/// writes numbers: "1.000 itens listados." in pt-BR.
#[gpui::test]
fn the_count_said_at_the_end_of_a_listing_is_grouped(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    folder_of(&project, "big", 1000);
    app.click("explorer-refresh");
    let big = id_of(app, "big");
    pause(app);
    app.click(&row_of(app, "big"));
    let listing = in_flight(app);
    report(app, &listing, big, 512);
    release(app);
    let said = TR.f(Msg::ExplorerListedOther, &["1.000"]);
    assert_eq!(status(app), Some(said.clone()));
    let announced = app.read(|wb, _| wb.explorer.listing.announced().cloned());
    assert_eq!(announced.map(|text| TR.text(&text)), Some(said));
    resume(app);
}

/// A project of one folder, `big`, of `files` files, shown folded and not listed yet; and the
/// memory it lists from.
fn one_big_folder(files: u64) -> (ExplorerSession, Memory) {
    let root = node(1, "project".into(), NodeKind::Directory);
    let big = node(2, "big".into(), NodeKind::Directory);
    let file = |i: u64| node(100 + i, format!("f{i:05}.txt"), NodeKind::File);
    let listings = HashMap::from([
        (
            NodeId(1),
            vec![big, node(3, "z.txt".into(), NodeKind::File)],
        ),
        (NodeId(2), (0..files).map(file).collect()),
    ]);
    let mut memory = Memory { root, listings };
    let mut session = ExplorerSession::new();
    session.select(&mut memory);
    (session, memory)
}

fn work(app: &ViewTest<Workbench>) -> Work {
    app.read(|wb, _| wb.explorer.tree.take_work())
}

/// What listing `big` (its listing arriving and the folder unfolding, as at the end of the
/// operation that listed it) asked of the Explorer, then what each of 40 wheel steps over it
/// asked, with the rows each frame laid out.
fn list_and_scroll(
    cx: &mut TestAppContext,
    files: u64,
) -> (Work, Vec<(Work, usize)>, ViewTest<Workbench>) {
    let (session, mut memory) = one_big_folder(files);
    let mut app = showing(cx, session);
    let big = NodeId(2);
    work(&app);
    app.update(|wb, _, cx| {
        wb.explorer.update(Some(big), |s| {
            s.toggle(big, NodeKind::Directory, &mut memory)
        });
        cx.notify();
    });
    let listed = work(&app);
    let shown = app.read(|wb, _| wb.explorer.tree.state().shown());
    assert_eq!(
        shown,
        files as usize + 3,
        "the root, big, its files and z.txt"
    );
    agree(&app);
    // The first wheel after the pointer arrived also draws for its arrival.
    wheel(&mut app, -10.0);
    work(&app);
    let steps = (0..40)
        .map(|_| {
            wheel(&mut app, -240.0);
            let laid = app.read(|wb, _| wb.explorer.tree.state().list().rendered_range().len());
            (work(&app), laid)
        })
        .collect();
    (listed, steps, app)
}

#[gpui::test]
fn a_folder_of_20000_files_lists_and_scrolls_at_the_shown_rows(cx: &mut TestAppContext) {
    let (listed, steps, mut app) = list_and_scroll(cx, 20_000);
    // At rest after it all, once what the steps left came due (the tooltip's delay, the
    // project memory's wait): no frame asked for, no task, no timer but the memory's tick.
    app.fire_timers();
    assert_at_rest(&mut app, &[]);
    // The listing: one sync; the folder's own rows asked about (their number, then all of them
    // at once), never the others; the rows on screen built. The rows given grow with the folder:
    // the tree names each new row once, which is accepted; nothing else grows with it.
    assert_eq!(listed.syncs, 1, "{listed:?}");
    assert_eq!(listed.asked, 1 + 20_000, "{listed:?}");
    // The folder's line and listing are looked up once for all its questions.
    assert_eq!(listed.recomputed, 1, "{listed:?}");
    for (work, laid) in &steps {
        assert_eq!((work.asked, work.syncs), (0, 0), "{work:?}");
        assert_eq!(work.built, work.renders * laid, "{work:?}");
    }
    let (small, small_steps, _) = list_and_scroll(cx, 1_000);
    assert_eq!(small.asked, 1 + 1_000, "{small:?}");
    let without_questions = |w: Work| Work { asked: 0, ..w };
    assert_eq!(
        without_questions(listed),
        without_questions(small),
        "the same work at 1,000 files, but for the questions about the folder's own rows"
    );
    assert_eq!(
        steps, small_steps,
        "every wheel step the same at 1,000 files"
    );
}
