//! The Explorer over the windowed tree: the keys and the pointer, what assistive technology
//! reads, a folder's lines, the session and the tree unfolding the same folders, the ids on
//! screen, rows built late, the focus kept by key, the indentation and its limit, Edit and
//! the static copy under the floating Sidebar. The counted work is in `tests_explorer_work`.
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use geppio_core::explorer::write::Mutation;
use geppio_core::explorer::{
    ExplorerBridge, ExplorerError, ExplorerNode, ExplorerSession, Listed, NodeId, NodeKind,
};
use geppio_core::git::{GitChange, GitSnapshot, GitStatus};
use geppui::RowKey;
use geppui::testing::ViewTest;
use geppui::tree::{DISCLOSURE_ICON, DISCLOSURE_WIDTH};
use gpui::{Bounds, Modifiers, MouseButton, Pixels, Role, TestAppContext, point, px, size};

use super::Profile;
#[cfg(windows)]
use super::tests_document_follow::notice;
use crate::explorer_rows::ROW;
use crate::explorer_tree::{ID, INLINE};
use crate::i18n::{Locale, Msg, Preference, Tr};
use crate::workbench::Workbench;

/// The window's language in these tests, whatever the machine's.
pub(super) const TR: Tr = Tr(Locale::PtBr);

/// A session served from memory: a root and the listings of its folders.
pub(super) struct Memory {
    pub root: ExplorerNode,
    pub listings: HashMap<NodeId, Vec<ExplorerNode>>,
}

impl ExplorerBridge for Memory {
    fn select(&mut self) -> Result<Option<ExplorerNode>, ExplorerError> {
        Ok(Some(self.root.clone()))
    }
    fn list(&mut self, _: NodeId, id: NodeId) -> Result<Arc<Listed>, ExplorerError> {
        self.listings
            .get(&id)
            .cloned()
            .map(Listed::shared)
            .ok_or(ExplorerError::Unavailable)
    }
    fn release(&mut self, _: NodeId) -> Result<(), ExplorerError> {
        Ok(())
    }
}

pub(super) fn node(id: u64, name: String, kind: NodeKind) -> ExplorerNode {
    ExplorerNode {
        id: NodeId(id),
        name: name.into(),
        kind,
    }
}

/// The test windows' options: no profile, and the window's language fixed.
pub(super) fn options() -> crate::options::Options {
    crate::options::Options {
        language: Some(Preference::PtBr),
        ..super::options()
    }
}

/// GeppIO Code showing `session` in its Explorer, with no grant behind it (nothing here
/// reaches the disk).
pub(super) fn showing(cx: &mut TestAppContext, session: ExplorerSession) -> ViewTest<Workbench> {
    let mut app = super::open_with(cx, options());
    app.click("app-geppio-code");
    app.update(|wb, _, cx| {
        wb.explorer.update(None, |s| s.replace_with(session));
        cx.notify();
    });
    app
}

/// Gives the tree the keyboard focus, as a press on it would.
pub(super) fn focus_tree(app: &mut ViewTest<Workbench>) {
    app.update(|_, window, cx| {
        let handle = geppui::focus::handle(ID, window, cx);
        window.focus(&handle, cx);
    });
}

/// A project on disk, opened in GeppIO Code's Explorer or the Workbench's Explorer widget:
/// `docs/` (empty), `src/` with `lib.rs` and `main.rs`, `notes.txt`, `README.md`, and
/// `extra` more files `f00.txt`, `f01.txt`… The window, which the folders outlive.
pub(super) struct Opened {
    app: ViewTest<Workbench>,
    pub project: Profile,
    pub profile: Profile,
}

impl Opened {
    /// The window, and the project folder's path.
    pub(super) fn parts(&mut self) -> (&mut ViewTest<Workbench>, std::path::PathBuf) {
        (&mut self.app, self.project.0.clone())
    }
}

pub(super) fn open_project(cx: &mut TestAppContext) -> Opened {
    open_project_with(cx, true, 0)
}

pub(super) fn open_project_with(cx: &mut TestAppContext, code: bool, extra: usize) -> Opened {
    let profile = Profile::create();
    let project = Profile::create();
    std::fs::create_dir(project.0.join("docs")).expect("a folder of the test project");
    std::fs::create_dir(project.0.join("src")).expect("a folder of the test project");
    let named = (0..extra).map(|i| (format!("f{i:02}.txt"), String::new()));
    let files = [
        ("notes.txt", "alpha\n"),
        ("README.md", "# readme\n"),
        ("src/lib.rs", "pub fn lib() {}\n"),
        ("src/main.rs", "fn main() {}\n"),
    ]
    .map(|(name, text)| (name.to_owned(), text.to_owned()));
    for (name, text) in files.into_iter().chain(named) {
        std::fs::write(project.0.join(name), text).expect("a file of the test project");
    }
    let mut app = super::open_with(
        cx,
        crate::options::Options {
            profile: Some(super::real_profile(&profile.0)),
            project: Some(project.0.clone()),
            ..options()
        },
    );
    app.activate();
    if code {
        app.click("app-geppio-code");
    } else {
        app.click("edit-layout");
        app.click("catalog-tile-host-file-explorer");
        app.click("catalog-place-sidebar");
        app.click("edit-conclude");
    }
    app.click("explorer-pick");
    assert!(app.read(|wb, _| wb.explorer.session().root().is_some()));
    Opened {
        app,
        project,
        profile,
    }
}

/// The node of the Explorer's row named `name` (`<root>` for the project's own row).
pub(super) fn id_of(app: &ViewTest<Workbench>, name: &str) -> NodeId {
    app.read(|wb, _| {
        let session = wb.explorer.session();
        let root = session.root().expect("a project is open");
        std::iter::once(root)
            .chain(session.listings().flat_map(|(_, nodes)| nodes.iter()))
            .find(|node| node.name == name || (node.id == root.id && name == "<root>"))
            .map(|node| node.id)
            .unwrap_or_else(|| panic!("the session holds no {name}"))
    })
}

