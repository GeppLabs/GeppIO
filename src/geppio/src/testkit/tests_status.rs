//! The status bar: GeppIO's items, and those of plugins, as only the tests can add them yet.
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use geppio_app_core::contributor::Owner;
use geppio_app_core::status::{SecondItem, StatusItem};
use geppio_core::git::labels::context_chips;
use geppui::testing::ViewTest;
use gpui::{
    Bounds, Context, Modifiers, MouseButton, Pixels, Point, Role, TestAppContext, Window, point,
    px, size,
};

use super::tests_contributors::{owner, owner_of};
use super::tests_explorer::{open_project, row_of};
use super::tests_layers::{drag_to, hold, release};
use super::{SIZE, drawn, open};
use crate::contributed::Contributed;
use crate::i18n;
use crate::workbench::Workbench;

/// Forty of the widest letters: no text of an item is longer.
const WIDEST: &str = "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";

/// How often something was pressed.
type Presses = Rc<Cell<usize>>;

/// The item of `owner`, of the plugin Notes, with its icon alone: `presses` counts what it was
/// asked.
fn icon(owner: Owner, presses: &Presses) -> StatusItem<Workbench> {
    let presses = presses.clone();
    let act = move |_: &mut Workbench, _: &mut Window, _: &mut Context<Workbench>| {
        presses.set(presses.get() + 1);
    };
    StatusItem::new(owner, "Notes", "bell", "Unread", act)
}

/// The item of the installation `number`, with `text`.
fn item(number: u8, text: &str, presses: &Presses) -> StatusItem<Workbench> {
    icon(owner(number), presses).with_text(text.to_owned())
}

/// The id of the item of the installation `number`.
fn id(number: u8) -> String {
    icon(owner(number), &Presses::default()).id().to_string()
}

fn contribute(app: &mut ViewTest<Workbench>, items: Vec<StatusItem<Workbench>>) -> Vec<SecondItem> {
    let contributed = Contributed {
        items,
        ..Contributed::default()
    };
    let taken = app.update(|wb, _, cx| wb.set_contributed(contributed, cx));
    taken.expect("nothing is being dragged").items
}

/// Shows `text` in the item of the installation `number`.
fn say(app: &mut ViewTest<Workbench>, number: u8, text: &str) {
    let text = text.to_owned();
    app.update(|wb, _, cx| wb.set_status_text(owner(number), text, cx));
}

/// What the item of the installation `number` says to a screen reader, after its name.
fn said(app: &mut ViewTest<Workbench>, number: u8) -> Option<String> {
    let id = id(number);
    let own = app.elements().into_iter().find(|shown| shown.id == id);
    let own = own.expect("the item").description?;
    Some(own.to_string())
}

/// Where the element `id` begins and ends.
fn ends(app: &mut ViewTest<Workbench>, id: &str) -> (Pixels, Pixels) {
    let at = app.bounds(id);
    (at.left(), at.right())
}

/// Git's item and the document's come before the terminal's, and the document's details after
/// it: each of them moves what follows as it comes.
#[gpui::test]
fn status_items_keep_their_order(cx: &mut TestAppContext) {
    let mut app = open(cx);
    let without = ends(&mut app, "status-terminal");
    assert!(without.0 > px(30.0), "the document's item is before it");
    drop(app);
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let with_git = ends(app, "status-terminal");
    assert!(with_git.0 > without.0 + px(20.0), "Git's item is before it");
    assert!(!app.exists("status-language"));
    let row = row_of(app, "notes.txt");
    app.click(&row);
    let details = ends(app, "status-language");
    assert!(details.0 > ends(app, "status-terminal").1);
    // The version is the last.
    assert!(details.1 < px(SIZE.0 - 11.0 - 30.0));
}

