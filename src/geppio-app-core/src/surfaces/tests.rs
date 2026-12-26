//! The registry's rules, and one surface in two places of a small view.
use geppui::AutomationId;
use geppui::testing::{ViewTest, appearance};
use gpui::{IntoElement, ParentElement, Render, Styled, TestAppContext, div, px};

use super::*;
use crate::text::Msg;

const NOTES: SurfaceId = SurfaceId::new_static("notes");
const LIST: SurfaceId = SurfaceId::new_static("list");

/// A frame of Main, live as it says and not in Edit.
fn frame(live: bool) -> Presentation {
    Presentation::Widget {
        region: Region::Main,
        live,
        locked: false,
    }
}

fn widget(type_id: &'static str) -> Offer {
    Offer::Widget(Widget {
        type_id: type_id.into(),
        scrolls: false,
    })
}

fn activity(key: &'static str) -> Offer {
    Offer::Activity(Activity::new(key, Msg::CommonNotes, "folder"))
}

fn floating(key: &'static str) -> Offer {
    Offer::Floating(Floating {
        key: key.into(),
        size: (300.0, 200.0),
        step: 1.0,
    })
}

/// A surface that draws an element with its id and the kind of its place.
fn surface(id: SurfaceId, offers: Vec<Offer>) -> Surface<Places> {
    let name = id.clone();
    let draw =
        move |places: &mut Places, showing: &Showing, _: &mut Window, _: &mut Context<Places>| {
            places.drawn += 1;
            let place = match showing.at {
                Presentation::Widget { .. } => "widget",
                Presentation::Picture { .. } => "picture",
                Presentation::Maximized => "maximized",
                _ => "elsewhere",
            };
            div()
                .automation_id(format!("{}-{place}", name.as_str()))
                .w(px(showing.width))
                .h(px(showing.height))
                .into_any_element()
        };
    let surface = Surface::new(id, Contributor::BuiltIn, Msg::CommonNotes, draw);
    offers.into_iter().fold(surface, Surface::with)
}

/// A view with a frame for the widget type `host:notes` and a layer for what is maximized. It
/// names no surface.
struct Places {
    surfaces: Surfaces<Places>,
    maximized: Option<SurfaceId>,
    drawn: usize,
}

impl Places {
    fn place(
        &mut self,
        id: &SurfaceId,
        at: Presentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let draw = self.surfaces.factory(id, at)?;
        let showing = Showing {
            at,
            width: 30.0,
            height: 20.0,
            m: Metrics::new(1.0, 1.0),
            t: appearance().theme(),
        };
        Some(draw(self, &showing, window, cx))
    }
}

impl Render for Places {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn = 0;
        let framed = self.surfaces.of_type("host:notes").map(|s| s.id.clone());
        let framed = framed.and_then(|id| self.place(&id, frame(true), window, cx));
        let maximized = self.maximized.clone();
        let maximized =
            maximized.and_then(|id| self.place(&id, Presentation::Maximized, window, cx));
        div().size_full().children(framed).children(maximized)
    }
}

fn open(cx: &mut TestAppContext, notes: Option<Surface<Places>>) -> ViewTest<Places> {
    ViewTest::open(cx, (200.0, 100.0), move |_, _| {
        let mut surfaces = Surfaces::default();
        if let Some(surface) = notes {
            surfaces.register(surface).expect("an empty registry");
        }
        Places {
            surfaces,
            maximized: None,
            drawn: 0,
        }
    })
}

#[gpui::test]
fn a_surface_registered_once_shows_in_each_place_it_offers(cx: &mut TestAppContext) {
    let offers = vec![widget("host:notes"), Offer::Maximized];
    let mut view = open(cx, Some(surface(NOTES, offers)));
    assert!(view.exists("notes-widget") && !view.exists("notes-maximized"));
    view.update(|places, _, cx| {
        places.maximized = Some(NOTES);
        cx.notify();
    });
    assert!(view.exists("notes-widget") && view.exists("notes-maximized"));
    let size = view.bounds("notes-maximized").size;
    assert_eq!((size.width, size.height), (px(30.0), px(20.0)));
}

#[gpui::test]
fn a_place_that_is_not_offered_and_an_id_that_nobody_has_draw_nothing(cx: &mut TestAppContext) {
    let mut view = open(cx, Some(surface(NOTES, vec![widget("host:notes")])));
    for id in [NOTES, LIST] {
        view.update(|places, _, cx| {
            places.maximized = Some(id.clone());
            cx.notify();
        });
        assert_eq!(view.read(|places, _| places.drawn), 1, "the frame alone");
    }
    let mut empty = open(cx, None);
    assert!(!empty.exists("notes-widget"));
    assert_eq!(empty.read(|places, _| places.drawn), 0);
}

#[test]
fn a_taken_id_is_refused() {
    let mut surfaces = Surfaces::default();
    let first = surface(NOTES, vec![widget("host:notes")]);
    assert_eq!(surfaces.register(first), Ok(()));
    let taken = Refused::Taken {
        id: NOTES,
        by: Contributor::BuiltIn,
    };
    let again = surface(NOTES, vec![widget("host:other")]);
    assert_eq!(surfaces.register(again), Err(taken.clone()));
    assert!(
        surfaces.of_type("host:other").is_none(),
        "the first one stays"
    );
    assert_eq!(
        taken.to_string(),
        "the surface `notes`, its widget type or a key of it is registered"
    );
}