pub(super) fn row_of(app: &ViewTest<Workbench>, name: &str) -> String {
    format!("{ID}-row-{}", id_of(app, name).0)
}

pub(super) fn cursor(app: &ViewTest<Workbench>) -> Option<NodeId> {
    app.read(|wb, _| {
        let cursor = wb.explorer.tree.state().list().cursor();
        cursor.map(|(key, _)| NodeId(key))
    })
}

fn expanded(app: &ViewTest<Workbench>, name: &str) -> bool {
    let id = id_of(app, name);
    let (session, tree) = app.read(|wb, _| {
        (
            wb.explorer.session().is_expanded(id),
            wb.explorer.tree.state().is_expanded(id.0),
        )
    });
    assert_eq!(session, tree, "the session and the tree agree on {name}");
    session
}

fn active(app: &ViewTest<Workbench>) -> Option<String> {
    app.read(|wb, cx| {
        let documents = wb.trace_documents(cx);
        documents["active"].as_str().map(str::to_owned)
    })
}

/// The row named `name` as the last frame showed it.
fn row_element(app: &mut ViewTest<Workbench>, name: &str) -> geppui::automation::Shown {
    let id = row_of(app, name);
    element(app, &id)
}

pub(super) fn element(app: &mut ViewTest<Workbench>, id: &str) -> geppui::automation::Shown {
    app.elements()
        .into_iter()
        .find(|e| e.id == id)
        .unwrap_or_else(|| panic!("{id} is on screen"))
}

/// The bounds of node `id`'s disclosure triangle as the last frame drew it: the column of
/// [`DISCLOSURE_WIDTH`] before its content (`explorer-content-{id}`), the icon centred in it.
fn triangle(app: &mut ViewTest<Workbench>, id: NodeId) -> Bounds<Pixels> {
    let content = app.bounds(&format!("explorer-content-{}", id.0));
    let icon = px(DISCLOSURE_ICON);
    let left = content.left() - px(DISCLOSURE_WIDTH) + (px(DISCLOSURE_WIDTH) - icon) / 2.0;
    Bounds::new(
        point(left, content.center().y - icon / 2.0),
        size(icon, icon),
    )
}