/// Git's item is the first of the bar, and the document's stands before the terminal's: the
/// tooltip at each place says whose it is.
#[gpui::test]
fn git_is_before_the_document_and_the_terminal(cx: &mut TestAppContext) {
    let (mut cx, drawn) = drawn::application(cx);
    let mut opened = open_project(&mut cx);
    let (app, _) = opened.parts();
    app.activate();
    let row = row_of(app, "notes.txt");
    app.click(&row);
    let terminal = app.bounds("status-terminal");
    let (git, document) = app.read(|wb, _| {
        let root = wb.explorer.session().root().map(|root| root.id);
        let (busy, error) = (wb.git.occupied(), wb.git.error.as_ref());
        let chips = context_chips(busy, error, wb.git.status_of(root));
        let title = i18n::current().text(&chips.branch_title);
        (title, wb.document_status().1)
    });
    assert_ne!(git, document);
    let point_at = |app: &mut ViewTest<Workbench>, at: Point<Pixels>| {
        let none = None::<MouseButton>;
        app.cx().simulate_mouse_move(at, none, Modifiers::none());
        app.settle();
    };
    for (left, title) in [(px(15.0), git), (terminal.left() - px(14.0), document)] {
        point_at(app, point(px(SIZE.0 / 2.0), px(SIZE.1 / 2.0)));
        drawn.take();
        point_at(app, point(left, terminal.center().y));
        app.advance(Duration::from_millis(600));
        let shown = drawn.take();
        assert!(shown.contains(&title.to_string()), "{title} in {shown:?}");
    }
}

#[gpui::test]
fn a_contributed_item_comes_after_the_built_in_ones(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let row = row_of(app, "notes.txt");
    app.click(&row);
    let own = ["status-terminal", "status-language"];
    let before = own.map(|id| app.bounds(id));
    let none = Presses::default();
    let items = vec![item(2, "two", &none), item(1, "one", &none)];
    assert_eq!(contribute(app, items), []);
    assert_eq!(own.map(|id| app.bounds(id)), before);
    // In the order given, whatever their ids are.
    let order = [own[0], &id(2), &id(1), own[1]].map(|id| ends(app, id));
    for pair in order.windows(2) {
        assert!(pair[0].1 < pair[1].0, "{order:?}");
    }
    // A line parts the first from GeppIO's.
    let between = |at: usize| order[at + 1].0 - order[at].1;
    assert!(between(0) > between(1) + px(5.0), "{order:?}");
    let of = |app: &mut ViewTest<Workbench>, id: &str| {
        app.elements().into_iter().find(|element| element.id == id)
    };
    let shown = of(app, &id(2)).expect("the item");
    assert_eq!(shown.role, Some(Role::Button));
    assert_eq!(shown.name.as_deref(), Some("Plugin Notes — Unread"));
    assert_eq!(shown.description.as_deref(), Some("two"));
    let terminal = of(app, "status-terminal").expect("the terminal's");
    assert_eq!(shown.bounds.top(), terminal.bounds.top());
    assert_eq!(shown.bounds.size.height, terminal.bounds.size.height);
    // They go with their plugins, and nothing else changes.
    contribute(app, Vec::new());
    assert!(!app.exists(&id(1)) && !app.exists(&id(2)));
    assert_eq!(own.map(|id| app.bounds(id)), before);
}

/// Focus on the control `id`, as Tab would give it.
fn focus(app: &mut ViewTest<Workbench>, id: &str) {
    let id = id.to_owned();
    app.update(|wb, window, cx| {
        let handle = wb.controls.handle(id, cx);
        window.focus(&handle, cx);
    });
}

