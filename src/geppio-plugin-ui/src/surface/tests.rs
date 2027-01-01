//! An area in a window: what a person sees, reads with assistive technology and does in it.

mod acts;
mod back;
mod budget;
mod changes;
mod choices;
mod copies;
mod draws;
mod edges;
mod fields;
mod filling;
mod focus;
mod in_view;
mod in_view_focus;
mod in_view_paid;
mod lists;
mod lock;
mod next;
mod places;
mod room;
mod rows;
mod tabs;
mod texts;
mod waiting;
mod written;

use std::sync::Arc;

use geppio_plugin_api::protocol::{UiHappened, UiValue};
use geppio_plugin_api::view::{Data, Target};
use geppui::automation::Shown;
use geppui::testing::ViewTest;
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Render, Role, Styled, TestAppContext, Window,
    div, px,
};

use super::area::Area;
use super::*;
use crate::draw::Told;
use crate::draw::fill::FRAMES;
use crate::look::RING;
use crate::prepared::Run;
use crate::testkit::{
    AREA, PLUGIN, RUN, a_text, application, column, key, node, prepared, prepared_by, set, text,
};

/// A window with an area in its corner that has as much room for its tree as the test says, between
/// what it keeps free at its edges.
pub(super) struct Host {
    surface: Surface,
    /// None takes the area off the screen.
    size: Option<(f32, f32)>,
    lock: Lock,
    /// How often what is behind the area heard of the pointer.
    moved: usize,
    /// A dialog of the application is open.
    asks: bool,
    /// Something else that the application draws after the area.
    also: Option<Also>,
    heard: Vec<Happened>,
}

type Also = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// What stands for a tree that did not come yet.
const LOADING: &str = "area-loading";

impl Host {
    /// What a test reads of the area itself.
    fn area<'a>(&self, cx: &'a App) -> &'a Area {
        self.surface.area.read(cx)
    }
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let also = self.also.as_ref().map(|also| also(window, cx));
        let area = self.size.map(|(width, height)| {
            let around = |inside: f32| px(inside + 2.0 * RING);
            let place = div().w(around(width)).h(around(height));
            let place = place.on_mouse_move(cx.listener(|host, _, _, _| host.moved += 1));
            place.child(self.surface.element(self.lock))
        });
        let asks = self.asks.then(|| {
            let answer = geppui::button("yes").label("Yes");
            geppui::dialog("ask", "Ask").child(answer)
        });
        div()
            .size_full()
            .children(area)
            .children(asks)
            .children(also)
            // As in the window of the application.
            .on_key_down(|event, window, cx| match &event.keystroke {
                own if own.key != "tab" => {}
                own if own.modifiers.shift => geppui::layers::focus_previous(window, cx),
                _ => geppui::layers::focus_next(window, cx),
            })
    }
}

/// An area with room for 200 by 100 that shows `view`.
pub(super) fn open(cx: &mut TestAppContext, view: &str) -> ViewTest<Host> {
    let shown = prepared(view);
    open_with(cx, move |surface, cx| surface.show(Some(shown), cx))
}

/// An area with room for 200 by 100, after `first`.
fn open_with(cx: &mut TestAppContext, first: impl FnOnce(&Surface, &mut App)) -> ViewTest<Host> {
    ViewTest::open(cx, (640.0, 480.0), |_, cx| {
        let host = cx.weak_entity();
        let tell = move |happened: &Happened, cx: &mut App| {
            let _ = host.update(cx, |host: &mut Host, _| host.heard.push(happened.clone()));
        };
        let surface = Surface::new(AREA, PLUGIN, application(), tell, cx);
        first(&surface, cx);
        Host {
            surface,
            size: Some((200.0, 100.0)),
            lock: Lock::Open,
            moved: 0,
            asks: false,
            also: None,
            heard: Vec::new(),
        }
    })
}

/// A column of these.
fn listed(children: &[String]) -> String {
    let children: Vec<&str> = children.iter().map(String::as_str).collect();
    column("", &children)
}

pub(super) fn show(host: &mut ViewTest<Host>, view: &str) {
    show_by(host, view, RUN);
}

/// Shows `view`, which the run `run` of the plugin gave.
fn show_by(host: &mut ViewTest<Host>, view: &str, run: Run) {
    let shown = prepared_by(view, run);
    host.update(|host, _, cx| host.surface.show(Some(shown), cx));
}