/// The rows the session shows, in order, with their depth: each node, and under an unfolded
/// folder its line (a refused listing, an empty folder) before its listing.
fn rows_of(session: &ExplorerSession) -> Vec<(RowKey, usize)> {
    fn walk(
        s: &ExplorerSession,
        parent: Option<NodeId>,
        depth: usize,
        out: &mut Vec<(RowKey, usize)>,
    ) {
        for index in 0..s.shown_children(parent) {
            let Some(node) = s.shown_child(parent, index) else {
                continue;
            };
            out.push((node.id.0, depth));
            if node.kind == NodeKind::Directory && s.is_expanded(node.id) {
                let empty = s.children(node.id).is_some_and(<[_]>::is_empty);
                if s.error_of(node.id).is_some() || empty {
                    out.push((node.id.0 | INLINE, depth + 1));
                }
                walk(s, Some(node.id), depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(session, None, 0, &mut out);
    out
}

/// The tree shows exactly the session's rows, and unfolds exactly the folders the session
/// unfolds among them.
#[track_caller]
pub(super) fn agree(app: &ViewTest<Workbench>) {
    app.read(|wb, _| {
        let state = wb.explorer.tree.state();
        let session = wb.explorer.session();
        let tree: Vec<(RowKey, usize)> = (0..state.shown()).filter_map(|i| state.row(i)).collect();
        assert_eq!(tree, rows_of(session), "the same rows");
        for (key, _) in tree.iter().filter(|(key, _)| key & INLINE == 0) {
            assert_eq!(
                state.is_expanded(*key),
                session.is_expanded(NodeId(*key)),
                "node {key} unfolded in one and not the other"
            );
        }
    });
}

/// The session's revision, which advances once per fold or unfold of a folder with rows.
fn revision(app: &ViewTest<Workbench>) -> u64 {
    app.read(|wb, _| wb.explorer.session().revision())
}

#[gpui::test]
fn the_explorer_keys_walk_fold_and_open(cx: &mut TestAppContext) {
    let mut opened = open_project_with(cx, true, 40);
    let (app, _) = opened.parts();
    // The new root has the cursor, at the top; the tree takes the focus.
    assert_eq!(cursor(app), Some(id_of(app, "<root>")));
    focus_tree(app);
    // Down to docs; Right lists it (it is empty): its "Pasta vazia" line shows under it, 28px
    // tall, and the keys pass over it; Left folds it.
    app.press("down");
    let docs = id_of(app, "docs");
    assert_eq!(cursor(app), Some(docs));
    app.press("right");
    assert!(expanded(app, "docs"));
    let empty = format!("{ID}-row-{}", docs.0 | INLINE);
    let line = element(app, &empty);
    assert_eq!(line.name, Some(TR.t(Msg::ExplorerEmptyFolder)));
    assert_eq!(app.bounds(&empty).size.height, px(28.0));
    app.press("right");
    assert_eq!(cursor(app), Some(docs), "Right finds no child to go to");
    app.press("down");
    assert_eq!(cursor(app), Some(id_of(app, "src")), "Down passes over it");
    app.press("up");
    assert_eq!(cursor(app), Some(docs), "and Up");
    app.click(&empty);
    assert_eq!(cursor(app), Some(docs), "a press on it selects nothing");
    focus_tree(app);
    app.press("left");
    assert!(!expanded(app, "docs"));
    // Space unfolds src and folds it; Enter unfolds it; Right goes to its first file;
    // Space opens it.
    app.press("down space");
    assert!(expanded(app, "src"), "Space unfolds a folder");
    app.press("space");
    assert!(!expanded(app, "src"), "and folds it");
    app.press("enter right");
    assert_eq!(cursor(app), Some(id_of(app, "lib.rs")));
    app.press("space");
    assert_eq!(active(app).as_deref(), Some("lib.rs"));
    // F2 asks to rename the focused file; Escape closes the form.
    app.press("f2");
    let form = app.read(|wb, _| wb.explorer.form.as_ref().map(|f| (f.operation, f.node)));
    assert_eq!(form, Some((Mutation::RenameFile, id_of(app, "lib.rs"))));
    app.press("escape");
    assert!(app.read(|wb, _| wb.explorer.form.is_none()));
    // F2 on a folder asks nothing; F2 outside the tree neither.
    app.press("up f2");
    assert!(
        app.read(|wb, _| wb.explorer.form.is_none()),
        "not on a folder"
    );
    app.update(|_, window, cx| window.blur(cx));
    app.press("down f2");
    assert!(
        app.read(|wb, _| wb.explorer.form.is_none()),
        "not outside the tree"
    );
    // Page Down moves a page (not to the end), Page Up back; Ctrl+End and Ctrl+Home go to
    // the ends, as End and Home do.
    focus_tree(app);
    app.press("home pagedown");
    let page = app.read(|wb, _| {
        let list = wb.explorer.tree.state().list();
        (list.cursor().map(|(_, i)| i), list.visible_range().len())
    });
    let last = shown_rows(app) - 1;
    assert!(
        page.0.is_some_and(|i| i > 2 && i < last),
        "a page down: {page:?}"
    );
    app.press("pageup");
    assert_eq!(cursor(app), Some(id_of(app, "<root>")));
    app.press("ctrl-end");
    assert_eq!(cursor(app), Some(id_of(app, "README.md")));
    app.press("ctrl-home");
    assert_eq!(cursor(app), Some(id_of(app, "<root>")));
    app.press("end");
    assert_eq!(cursor(app), Some(id_of(app, "README.md")));
    app.press("home");
    // Type-ahead.
    app.type_text("n");
    assert_eq!(cursor(app), Some(id_of(app, "notes.txt")));
    // A held Enter on a folder folds it once: one revision, not six.
    app.press("home down down");
    assert_eq!(cursor(app), Some(id_of(app, "src")));
    let before = revision(app);
    app.press_held("enter", 5);
    assert_eq!(revision(app), before + 1, "a held Enter acts once");
    assert!(!expanded(app, "src"));
    agree(app);
}

fn shown_rows(app: &ViewTest<Workbench>) -> usize {
    app.read(|wb, _| wb.explorer.tree.state().shown())
}

/// A volume's root has no name of its own: its row reads the generic one. The other rows show
/// the text the listing holds, not a copy of it.
#[gpui::test]
fn a_volume_s_root_shows_its_label_and_the_others_their_own_name(cx: &mut TestAppContext) {
    let long = "a-name-longer-than-any-text-kept-in-place-of-a-reference.txt";
    let mut memory = Memory {
        root: node(1, String::new(), NodeKind::Directory),
        listings: HashMap::from([(NodeId(1), vec![node(2, long.into(), NodeKind::File)])]),
    };
    let mut session = ExplorerSession::new();
    session.select(&mut memory);
    let mut app = showing(cx, session);
    let mut name_of = |id: u64| element(&mut app, &format!("{ID}-row-{id}")).name;
    assert_eq!(name_of(1), Some(TR.t(Msg::ExplorerVolumeRoot)));
    assert_eq!(name_of(2), Some(long.into()));
    app.read(|wb, _| {
        let node = wb.explorer.session().node(NodeId(2)).expect("the file");
        let shown = gpui::SharedString::from(node.name.shared());
        assert!(std::ptr::eq(shown.as_str(), node.name.as_str()));
    });
}

/// An entry that the Explorer does not open, such as a link, is no folder: its row neither folds
/// nor unfolds.
#[gpui::test]
fn an_entry_that_does_not_open_neither_folds_nor_unfolds(cx: &mut TestAppContext) {
    let listed = vec![
        node(2, "docs".into(), NodeKind::Directory),
        node(3, "link".into(), NodeKind::Blocked),
        node(4, "notes.txt".into(), NodeKind::File),
    ];
    let mut memory = Memory {
        root: node(1, "project".into(), NodeKind::Directory),
        listings: HashMap::from([(NodeId(1), listed)]),
    };
    let mut session = ExplorerSession::new();
    session.select(&mut memory);
    let mut app = showing(cx, session);
    let folds = |app: &mut ViewTest<Workbench>, name: &str| {
        let states = row_element(app, name).states;
        states.contains(&"collapsed") || states.contains(&"expanded")
    };
    let listed = ["docs", "link", "notes.txt"].map(|name| folds(&mut app, name));
    assert_eq!(listed, [true, false, false]);
    // One that comes alone, which the tree asks about by itself.
    let nodes = memory.listings.get_mut(&NodeId(1)).expect("the root's");
    nodes.push(node(5, "zz-link".into(), NodeKind::Blocked));
    app.update(|wb, _, cx| {
        wb.explorer.update(None, |s| {
            s.load(NodeId(1), &mut memory);
        });
        cx.notify();
    });
    assert!(!folds(&mut app, "zz-link"));
}

/// What a change replaces is freed off the interface's thread: the folder's old listing is
/// still held when the window has taken the new one, by the value handed to the background
/// alone, and goes with it.
#[gpui::test]
fn a_replaced_listing_is_freed_in_the_background(cx: &mut TestAppContext) {
    let files = |count: u64| {
        let file = |i: u64| node(10 + i, format!("f{i:02}.txt"), NodeKind::File);
        (0..count).map(file).collect::<Vec<_>>()
    };
    let mut memory = Memory {
        root: node(1, "project".into(), NodeKind::Directory),
        listings: HashMap::from([(NodeId(1), files(5))]),
    };
    let mut session = ExplorerSession::new();
    session.select(&mut memory);
    let mut app = showing(cx, session);
    let old = app.update(|wb, _, _| {
        let old = wb.explorer.session().listing(NodeId(1));
        let old = Arc::downgrade(&old.expect("listed"));
        let mut next = wb.explorer.session().clone();
        memory.listings.insert(NodeId(1), files(6));
        next.refresh(&mut memory);
        // The session's, the tree's copy's and that of the folder the tree asked about last.
        assert_eq!(old.strong_count(), 3);
        wb.explorer.update(None, |s| s.replace_with(next));
        let shown = wb.explorer.session().children(NodeId(1)).map(<[_]>::len);
        assert_eq!(shown, Some(6));
        assert_eq!(old.strong_count(), 1, "on its way to the background");
        old
    });
    app.update(|_, window, _| window.refresh());
    assert_eq!(old.strong_count(), 0, "freed there");
}

#[gpui::test]
fn a_click_on_a_file_opens_it_and_on_a_folder_toggles_it(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click(&row_of(app, "src"));
    assert!(expanded(app, "src"), "one press lists and unfolds a folder");
    assert_eq!(active(app), None, "and opens nothing");
    app.click(&row_of(app, "src"));
    assert!(!expanded(app, "src"), "a second press folds it");
    // A press alone, the button still down, opens a file.
    let notes = app.bounds(&row_of(app, "notes.txt")).center();
    app.cx()
        .simulate_mouse_down(notes, MouseButton::Left, Modifiers::none());
    app.settle();
    assert_eq!(active(app).as_deref(), Some("notes.txt"), "on the press");
    app.cx()
        .simulate_mouse_up(notes, MouseButton::Left, Modifiers::none());
    app.settle();
    assert_eq!(cursor(app), Some(id_of(app, "notes.txt")));
    // The triangle folds and unfolds only.
    let src = id_of(app, "src");
    let at = triangle(app, src).center();
    app.cx().simulate_click(at, Modifiers::none());
    app.settle();
    assert!(expanded(app, "src"));
    assert_eq!(
        cursor(app),
        Some(id_of(app, "notes.txt")),
        "it moves no cursor"
    );
    assert_eq!(active(app).as_deref(), Some("notes.txt"));
    agree(app);
}

#[gpui::test]
fn the_explorer_tree_reports_levels_positions_and_states(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click(&row_of(app, "src"));
    let tree = element(app, ID);
    assert_eq!(
        (tree.role, tree.name),
        (Some(Role::Tree), Some(TR.t(Msg::ExplorerTree)))
    );
    let root = row_element(app, "<root>");
    assert_eq!(root.role, Some(Role::TreeItem));
    assert_eq!((root.level, root.position), (Some(1), Some((1, 1))));
    assert_eq!(root.states, vec!["expanded"]);
    // src: the second of four at level 2, unfolded, selected and the tree's current item.
    let src = row_element(app, "src");
    assert_eq!((src.level, src.position), (Some(2), Some((2, 4))));
    assert!(src.states.contains(&"expanded") && src.states.contains(&"selected"));
    assert!(src.active_descendant);
    let docs = row_element(app, "docs");
    assert_eq!(
        (docs.position, docs.states),
        (Some((1, 4)), vec!["collapsed"])
    );
    let main = row_element(app, "main.rs");
    assert_eq!((main.level, main.position), (Some(3), Some((2, 2))));
    assert!(main.states.is_empty() && !main.active_descendant);
    let readme = row_element(app, "README.md");
    assert_eq!((readme.level, readme.position), (Some(2), Some((4, 4))));
    // A file opened by a press is the selected row; the cursor moves on, and "selected"
    // follows it while the open file keeps its fill (it stays the active one).
    app.click(&row_of(app, "notes.txt"));
    let notes = id_of(app, "notes.txt");
    assert_eq!(row_element(app, "notes.txt").states, vec!["selected"]);
    focus_tree(app);
    app.press("down");
    assert!(row_element(app, "notes.txt").states.is_empty());
    assert_eq!(row_element(app, "README.md").states, vec!["selected"]);
    assert_eq!(
        app.read(|wb, _| wb.explorer.session().active()),
        Some(notes)
    );
}

/// The verbatim spelling of `path`, which names an entry the plain spelling would rewrite
/// (a trailing dot).
pub(super) fn verbatim(path: &std::path::Path) -> std::path::PathBuf {
    std::path::PathBuf::from(format!(r"\\?\{}", path.display()))
}

/// Makes `name/` in the project with three files and `bad.`, a name the Explorer does not
/// support (a trailing dot): the Explorer refuses to list it.
pub(super) fn refused(project: &std::path::Path, name: &str) {
    let folder = project.join(name);
    std::fs::create_dir(&folder).expect("a folder of the test project");
    for i in 0..3 {
        std::fs::write(folder.join(format!("f{i:03}.txt")), "").expect("a file of the project");
    }
    std::fs::write(verbatim(&folder.join("bad.")), "").expect("a name the Explorer refuses");
}

/// Removes `name/bad.`: the folder lists again.
fn accepted(project: &std::path::Path, name: &str) {
    let bad = verbatim(&project.join(name).join("bad."));
    std::fs::remove_file(bad).expect("the refused name removed");
}

#[gpui::test]
fn a_refused_listing_shows_its_message_and_retry_in_the_tree(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    refused(&project, "big");
    app.click("explorer-refresh");
    app.click(&row_of(app, "big"));
    let folder = id_of(app, "big");
    let line = format!("{ID}-row-{}", folder.0 | INLINE);
    let retry = format!("explorer-retry-{}", folder.0);
    let row = element(app, &line);
    assert_eq!((row.role, row.level), (Some(Role::TreeItem), Some(3)));
    assert_eq!(row.name, Some(TR.text(&ExplorerError::Unsupported.text())));
    assert!(app.exists(&retry));
    // The whole message, wrapped, and Retry: the row takes their height.
    let (row, button) = (app.bounds(&line), app.bounds(&retry));
    assert!(row.size.height > px(40.0));
    assert!(button.top() >= row.top() && button.bottom() <= row.bottom());
    agree(app);
    // Retry lists it again: still refused, then listed once the refused name went.
    app.click(&retry);
    assert!(app.exists(&line));
    accepted(&project, "big");
    app.click(&retry);
    assert!(!app.exists(&line), "listed: the refusal's row went");
    assert!(expanded(app, "big"));
    let listed = app.read(|wb, _| wb.explorer.session().children(folder).map(<[_]>::len));
    assert_eq!(listed, Some(3));
    agree(app);
}

#[gpui::test]
fn the_keyboard_reaches_retry_on_a_refused_listing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    refused(&project, "big");
    app.click("explorer-refresh");
    app.click(&row_of(app, "big"));
    let folder = id_of(app, "big");
    // The arrow keys reach the refusal's line, which a press only selects.
    focus_tree(app);
    app.press("down");
    let line = app.read(|wb, _| wb.explorer.tree.state().list().cursor().map(|(k, _)| k));
    assert_eq!(line, Some(folder.0 | INLINE));
    accepted(&project, "big");
    // Enter there lists the folders again.
    app.press("enter");
    let listed = app.read(|wb, _| wb.explorer.session().children(folder).map(<[_]>::len));
    assert_eq!(listed, Some(3), "Enter on the line retried");
    agree(app);
}

#[gpui::test]
fn the_session_and_the_tree_agree_on_what_is_unfolded(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    agree(app);
    for step in ["src", "docs", "src", "src", "<root>", "<root>"] {
        app.click(&row_of(app, step));
        agree(app);
    }
    // A refresh keeps what is unfolded and reads what changed on disk.
    std::fs::write(project.join("src/new.rs"), "").expect("a file of the test project");
    app.click("explorer-refresh");
    agree(app);
    assert!(app.exists(&row_of(app, "new.rs")));
    // A file created in docs: the folder unfolds and the new file takes the cursor.
    app.click(&row_of(app, "docs"));
    app.click("explorer-new-file");
    app.type_text("made.txt");
    app.click("explorer-name-submit");
    agree(app);
    assert!(expanded(app, "docs"));
    assert_eq!(cursor(app), Some(id_of(app, "made.txt")));
    // The tree's own fold refused while the Explorer is busy: the session decides.
    app.update(|wb, _, _| wb.explorer.busy = true);
    app.click(&row_of(app, "src"));
    assert!(
        expanded(app, "src"),
        "nothing folds while the Explorer is busy"
    );
    app.update(|wb, _, _| wb.explorer.busy = false);
    agree(app);
}

#[gpui::test]
fn the_focus_stays_with_its_node_through_a_refresh_and_a_rename(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let notes = id_of(app, "notes.txt");
    app.click(&row_of(app, "notes.txt"));
    // A file listed before it moves its row down: the cursor stays on notes.txt.
    std::fs::write(project.join("a.txt"), "").expect("a file of the test project");
    app.click("explorer-refresh");
    assert!(app.exists(&row_of(app, "a.txt")));
    assert_eq!(cursor(app), Some(notes));
    // Renamed, it is the same node, with the cursor, under its new name.
    focus_tree(app);
    app.press("f2");
    app.update(|wb, _, cx| {
        wb.explorer
            .form_field
            .update(cx, |field, cx| field.set_text("zz.txt", cx));
    });
    app.click("explorer-name-submit");
    assert_eq!(cursor(app), Some(notes));
    assert_eq!(id_of(app, "zz.txt"), notes);
    agree(app);
}

#[gpui::test]
fn a_new_root_and_a_closed_folder_start_at_the_top(cx: &mut TestAppContext) {
    let mut opened = open_project_with(cx, true, 60);
    let (app, _) = opened.parts();
    let scroll =
        |app: &ViewTest<Workbench>| app.read(|wb, _| wb.explorer.tree.state().list().scroll_top());
    focus_tree(app);
    app.press("end");
    assert!(scroll(app) > 0.0);
    app.click("explorer-release");
    assert_eq!(shown_rows(app), 0, "no folder: no rows");
    app.click("explorer-pick");
    assert_eq!(
        (scroll(app), cursor(app)),
        (0.0, Some(id_of(app, "<root>")))
    );
}

/// Whether element `id` is on screen, whole inside the tree's bounds.
fn whole_in_tree(app: &mut ViewTest<Workbench>, id: &str) -> bool {
    if !app.exists(id) {
        return false;
    }
    let (tree, row) = (app.bounds(ID), app.bounds(id));
    row.top() >= tree.top() && row.bottom() <= tree.bottom()
}

#[gpui::test]
fn a_created_item_stays_in_view(cx: &mut TestAppContext) {
    let mut opened = open_project_with(cx, true, 60);
    let (app, _) = opened.parts();
    app.click(&row_of(app, "<root>"));
    app.click(&row_of(app, "<root>"));
    app.click("explorer-new-file");
    app.type_text("zzz.txt");
    app.click("explorer-name-submit");
    let made = id_of(app, "zzz.txt");
    assert_eq!(cursor(app), Some(made));
    // The list scrolled to it, the last of 66 rows, from the top, and it is whole in view
    // whatever the write's Git query did meanwhile to the line above the tree.
    let scroll =
        |app: &ViewTest<Workbench>| app.read(|wb, _| wb.explorer.tree.state().list().scroll_top());
    let at = scroll(app);
    assert!(at > 0.0);
    let row = row_of(app, "zzz.txt");
    assert!(whole_in_tree(app, &row));
    // The same on purpose: a one-line message, then one that wraps on several lines.
    let root = app.read(|wb, _| wb.explorer.session().root().map(|root| root.id));
    let branch = |app: &mut ViewTest<Workbench>, branch: &str| {
        let branch = branch.to_owned();
        app.update(|wb, _, cx| {
            wb.git.root = root;
            wb.git.busy = false;
            wb.git.error = None;
            let status = GitStatus {
                name: "project".into(),
                branch,
                detached: false,
                changes: Vec::new(),
                more: false,
            };
            wb.git.status = Some(Arc::new(GitSnapshot::new(status)));
            cx.notify();
        });
        app.settle();
        app.bounds(ID)
    };
    let before = branch(app, "main");
    assert!(whole_in_tree(app, &row), "a taller tree still shows it");
    let at = scroll(app);
    let long = "a branch whose name runs over several lines of the panel, and on and on, and \
                further still, past what the line shows";
    let after = branch(app, long);
    assert!(
        after.size.height + px(ROW) < before.size.height,
        "the tree got shorter by more than a row: {before:?} {after:?}"
    );
    assert!(whole_in_tree(app, &row));
    assert!(scroll(app) > at, "the list followed the row");
}

/// Every text in `value`, at any depth.
fn texts(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::String(text) => out.push(text.clone()),
        serde_json::Value::Array(items) => items.iter().for_each(|item| texts(item, out)),
        serde_json::Value::Object(fields) => fields.values().for_each(|field| texts(field, out)),
        _ => {}
    }
}

#[gpui::test]
fn the_state_names_the_explorer_s_rows_and_holds_no_path(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "src"));
    app.click(&row_of(app, "lib.rs"));
    let state = app.update(|wb, window, cx| wb.app_state(0.0, window, cx));
    // The nested file is there by its name and level, and the tree counts the same rows.
    let rows = state["explorer"]["rows"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        rows.contains(&serde_json::json!(["lib.rs", 3, "file", false])),
        "{rows:?}"
    );
    assert_eq!(state["explorerTree"]["rows"], rows.len());
    // Nowhere in the whole state: the project folder's path, nor the file's path in it.
    let full = project.to_string_lossy().into_owned();
    let forward = full.replace('\\', "/");
    let mut all = Vec::new();
    texts(&state, &mut all);
    assert!(all.iter().any(|text| text == "lib.rs"));
    for text in &all {
        for path in [full.as_str(), forward.as_str(), "src/lib.rs", "src\\lib.rs"] {
            assert!(!text.contains(path), "`{path}` in {text:?}");
        }
    }
}