#[gpui::test]
fn a_contributed_item_acts_by_pointer_and_by_keyboard(cx: &mut TestAppContext) {
    let mut app = open(cx);
    let app = &mut app;
    let presses = [Presses::default(), Presses::default()];
    let items = vec![item(1, "one", &presses[0]), item(2, "two", &presses[1])];
    contribute(app, items);
    let taken = || [presses[0].take(), presses[1].take()];
    app.click(&id(1));
    assert_eq!(taken(), [1, 0]);
    // Tab goes from the terminal's to them, in their order.
    focus(app, "status-terminal");
    for number in [1, 2] {
        app.press("tab");
        assert_eq!(app.focused_control().as_deref(), Some(&*id(number)));
    }
    app.press("enter");
    assert_eq!(taken(), [0, 1]);
    // While the layout is edited the bar takes no input.
    app.click("edit-layout");
    app.click(&id(1));
    // Tab goes all the way round, back to where it began. Some stops have no name here.
    focus(app, "edit-conclude");
    let mut reached: Vec<String> = Vec::new();
    for _ in 0..100 {
        app.press("tab");
        reached.extend(app.focused_control().map(String::from));
        if reached.last().is_some_and(|id| id == "edit-conclude") {
            break;
        }
    }
    let back = reached.last().is_some_and(|id| id == "edit-conclude");
    assert!(back && reached.len() > 2, "no way round: {reached:?}");
    let in_the_bar = reached.iter().any(|id| id.starts_with("status-"));
    assert!(!in_the_bar, "{reached:?}");
    assert_eq!(taken(), [0, 0]);
}

/// The place of a text has one width, whatever it says: a value that changes moves nothing, and
/// one plugin takes no more than its own place. A longer text is cut.
#[gpui::test]
fn the_text_of_an_item_moves_nothing(cx: &mut TestAppContext) {
    let (mut cx, drawn) = drawn::application(cx);
    let mut app = open(&mut cx);
    let app = &mut app;
    let none = Presses::default();
    let items = vec![
        item(1, WIDEST, &none),
        item(2, "1", &none),
        icon(owner(3), &none),
        item(4, "after", &none),
    ];
    drawn.take();
    contribute(app, items);
    // It is measured whole, and then drawn cut.
    let long = drawn.take();
    let long = long.iter().rfind(|line| line.starts_with("WW"));
    assert!(long.is_some_and(|line| line.ends_with('…')), "{long:?}");
    let places = |app: &mut ViewTest<Workbench>| -> [Bounds<Pixels>; 4] {
        [1, 2, 3, 4].map(|number| app.bounds(&id(number)))
    };
    let before = places(app);
    let widths = before.map(|at| at.size.width);
    assert!(widths[0] == widths[1] && widths[1] == widths[3]);
    assert!(widths[0] > px(120.0) && widths[0] < px(150.0), "{widths:?}");
    // With no text it is its icon alone, and no text comes later.
    assert!(widths[2] < px(30.0), "{widths:?}");
    say(app, 3, "a text");
    assert_eq!(said(app, 3), None);
    for text in [WIDEST, "", "2"] {
        say(app, 2, text);
        assert_eq!(said(app, 2).as_deref(), Some(text));
        assert_eq!(places(app), before, "{text}");
    }
}

/// A character that is not seen and could move the others is a mark.
#[gpui::test]
fn a_text_keeps_its_order(cx: &mut TestAppContext) {
    let mut app = open(cx);
    let app = &mut app;
    contribute(app, vec![item(1, "a\u{202e}b", &Presses::default())]);
    assert_eq!(said(app, 1).as_deref(), Some("a\u{fffd}b"));
}

