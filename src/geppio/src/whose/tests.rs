//! The heading of a frame at each width. Where the window names a plugin is in
//! `testkit::tests_whose`.

use geppui::testing::ViewTest;
use gpui::{Context, IntoElement, Pixels, Render, TestAppContext, Window, px};

use super::*;

const NAME: &str = "widget-plugin-here";
/// What the tooltip has.
const CALLED: &str = "All of it";

/// A heading alone in a room of this width.
struct Room {
    width: Pixels,
    title: &'static str,
    plugin: Option<&'static str>,
}

impl Render for Room {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (m, t) = (geppui::metrics(window, cx), geppui::theme(cx));
        let heading = Heading {
            called: CALLED.into(),
            title: self.title.into(),
            plugin: self.plugin.map(SharedString::from),
            place: "here".to_owned(),
        };
        let room = div().automation_id("room").flex().w(self.width);
        // As high as what it holds.
        let around = div().flex().items_start();
        around.child(room.child(heading.row(false, m, t)))
    }
}

/// Long enough to be cut in any room of these tests.
const LONG: &str = "Everything that was noted since the beginning of it";
/// The room that the beginning of it keeps, and the space before the name.
const BEFORE: Pixels = px(88.0);

fn open(cx: &mut TestAppContext, title: &'static str) -> ViewTest<Room> {
    ViewTest::open(cx, (900.0, 200.0), move |_, _| Room {
        width: px(800.0),
        title,
        plugin: Some("Almanac of the year"),
    })
}

/// How wide the name of the plugin is in a room of `width`.
fn name_in(app: &mut ViewTest<Room>, width: Pixels) -> Pixels {
    app.update(|room, _, cx| {
        room.width = width;
        cx.notify();
    });
    let (room, name) = (app.bounds("room"), app.bounds(NAME));
    assert!(
        name.right() <= room.right() + px(0.5),
        "{name:?} in {room:?}"
    );
    name.size.width
}

/// From the start of the title to the name.
fn before_name(app: &mut ViewTest<Room>) -> Pixels {
    app.bounds(NAME).left() - app.bounds("room").left()
}

#[gpui::test]
fn the_title_gives_up_its_room_before_the_name_of_the_plugin(cx: &mut TestAppContext) {
    let mut app = open(cx, LONG);
    let whole = name_in(&mut app, px(800.0));
    assert!(whole > px(40.0));
    // No room is left for the title but that of its beginning.
    assert_eq!(name_in(&mut app, whole + BEFORE), whole);
    // It keeps that, and the name is cut too.
    let cut = name_in(&mut app, whole + BEFORE - px(20.0));
    assert!(cut < whole && cut > px(0.0), "{cut:?} of {whole:?}");
    assert!(before_name(&mut app) >= BEFORE);
}

/// The room that a title keeps is never more than it takes: the name follows it as closely as any.
#[gpui::test]
fn a_short_title_has_the_name_right_after_it(cx: &mut TestAppContext) {
    for title in ["Git", "Board", "Form of the day"] {
        let mut app = open(cx, title);
        let wide = before_name(&mut app);
        let kept = title.chars().count() as f32 * BEGINNING.1;
        assert!(wide > px(kept + 8.0), "{title}: {wide:?}");
    }
}

#[gpui::test]
fn a_heading_with_a_plugin_is_one_line(cx: &mut TestAppContext) {
    let mut app = open(cx, LONG);
    let line = app.bounds("room").size.height;
    name_in(&mut app, px(120.0));
    assert_eq!(app.bounds("room").size.height, line);
    // One of GeppIO's goes to a second line, as ever.
    app.update(|room, _, cx| {
        room.plugin = None;
        cx.notify();
    });
    assert!(app.bounds("room").size.height > line);
}