/// The open root's Git snapshot with one changed file, `notes.txt`.
fn one_change(app: &mut ViewTest<Workbench>) {
    change_of(app, "notes.txt");
}

/// The open root's Git snapshot with one changed file, `name`.
fn change_of(app: &mut ViewTest<Workbench>, name: &str) {
    let root = app.read(|wb, _| wb.explorer.session().root().map(|root| root.id));
    app.update(|wb, _, cx| {
        wb.git.root = root;
        let status = GitStatus {
            name: "project".into(),
            branch: "main".into(),
            detached: false,
            more: false,
            changes: vec![GitChange {
                id: 1,
                name: name.into(),
                previous: None,
                index: ' ',
                working: 'M',
                conflict: false,
                untracked: false,
                stage: true,
                unstage: false,
                action_reason: None,
            }],
        };
        wb.git.status = Some(Arc::new(GitSnapshot::new(status)));
        cx.notify();
    });
}

#[gpui::test]
fn a_row_reads_its_git_change_after_its_name(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    one_change(app);
    let notes = id_of(app, "notes.txt");
    let snapshot = app.read(|wb, _| wb.git.status.clone());
    let snapshot = snapshot.expect("the snapshot");
    let decoration = snapshot.badges().files.get("notes.txt");
    let expected = decoration.map(|d| TR.text(&d.description));
    assert!(expected.is_some());
    let row = row_element(app, "notes.txt");
    assert_eq!(row.description, expected);
    let badge = element(app, &format!("explorer-badge-{}", notes.0));
    assert_eq!(badge.name, expected);
    // The folder above it counts it.
    let root = row_element(app, "<root>");
    assert!(root.description.is_some());
}