/// Takes the tree away.
fn show_nothing(host: &mut ViewTest<Host>) {
    host.update(|host, _, cx| host.surface.show(None, cx));
}

fn give(host: &mut ViewTest<Host>, values: &Values) {
    let values = Arc::new(values.clone());
    host.update(|host, _, cx| host.surface.set(values, cx));
}

/// The plugin moves the focus to `target`, or to the area, in its answer to the last act.
fn focus_on(host: &mut ViewTest<Host>, target: Option<Target>) {
    host.update(|host, window, cx| {
        let act = (application().last)(cx);
        host.surface.focus_on(target, act, window, cx);
    });
}

/// Gives the area so much room.
fn resize(host: &mut ViewTest<Host>, width: f32, height: f32) {
    host.update(|host, _, cx| {
        host.size = Some((width, height));
        cx.notify();
    });
}

/// One frame more, if somebody asked for one.
fn next_frame(host: &mut ViewTest<Host>) -> bool {
    let cx = host.cx();
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    asked > 0
}

/// All the frames until nothing is left for a later one: it ends by itself, long before the area would
/// stop it.
fn fill(host: &mut ViewTest<Host>) {
    let mut frames = 0;
    while next_frame(host) {
        frames += 1;
        assert!(frames < FRAMES / 2, "it never ends");
    }
}

/// Does something to the area, and draws the first frame after it alone.
fn one_frame(host: &mut ViewTest<Host>, act: impl FnOnce(&Surface, &mut App)) {
    let surface = host.read(|host, _| host.surface.clone());
    host.cx().update(|_, cx| act(&surface, cx));
}

/// Shows `view`, and draws the first frame of it alone.
fn first_frame(host: &mut ViewTest<Host>, view: &str) -> Told {
    told(host);
    let shown = prepared(view);
    one_frame(host, |surface, cx| surface.show(Some(shown), cx));
    let [first] = &told(host)[..] else {
        panic!("it is one frame");
    };
    first.clone()
}

/// What each frame of the area did since the last time that this was asked. It draws none.
fn told(host: &mut ViewTest<Host>) -> Vec<Told> {
    let area = host.read(|host, _| host.surface.area.clone());
    host.cx()
        .update(|_, cx| area.update(cx, |area, _| std::mem::take(&mut area.told)))
}

/// What the plugin was told since the last time, with the number of each.
fn happened(host: &mut ViewTest<Host>) -> Vec<Happened> {
    host.update(|host, _, _| std::mem::take(&mut host.heard))
}

/// What the plugin was told since the last time.
fn heard(host: &mut ViewTest<Host>) -> Vec<UiHappened> {
    happened(host).into_iter().map(|own| own.what).collect()
}

fn pressed(key: &str) -> UiHappened {
    UiHappened::Activate {
        target: Some(node(key)),
    }
}

/// The node is on, or off, by an act of the person.
fn turned(key: &str, on: bool) -> UiHappened {
    UiHappened::Change {
        target: node(key),
        value: UiValue::Flag(on),
    }
}

/// `chosen` was chosen in the node `of`.
fn chose(of: &str, chosen: &str) -> UiHappened {
    UiHappened::Select {
        target: node(of),
        value: key(chosen),
    }
}

/// The field holds `text`, by an act of the person.
fn typed(key: &str, text: &str) -> UiHappened {
    UiHappened::Change {
        target: node(key),
        value: UiValue::Text(data(text)),
    }
}

fn data(text: &str) -> Data {
    Data::new(text).expect("it is short")
}

fn draws(host: &ViewTest<Host>) -> usize {
    host.read(|host, cx| host.area(cx).draws)
}

/// Whether the area itself has the focus, and none of its nodes.
fn on_surface(host: &mut ViewTest<Host>) -> bool {
    host.update(|host, window, cx| host.area(cx).focus.is_focused(window))
}

/// Whether the focus is in the area.
fn in_surface(host: &mut ViewTest<Host>) -> bool {
    host.update(|host, window, cx| host.area(cx).focus.contains_focused(window, cx))
}