/// The tooltip says first that it is a plugin's and which. An update by another publisher leaves
/// the installation, but nothing of the item before: neither its tooltip, nor a press that had
/// begun, nor the focus.
#[gpui::test]
fn an_item_of_another_publisher_takes_nothing_over(cx: &mut TestAppContext) {
    let (mut cx, drawn) = drawn::application(cx);
    let mut app = open(&mut cx);
    let app = &mut app;
    app.activate();
    let presses = [Presses::default(), Presses::default()];
    contribute(app, vec![item(1, "one", &presses[0])]);
    let tooltip = "Plugin Notes — Unread".to_owned();
    drawn.take();
    app.hover(&id(1));
    app.advance(Duration::from_millis(600));
    let shown = drawn.take();
    assert!(shown.contains(&tooltip), "{shown:?}");
    let other = owner_of(&format!("key:{}", "ab".repeat(32)), 1);
    let updated = || icon(other, &presses[1]).with_text("one");
    contribute(app, vec![updated()]);
    // Another zoom draws again all that is there.
    drawn.take();
    app.update_appearance(|appearance| appearance.zoom = 1.1);
    let shown = drawn.take();
    assert!(!shown.contains(&tooltip), "{shown:?}");
    contribute(app, vec![item(1, "one", &presses[0])]);
    focus(app, &id(1));
    let at = hold(app, &id(1));
    contribute(app, vec![updated()]);
    release(app, at);
    app.press("enter");
    assert_eq!(presses.map(|count| count.take()), [0, 0]);
}

/// The layout does not hold the bar: while something is dragged a value comes, and an item that
/// has to leave goes at once, with the focus that it had.
#[gpui::test]
fn an_item_changes_and_leaves_during_a_drag(cx: &mut TestAppContext) {
    let mut app = open(cx);
    let app = &mut app;
    let none = Presses::default();
    contribute(app, vec![item(1, "one", &none), item(2, "two", &none)]);
    focus(app, &id(1));
    let first = app.focused_control();
    assert_eq!(first.as_deref(), Some(&*id(1)));
    app.update(|wb, _, cx| wb.remove_status_item(owner(1), cx));
    let next = app.focused_control();
    assert!(next.is_none_or(|own| !own.starts_with("status-plugin")));
    app.press("enter");
    assert_eq!(none.take(), 0);
    contribute(app, vec![item(1, "one", &none), item(2, "two", &none)]);
    app.click("edit-layout");
    let at = hold(app, "catalog-tile-host-terminal");
    drag_to(app, at + point(px(-40.0), px(30.0)));
    say(app, 2, "three");
    assert_eq!(said(app, 2).as_deref(), Some("three"));
    app.update(|wb, _, cx| wb.remove_status_item(owner(1), cx));
    assert!(!app.exists(&id(1)) && app.exists(&id(2)));
    assert!(app.read(|wb, _| wb.dragging()));
    app.press("escape");
    release(app, at);
}

/// The items of the plugins that fit whole are shown, from the first on; GeppIO's lose nothing.
#[gpui::test]
fn contributed_items_go_first_when_the_room_ends(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let row = row_of(app, "notes.txt");
    app.click(&row);
    let own = ["status-terminal", "status-language"];
    let resize = |app: &mut ViewTest<Workbench>, width: f32| {
        app.cx().simulate_resize(size(px(width), px(SIZE.1)));
        app.settle();
    };
    let none = Presses::default();
    // More than the widest window has room for.
    let every = 1..=12;
    let items = || -> Vec<_> { every.clone().map(|n| item(n, WIDEST, &none)).collect() };
    let mut counts = Vec::new();
    for width in [1280.0, 1000.0, 800.0, 600.0] {
        resize(app, width);
        contribute(app, Vec::new());
        let alone = own.map(|id| app.bounds(id));
        assert_eq!(contribute(app, items()), []);
        assert_eq!(own.map(|id| app.bounds(id)), alone, "{width}");
        let shown: Vec<bool> = every.clone().map(|n| app.exists(&id(n))).collect();
        let count = shown.iter().take_while(|shown| **shown).count();
        assert!(shown.iter().skip(count).all(|shown| !shown), "{shown:?}");
        for number in every.clone().take(count) {
            let at = ends(app, &id(number));
            assert!(at.0 > alone[0].right() && at.1 < alone[1].left());
        }
        counts.push(count);
    }
    // Some and not all in the widest window, and never more in a narrower one.
    assert!((1..12).contains(&counts[0]), "{counts:?}");
    let fewer = counts.is_sorted_by(|wide, narrow| wide >= narrow);
    assert!(fewer && counts[0] > counts[3], "{counts:?}");
}