/// An item that nothing can be done with says why after its name, in place of its Git change: a
/// file with two names on the disk, and one that nobody may open. A press and Enter open neither
/// and say so, F2 asks for no name, and the file beside them opens as always.
#[cfg(windows)]
#[gpui::test]
fn a_row_that_opens_nothing_says_why(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let again = project.join("src").join("again.txt");
    std::fs::hard_link(project.join("notes.txt"), again).expect("a second name");
    std::fs::write(project.join("plain.txt"), "text").expect("a file of the test project");
    let _denied = super::Denied::new(&project.join("README.md"));
    app.click("explorer-refresh");
    for (name, reason, refusal) in [
        (
            "notes.txt",
            Msg::ExplorerRowUnsupported,
            Msg::ExplorerErrorUnsupported,
        ),
        (
            "README.md",
            Msg::ExplorerRowUnavailable,
            Msg::ExplorerErrorUnavailable,
        ),
    ] {
        let id = id_of(app, name);
        change_of(app, name);
        let said = row_element(app, name).description;
        assert_eq!(said, Some(TR.t(reason)), "{name}");
        assert!(!app.exists(&format!("explorer-badge-{}", id.0)), "{name}");
        app.click(&row_of(app, name));
        assert_eq!(cursor(app), Some(id), "a press selects {name}");
        assert_eq!((active(app), notice(app)), (None, Some(refusal)), "{name}");
        app.update(|wb, _, _| wb.documents.notice = None);
        focus_tree(app);
        app.press("enter");
        assert_eq!((active(app), notice(app)), (None, Some(refusal)), "{name}");
        app.press("f2");
        assert!(app.read(|wb, _| wb.explorer.form.is_none()), "{name}");
    }
    assert_eq!(row_element(app, "plain.txt").description, None);
    app.click(&row_of(app, "plain.txt"));
    assert_eq!(active(app).as_deref(), Some("plain.txt"));
}