/// The node `id` as assistive technology gets it.
fn shown(host: &mut ViewTest<Host>, id: &str) -> Shown {
    let mut all = host.elements().into_iter();
    all.find(|own| own.id == id)
        .unwrap_or_else(|| panic!("{id} is not drawn"))
}

fn name(host: &mut ViewTest<Host>, id: &str) -> Option<String> {
    shown(host, id).name.map(|name| name.to_string())
}

#[gpui::test]
fn each_kind_of_content_has_its_role_and_says_its_text(cx: &mut TestAppContext) {
    let mut host = open(
        cx,
        &column(
            "",
            &[
                &text("body", "x", ""),
                &text("title", "x", r#""variant":"heading""#),
                r#"{"kind":"icon","key":"image","icon":"git","label":{"data":"x"}}"#,
                r#"{"kind":"icon","key":"plain","icon":"git"}"#,
                r#"{"kind":"badge","key":"badge","text":{"data":"x"},"color":"warning"}"#,
                r#"{"kind":"empty","key":"none","title":{"data":"x"},"body":{"data":"y"},"icon":"bell"}"#,
            ],
        ),
    );
    let of = |host: &mut ViewTest<Host>, id: &str| {
        let own = shown(host, id);
        (own.role, own.name.map(|name| name.to_string()))
    };
    let says = |role: Role, text: &str| (Some(role), Some(text.to_owned()));
    assert_eq!(of(&mut host, "area-body"), says(Role::Paragraph, "x"));
    assert_eq!(of(&mut host, "area-title"), says(Role::Heading, "x"));
    assert_eq!(of(&mut host, "area-image"), says(Role::Image, "x"));
    assert_eq!(of(&mut host, "area-badge"), says(Role::Label, "x"));
    assert_eq!(of(&mut host, "area-none-title"), says(Role::Heading, "x"));
    assert_eq!(
        of(&mut host, "area-none-detail"),
        says(Role::Paragraph, "y")
    );
    assert!(!host.exists("area-plain"), "decoration is not announced");
}

/// An icon whose label says nothing is decoration, and a badge without a text is not there: it
/// would be an empty pill.
#[gpui::test]
fn what_says_nothing_is_not_announced(cx: &mut TestAppContext) {
    let mut host = open(
        cx,
        &column(
            "",
            &[
                r#"{"kind":"icon","key":"image","icon":"git","label":{"data":" "}}"#,
                r#"{"kind":"badge","key":"blank","text":{"data":" "}}"#,
                r#"{"kind":"badge","key":"badge","text":{"bind":"status.count"}}"#,
            ],
        ),
    );
    assert!(!host.exists("area-image"));
    assert!(!host.exists("area-blank"));
    assert!(!host.exists("area-badge"));
    give(
        &mut host,
        &set(&Values::default(), &[("count", a_text("3"))]),
    );
    assert_eq!(name(&mut host, "area-badge").as_deref(), Some("3"));
}

/// What the plugin sets shows without another tree, and the area is drawn again only for a value
/// that it shows.
#[gpui::test]
fn a_binding_updates_without_a_delivery(cx: &mut TestAppContext) {
    let mut host = open(
        cx,
        r#"{"kind":"text","key":"t","text":{"bind":"status.text","text":"go"}}"#,
    );
    assert_eq!(name(&mut host, "area-t").as_deref(), Some("Go"));
    let before = draws(&host);
    let other = set(&Values::default(), &[("other", a_text("x"))]);
    give(&mut host, &other);
    assert_eq!(draws(&host), before, "nothing of it shows");
    let values = set(&other, &[("text", a_text("now"))]);
    give(&mut host, &values);
    assert_eq!(name(&mut host, "area-t").as_deref(), Some("now"));
    assert_eq!(draws(&host), before + 1);
    // A tree that comes later shows the values it missed.
    show(
        &mut host,
        r#"{"kind":"text","key":"u","text":{"bind":"status.other"}}"#,
    );
    assert_eq!(name(&mut host, "area-u").as_deref(), Some("x"));
}

/// A person who comes into the area hears whose it is, in the application's words, from its
/// beginning. Before its first tree, and once it lost its tree, there is nothing to see in it, and it
/// says that to who does not see.
#[gpui::test]
fn an_area_is_a_group_with_a_name_before_it_has_a_tree(cx: &mut TestAppContext) {
    let mut host = open_with(cx, |_, _| {});
    let is_the_area = |host: &mut ViewTest<Host>| {
        let own = shown(host, AREA);
        assert_eq!(own.role, Some(Role::Group));
        assert_eq!(own.name.as_deref(), Some("area of Notes"));
    };
    is_the_area(&mut host);
    assert_eq!(name(&mut host, LOADING).as_deref(), Some("nothing yet"));
    host.update(|_, window, cx| window.focus_next(cx));
    assert!(!in_surface(&mut host), "Tab has nothing to do in it");
    show(&mut host, &text("t", "x", ""));
    is_the_area(&mut host);
    assert!(host.exists("area-t") && !host.exists(LOADING));
    show_nothing(&mut host);
    is_the_area(&mut host);
    assert!(!host.exists("area-t") && host.exists(LOADING));
    // A tree of which nothing shows is one: it is not on its way.
    show(&mut host, &text("t", "x", r#""visible":false"#));
    is_the_area(&mut host);
    assert!(!host.exists("area-t") && !host.exists(LOADING));
}

/// Another language may have another name for the plugin.
#[gpui::test]
fn an_area_takes_the_name_of_its_plugin_in_another_language(cx: &mut TestAppContext) {
    let mut host = open(cx, &text("t", "x", ""));
    let before = draws(&host);
    host.update(|host, _, cx| host.surface.rename(PLUGIN, cx));
    assert_eq!(draws(&host), before, "it is the same");
    host.update(|host, _, cx| host.surface.rename("Notas", cx));
    assert_eq!(name(&mut host, AREA).as_deref(), Some("area of Notas"));
}

/// The window is painted again beside an area that did not change, from what it was: that has no
/// nodes for assistive technology. So the area is drawn with the window while it is read.
#[gpui::test]
fn an_area_stays_for_who_reads_it_when_something_beside_it_changes(cx: &mut TestAppContext) {
    let mut host = open(cx, &text("t", "said", ""));
    host.cx().simulate_accessibility_activation();
    host.settle();
    for _ in 0..2 {
        host.update(|_, _, cx| cx.notify());
        let tree = host.update(|_, window, _| window.debug_a11y_tree_json());
        let tree = tree.expect("assistive technology reads the window");
        assert!(
            tree.contains("said") && tree.contains("area of Notes"),
            "{tree}"
        );
    }
}

/// What an area shows no more is let go of, and not on the interface's thread: neither the area nor
/// what is on screen keeps a node of the tree, or the values.
#[gpui::test]
fn nothing_is_kept_of_a_tree_that_another_takes_the_place_of(cx: &mut TestAppContext) {
    use crate::testkit::{button, field, list, scroll, segmented, select, switch, tabs};

    let bound = r#"{"kind":"text","key":"b","text":{"bind":"status.text"}}"#;
    let view = column(
        "",
        &[
            bound,
            &button("go", ""),
            &field("f", ""),
            &switch("toggle", "on", ""),
            &segmented("side", &["a", "b"], ""),
            &select("menu", &["a", "b"], ""),
            &tabs(
                "tabs",
                "one",
                &[("one", &[&text("t", "x", "")]), ("two", &[])],
                "",
            ),
            &list("rows", &[("r", "", &[&text("u", "x", "")])], ""),
            &scroll("s", &[&text("v", "x", "")]),
        ],
    );
    let tree = prepared(&view);
    let nodes: Vec<_> = tree.pieces().map(Arc::downgrade).collect();
    let values = Arc::new(set(&Values::default(), &[("text", a_text("now"))]));
    let given = values.clone();
    let mut host = open_with(cx, move |surface, cx| {
        surface.show(Some(tree), cx);
        surface.set(given, cx);
    });
    resize(&mut host, 400.0, 400.0);
    host.click("area-menu");
    assert!(host.exists("area-rows-r-u") && host.exists("area-menu-caption"));
    let kept = || nodes.iter().filter(|node| node.strong_count() > 0).count();
    // The area's, and that of this test.
    assert_eq!((kept(), Arc::strong_count(&values)), (nodes.len(), 2));
    show(&mut host, &text("t", "x", ""));
    give(&mut host, &Values::default());
    assert_eq!((kept(), Arc::strong_count(&values)), (0, 1));
}