#[test]
fn a_taken_widget_type_is_refused() {
    let mut surfaces = Surfaces::default();
    let first = surface(NOTES, vec![widget("host:notes")]);
    assert_eq!(surfaces.register(first), Ok(()));
    let taken = Refused::Taken {
        id: LIST,
        by: Contributor::BuiltIn,
    };
    let again = surface(LIST, vec![widget("host:notes")]);
    assert_eq!(surfaces.register(again), Err(taken));
    let shown = surfaces.of_type("host:notes").map(|surface| &surface.id);
    assert_eq!(shown, Some(&NOTES), "the first one stays");
    assert!(surfaces.get(&LIST).is_none());
    // Two that are no widgets have no type in common.
    let (one, two) = (SurfaceId::new_static("one"), SurfaceId::new_static("two"));
    assert_eq!(surfaces.register(surface(one, Vec::new())), Ok(()));
    assert_eq!(surfaces.register(surface(two, Vec::new())), Ok(()));
}

#[test]
fn a_taken_key_and_one_that_makes_no_element_id_are_refused() {
    for offer in [activity, floating] {
        let mut surfaces = Surfaces::default();
        assert_eq!(
            surfaces.register(surface(NOTES, vec![offer("own")])),
            Ok(())
        );
        let taken = Refused::Taken {
            id: LIST,
            by: Contributor::BuiltIn,
        };
        assert_eq!(
            surfaces.register(surface(LIST, vec![offer("own")])),
            Err(taken)
        );
        for key in ["", "Own", "own key", "própria", "-", "own-", "own--key"] {
            let refused = Refused::Key { id: LIST };
            let entry = surface(LIST, vec![offer(key)]);
            assert_eq!(surfaces.register(entry), Err(refused), "{key:?}");
        }
        let other = surface(LIST, vec![offer("another-2")]);
        assert_eq!(surfaces.register(other), Ok(()));
    }
    // An activity and a window of one key are two elements.
    let mut surfaces = Surfaces::default();
    let both = surface(NOTES, vec![activity("own")]);
    assert_eq!(surfaces.register(both), Ok(()));
    let window = surface(LIST, vec![floating("own")]);
    assert_eq!(surfaces.register(window), Ok(()));
    let said = "a key of the surface `list` is no part of an element's id";
    assert_eq!(Refused::Key { id: LIST }.to_string(), said);
}

#[test]
fn a_kind_of_place_offered_twice_is_refused() {
    let mut surfaces = Surfaces::default();
    let twice = surface(
        NOTES,
        vec![widget("host:notes"), Offer::Picture, widget("host:other")],
    );
    let refused = Refused::Twice { id: NOTES };
    assert_eq!(surfaces.register(twice), Err(refused.clone()));
    assert!(surfaces.get(&NOTES).is_none());
    let said = "the surface `notes` offers a kind of place twice";
    assert_eq!(refused.to_string(), said);
    // One of each kind is no repetition.
    let each = vec![Offer::Maximized, Offer::Picture, widget("host:notes")];
    assert_eq!(surfaces.register(surface(NOTES, each)), Ok(()));
}

#[test]
fn an_entry_says_where_it_can_be_and_what_it_is_called() {
    crate::text::preset(crate::text::Locale::En);
    let notes = surface(NOTES, vec![Offer::Picture, widget("host:notes")]);
    assert_eq!(notes.title(), "Notes");
    assert_eq!(
        notes.widget().map(|w| w.type_id.as_ref()),
        Some("host:notes")
    );
    assert!(notes.offers(frame(true)) && notes.offers(frame(false)));
    assert!(notes.offers(Presentation::Picture { compact: true }));
    assert!(!notes.offers(Presentation::Maximized));
    let list = surface(LIST, vec![Offer::Maximized]);
    assert!(list.widget().is_none() && !list.offers(frame(true)));
}

#[test]
fn a_picture_and_a_copy_in_edit_take_no_input() {
    let taken = |at: Presentation| (at.live(), at.locked());
    assert_eq!(taken(frame(true)), (true, false));
    assert_eq!(taken(frame(false)), (false, false));
    let edited = Presentation::Widget {
        region: Region::Sidebar,
        live: true,
        locked: true,
    };
    assert_eq!(taken(edited), (true, true));
    assert_eq!(
        taken(Presentation::Picture { compact: false }),
        (false, true)
    );
    assert_eq!(taken(Presentation::Maximized), (true, false));
}

#[test]
fn the_places_of_geppio_code_and_the_windows_find_their_surface() {
    let mut surfaces = Surfaces::default();
    for entry in [
        surface(NOTES, vec![activity("write"), Offer::Main]),
        surface(LIST, vec![Offer::Main, activity("read"), floating("list")]),
    ] {
        assert_eq!(surfaces.register(entry), Ok(()));
    }
    let id = |entry: Option<&Surface<Places>>| entry.map(|entry| entry.id.clone());
    assert_eq!(id(surfaces.of_activity("read")), Some(LIST));
    assert_eq!(id(surfaces.of_activity("nothing")), None);
    assert_eq!(id(surfaces.first(Presentation::Main)), Some(NOTES));
    assert_eq!(id(surfaces.first(Presentation::Floating)), Some(LIST));
    assert_eq!(id(surfaces.first(Presentation::Bottom)), None);
    assert_eq!(surfaces.iter().count(), 2);
    let notes = surfaces.get(&NOTES).expect("registered");
    assert!(notes.offers(Presentation::Activity) && notes.floating().is_none());
}