#[gpui::test]
fn the_ids_on_screen_stay_sound_in_the_explorers_states(cx: &mut TestAppContext) {
    use super::tests::assert_ids_are_sound;
    let mut empty = super::open_with(cx, options());
    empty.click("app-geppio-code");
    assert_ids_are_sound(&mut empty, "no folder");
    drop(empty);
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    assert_ids_are_sound(app, "a project");
    app.click(&row_of(app, "src"));
    app.click(&row_of(app, "docs"));
    app.click(&row_of(app, "notes.txt"));
    one_change(app);
    assert_ids_are_sound(app, "folders unfolded, a file open, a Git change");
    app.hover(&row_of(app, "README.md"));
    assert_ids_are_sound(app, "a row under the pointer");
    // The cursor's row shows its pencil; README.md is the last row.
    let readme = id_of(app, "README.md");
    focus_tree(app);
    app.press("end");
    assert_eq!(cursor(app), Some(readme));
    app.click(&format!("explorer-rename-{}", readme.0));
    let form = app.read(|wb, _| wb.explorer.form.as_ref().map(|f| (f.operation, f.node)));
    assert_eq!(form, Some((Mutation::RenameFile, readme)));
    assert_ids_are_sound(app, "the rename form");
    app.press("escape");
    refused(&project, "big");
    app.click("explorer-refresh");
    app.click(&row_of(app, "big"));
    assert_ids_are_sound(app, "a refused listing");
}

#[gpui::test]
fn rows_built_late_keep_their_hover_tooltip_and_pencil(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.update_appearance(|appearance| appearance.reduced_motion = false);
    let notes = id_of(app, "notes.txt");
    let readme = id_of(app, "README.md");
    let item = |id: NodeId| format!("explorer-item-{}", id.0);
    app.update(|_, _, cx| {
        geppui::button::probe_hover(item(notes), cx);
        geppui::button::probe_hover(item(readme), cx);
    });
    let pencil = |app: &mut ViewTest<Workbench>, id: NodeId| {
        app.bounds(&format!("explorer-rename-{}", id.0)).size.width
    };
    // The tooltip's hover state, at once and without easing, with motion on.
    let hovered = |app: &ViewTest<Workbench>, id: NodeId| {
        app.read(|_, cx| {
            let now = geppui::now(cx);
            geppui::button::probed_hover(&item(id), now, cx)
        })
    };
    assert_eq!(pencil(app, notes), px(0.0), "hidden, it takes no room");
    app.hover(&row_of(app, "notes.txt"));
    assert_eq!(hovered(app, notes), Some((1.0, false)));
    app.hover(&row_of(app, "README.md"));
    assert_eq!(
        (hovered(app, notes), hovered(app, readme)),
        (Some((0.0, false)), Some((1.0, false)))
    );
    // Each frame builds its rows again: the state stays with the row.
    app.advance(Duration::from_millis(600));
    app.hover(&row_of(app, "notes.txt"));
    assert_eq!(hovered(app, notes), Some((1.0, false)));
    // The focused row shows its pencil; the others keep theirs hidden.
    focus_tree(app);
    app.press("end up");
    assert_eq!(cursor(app), Some(notes));
    assert!(
        pencil(app, notes) > px(0.0),
        "the focused row shows its pencil"
    );
    assert_eq!(pencil(app, readme), px(0.0));
}

/// A file row shows its pencil while the pointer is over it, though the cursor is elsewhere,
/// and the pencil there takes a press: the row's rename form opens.
#[gpui::test]
fn the_pencil_shows_on_the_file_row_under_the_pointer(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let notes = id_of(app, "notes.txt");
    let pencil = format!("explorer-rename-{}", notes.0);
    let width = |app: &mut ViewTest<Workbench>| app.bounds(&pencil).size.width;
    assert_ne!(cursor(app), Some(notes), "the cursor is on another row");
    assert_eq!(width(app), px(0.0), "hidden, it takes no room");
    app.hover(&row_of(app, "notes.txt"));
    assert!(width(app) > px(0.0), "the row under the pointer shows it");
    let other = format!("explorer-rename-{}", id_of(app, "README.md").0);
    assert_eq!(
        app.bounds(&other).size.width,
        px(0.0),
        "the others keep theirs hidden"
    );
    app.click(&pencil);
    let form = app.read(|wb, _| wb.explorer.form.as_ref().map(|f| (f.operation, f.node)));
    assert_eq!(form, Some((Mutation::RenameFile, notes)));
}

/// A chain of `levels` folders below the root, each holding the next and one file, all
/// unfolded.
fn deep(levels: u64) -> ExplorerSession {
    let root = node(1, "project".into(), NodeKind::Directory);
    let mut listings = HashMap::new();
    for level in 0..levels {
        let folder = node(10 + level, format!("d{level:02}"), NodeKind::Directory);
        let file = node(100 + level, format!("file{level:02}.txt"), NodeKind::File);
        let parent = if level == 0 { 1 } else { 9 + level };
        listings.insert(NodeId(parent), vec![folder, file]);
    }
    listings.insert(NodeId(9 + levels), Vec::new());
    let mut bridge = Memory { root, listings };
    let mut session = ExplorerSession::new();
    session.select(&mut bridge);
    for level in 0..levels {
        session.toggle(NodeId(10 + level), NodeKind::Directory, &mut bridge);
    }
    session
}

/// Every node row on screen places its triangle, for a tree
/// `width` wide: `min(6 + (level - 1) * 12, max(6, width - 70))` from its left edge.
#[track_caller]
fn triangles_at_their_place(app: &mut ViewTest<Workbench>) -> usize {
    let tree = app.bounds(ID);
    let width = f64::from(f32::from(tree.size.width));
    let rows: Vec<(NodeId, usize)> = app.read(|wb, _| {
        let state = wb.explorer.tree.state();
        let shown = state.list().visible_range();
        shown
            .filter_map(|i| state.row(i))
            .filter(|(key, _)| key & INLINE == 0)
            .map(|(key, depth)| (NodeId(key), depth + 1))
            .collect()
    });
    for (id, level) in &rows {
        let at = f64::from(f32::from(triangle(app, *id).left() - tree.left()));
        let place = geppio_core::explorer::tree::indent(*level, width);
        assert!(
            (at - place).abs() < 0.01,
            "level {level}: {at} where {place}"
        );
    }
    rows.len()
}

#[gpui::test]
fn each_level_is_indented_12px_down_to_the_limit_of_a_narrow_panel(cx: &mut TestAppContext) {
    let mut shown = showing(cx, deep(30));
    let app = &mut shown;
    assert!(triangles_at_their_place(app) > 10);
    let first = triangle(app, NodeId(10)).left();
    let second = triangle(app, NodeId(11)).left();
    assert_eq!(second - first, px(12.0), "12px per level");
    // The narrowest Sidebar: deep rows keep the content's minimum room.
    app.update(|wb, _, cx| {
        wb.regions.sidebar_width = 0.0;
        cx.notify();
    });
    focus_tree(app);
    app.press("end");
    let width = app.bounds(ID).size.width;
    assert!(width < px(200.0), "{width:?}");
    assert!(triangles_at_their_place(app) > 10);
}

#[gpui::test]
fn in_edit_the_explorer_widget_scrolls_and_takes_no_press(cx: &mut TestAppContext) {
    // The Workbench's Explorer widget, added to the docked Sidebar, with sixty more files.
    let mut opened = open_project_with(cx, false, 60);
    let (app, _) = opened.parts();
    let before = cursor(app);
    app.click("edit-layout");
    assert!(app.read(|wb, _| wb.editing()));
    super::tests_explorer_work::wheel(app, -240.0);
    let scrolled = app.read(|wb, _| wb.explorer.tree.state().list().scroll_top());
    assert_eq!(scrolled, 240.0, "the wheel scrolls it");
    // A row the scrolled widget shows.
    let key = app.read(|wb, _| {
        let state = wb.explorer.tree.state();
        let shown = state.list().visible_range();
        state.row(shown.start + 2).map(|(key, _)| key)
    });
    let key = key.expect("a row on screen");
    let row = format!("{ID}-row-{key}");
    app.click(&row);
    assert_eq!(cursor(app), before, "a press selects nothing");
    assert_ne!(app.focused_control().as_deref(), Some(ID));
    // Edit ends: the same press selects the row.
    app.click("edit-cancel");
    assert!(!app.read(|wb, _| wb.editing()));
    app.click(&row);
    assert_eq!(cursor(app), Some(NodeId(key)));
}

#[gpui::test]
fn the_static_copy_has_its_own_list_and_takes_no_input(cx: &mut TestAppContext) {
    // The Workbench's Explorer widget, added to the docked Sidebar.
    let mut opened = open_project_with(cx, false, 0);
    let (app, project) = opened.parts();
    refused(&project, "big");
    app.click("explorer-refresh");
    app.click(&row_of(app, "big"));
    app.click(&row_of(app, "src"));
    one_change(app);
    let (src, lib) = (id_of(app, "src"), id_of(app, "lib.rs"));
    // The floating Sidebar over the docked one: both copies in one frame, the docked one
    // static.
    app.update(|wb, _, cx| {
        wb.regions.floating = true;
        wb.regions.peek = true;
        cx.notify();
    });
    let copy = |id: NodeId| format!("explorer-tree-copy-row-{}", id.0);
    assert!(app.exists(ID) && app.exists("explorer-tree-copy"));
    assert!(
        app.exists(&copy(lib)),
        "the copy shows the live tree's rows"
    );
    let live = element(app, &format!("{ID}-row-{}", src.0));
    let still = element(app, &copy(src));
    assert!(live.states.contains(&"selected") && live.active_descendant);
    assert!(
        !still.states.contains(&"selected") && !still.active_descendant,
        "its list is its own: the live tree's cursor is not its"
    );
    // Its rows' controls carry no ids: none repeats the live copy's.
    let mut counts: HashMap<String, usize> = HashMap::new();
    for shown in app.elements() {
        *counts.entry(shown.id.to_string()).or_default() += 1;
    }
    let controls = ["explorer-rename-", "explorer-badge-", "explorer-retry-"];
    let repeated: Vec<_> = counts
        .iter()
        .filter(|(id, n)| **n > 1 && controls.iter().any(|c| id.starts_with(c)))
        .collect();
    assert!(repeated.is_empty(), "{repeated:?}");
    assert!(
        controls
            .iter()
            .all(|c| counts.keys().any(|id| id.starts_with(c)))
    );
    // No tab stop: every focus the keyboard reaches, and never the copy.
    let mut reached = BTreeSet::new();
    for _ in 0..200 {
        app.update(|_, window, cx| window.focus_next(cx));
        reached.extend(app.focused_control().map(|id| id.to_string()));
    }
    assert!(
        reached.contains(ID),
        "the live tree is a tab stop: {reached:?}"
    );
    assert!(!reached.contains("explorer-tree-copy"), "the copy is none");
}
