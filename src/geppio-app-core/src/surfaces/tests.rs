//! The registry's rules, and one surface in two places of a small view.
use geppio_core::workbench::product;
use geppio_plugin_api::{PluginId, PluginRef, Publisher};
use geppio_plugin_host::{Installation, InstallationId};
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

/// A widget type that a plugin could declare too.
fn declared(type_id: &str) -> WidgetType {
    let [_, explorer, ..] = product::types();
    WidgetType {
        id: type_id.to_owned(),
        ..explorer
    }
}

fn widget(type_id: &'static str) -> Offer {
    Offer::Widget(Box::new(Widget {
        declared: declared(type_id),
        scrolls: false,
    }))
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
    let surface = Surface::new(id, Msg::CommonNotes, draw);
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
    assert_eq!(notes.widget().map(Widget::type_id), Some("host:notes"));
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

/// The installation `number` of a plugin.
fn owner(number: u8) -> Owner {
    let plugin = PluginRef {
        publisher: Publisher::Local,
        id: PluginId::parse("acme.notes").expect("a plugin id"),
    };
    let installation = InstallationId::from_bytes([number; 16]);
    Owner::of(&Installation::new(plugin, installation))
}

fn name(text: &str) -> SurfaceName {
    SurfaceName::parse(text).expect("a surface name")
}

/// The widget `text` of a plugin, as `declared` says.
fn of_plugin(owner: Owner, text: &str, declared: WidgetType) -> Surface<Places> {
    let widget = Widget::of_plugin(owner, &name(text), declared);
    let id = SurfaceId::of_plugin(owner, &name(text));
    let own = Surface::of_widget(id, widget, |_, _, _, _| div().into_any_element());
    own.from_plugin("Notes")
}

/// Whose each surface is, and its name.
fn names(surfaces: &Surfaces<Places>) -> Vec<(Contributor, String)> {
    let entries = surfaces.iter();
    let names = entries.map(|entry| (entry.id.contributor(), entry.id.as_str().to_owned()));
    names.collect()
}

#[test]
fn a_widget_is_what_its_type_says() {
    crate::text::preset(crate::text::Locale::En);
    let draw =
        |_: &mut Places, _: &Showing, _: &mut Window, _: &mut Context<Places>| -> AnyElement {
            div().into_any_element()
        };
    for maximize in [true, false] {
        let mut declared = declared("host:notes");
        declared.title = Msg::CommonNotes.into();
        declared.maximize = maximize;
        let widget = Widget {
            declared,
            scrolls: false,
        };
        let surface = Surface::<Places>::of_widget(NOTES, widget, draw);
        assert_eq!(surface.title(), "Notes");
        assert!(surface.offers(frame(true)));
        assert_eq!(surface.offers(Presentation::Maximized), maximize);
    }
}

#[test]
fn a_widget_with_the_name_of_somebody_else_is_refused() {
    let mut surfaces = Surfaces::default();
    // One of GeppIO's under the name of a plugin's.
    let taken = owner(1).widget_type("board");
    let widget = Widget {
        declared: declared(&taken),
        scrolls: true,
    };
    let own = surface(NOTES, vec![Offer::Widget(Box::new(widget))]);
    let refused = Refused::Type { id: NOTES };
    assert_eq!(surfaces.register(own), Err(refused.clone()));
    assert_eq!(
        refused.to_string(),
        "the widget type of the surface `notes` is not its own"
    );
    // One of a plugin under the name of GeppIO's, of another plugin's and of another of its own.
    let id = SurfaceId::of_plugin(owner(1), &name("board"));
    let types = [
        "host:terminal".to_owned(),
        owner(2).widget_type("board"),
        owner(1).widget_type("other"),
    ];
    for type_id in types {
        let widget = Widget {
            declared: declared(&type_id),
            scrolls: true,
        };
        let other = surface(id.clone(), vec![Offer::Widget(Box::new(widget))]);
        let other = other.from_plugin("Notes");
        let refused = Refused::Type { id: id.clone() };
        assert_eq!(surfaces.register(other), Err(refused), "{type_id}");
    }
    assert_eq!(surfaces.iter().count(), 0);
    // Whatever id the declaration came with, the owner gives the one that counts.
    let own = of_plugin(owner(1), "board", declared("host:terminal"));
    assert_eq!(surfaces.register(own), Ok(()));
    assert!(surfaces.of_type(&taken).is_some() && surfaces.of_type("host:terminal").is_none());
}

/// A title alone could be that of one of GeppIO's, so whose a surface is goes with it from the
/// start, whatever it can be shown as.
#[test]
fn a_surface_of_a_plugin_names_it_or_is_refused() {
    let mut surfaces = Surfaces::default();
    let id = SurfaceId::of_plugin(owner(1), &name("board"));
    let unnamed = surface(id.clone(), vec![activity("board")]);
    let named = unnamed.clone().from_plugin("Almanac");
    let refused = Refused::Unnamed { id: id.clone() };
    assert_eq!(surfaces.register(unnamed), Err(refused.clone()));
    assert_eq!(
        refused.to_string(),
        "the surface `board` does not name its plugin"
    );
    assert_eq!(surfaces.register(named), Ok(()));
    let own = surfaces.get(&id).and_then(Surface::plugin);
    assert_eq!(own.map(SharedString::as_ref), Some("Almanac"));
    // One of GeppIO's is nobody else's.
    let geppio = surface(NOTES, vec![activity("notes")]).from_plugin("Almanac");
    assert_eq!(geppio.plugin(), None);
}

/// Whoever reads the title of a plugin's widget reads whose it is, from the registry and from the
/// layout's model: the title alone has a name of its own.
#[test]
fn a_title_of_a_plugin_says_whose_it_is() {
    crate::text::preset(crate::text::Locale::En);
    let mut twin = declared("");
    twin.title = "Terminal".into();
    let (list, refused) =
        Surfaces::<Places>::default()
            .with_plugins([of_plugin(owner(1), "board", twin).from_plugin("Almanac")]);
    assert_eq!(refused, []);
    let own = list.iter().next().expect("it was taken");
    let whose = "Plugin Almanac \u{2014} Terminal";
    assert_eq!(
        (own.title(), own.bare_title()),
        (whose.into(), "Terminal".into())
    );
    let read = |title: &TextArg| crate::text::current().arg(title);
    let shown = own.widget().expect("it is a widget");
    assert_eq!(read(&shown.declared.title), whose);
    let types = list.widget_types();
    let own = types.contributed(shown.type_id()).expect("a type");
    assert_eq!(read(&own.title), whose);
    // One of GeppIO's has its title alone.
    let own = surface(NOTES, vec![widget("host:notes")]);
    assert_eq!(
        (own.title(), own.bare_title()),
        ("Notes".into(), "Notes".into())
    );
}

#[test]
fn a_plugins_widget_that_declares_too_much_is_refused() {
    let mut surfaces = Surfaces::default();
    let mut wide = declared("");
    wide.tab_member = true;
    let entry = of_plugin(owner(1), "board", wide);
    let refused = Refused::Wide {
        id: entry.id.clone(),
    };
    assert_eq!(surfaces.register(entry), Err(refused.clone()));
    let said = "the widget of the surface `board` declares more than a plugin's can";
    assert_eq!(refused.to_string(), said);
    assert_eq!(surfaces.iter().count(), 0);
}

/// The manifest allows a smallest size of one pixel.
#[test]
fn a_plugins_widget_that_asks_for_too_little_gets_the_least_size() {
    let mut small = declared("");
    small.constraint.min = Size::new(1.0, 300.0);
    small.constraint.default = Size::new(120.0, 300.0);
    small.constraint.region_min.sidebar = Some(Size::new(1.0, 1.0));
    small.constraint.region_min.bottom = Some(Size::new(90.0, 200.0));
    let (surfaces, refused) =
        Surfaces::<Places>::default().with_plugins([of_plugin(owner(1), "board", small)]);
    assert_eq!(refused, []);
    let entry = surfaces.of_type(&owner(1).widget_type("board"));
    let widget = entry.and_then(Surface::widget).expect("registered");
    let c = &widget.declared.constraint;
    assert_eq!(c.min, Size::new(LEAST_SIZE.width, 300.0));
    assert_eq!(c.default, Size::new(LEAST_SIZE.width, 300.0));
    assert_eq!(c.region_min.main, None);
    assert_eq!(c.region_min.sidebar, Some(LEAST_SIZE));
    let bottom = Size::new(LEAST_SIZE.width, 200.0);
    assert_eq!(c.region_min.bottom, Some(bottom));
}

#[test]
fn two_contributors_can_use_one_name() {
    let board = |by: Owner| of_plugin(by, "board", declared(""));
    let mut surfaces = Surfaces::default();
    let own = surface(SurfaceId::new_static("board"), vec![widget("host:board")]);
    assert_eq!(surfaces.register(own), Ok(()));
    let (mut surfaces, refused) = surfaces.with_plugins([board(owner(1)), board(owner(2))]);
    assert_eq!(refused, []);
    assert_eq!(surfaces.iter().count(), 3);
    for by in [owner(1), owner(2)] {
        let shown = surfaces.of_type(&by.widget_type("board"));
        let id = SurfaceId::of_plugin(by, &name("board"));
        assert_eq!(shown.map(|surface| &surface.id), Some(&id));
        assert_eq!(id.contributor(), Contributor::Plugin(by));
        assert_ne!(id, SurfaceId::new_static("board"));
    }
    // The same one twice: the first stays.
    let again = surfaces.register(board(owner(1)));
    let id = SurfaceId::of_plugin(owner(1), &name("board"));
    let by = Contributor::Plugin(owner(1));
    assert_eq!(again, Err(Refused::Taken { id, by }));
}

#[test]
fn what_the_plugins_have_is_made_again_whole_and_in_their_order() {
    let entry = |by: u8, text: &str| of_plugin(owner(by), text, declared(""));
    let mut surfaces = Surfaces::default();
    for (id, type_id) in [(NOTES, "host:notes"), (LIST, "host:list")] {
        assert_eq!(
            surfaces.register(surface(id, vec![widget(type_id)])),
            Ok(())
        );
    }
    let own = [
        (Contributor::BuiltIn, "notes".to_owned()),
        (Contributor::BuiltIn, "list".to_owned()),
    ];
    let by = |number: u8, text: &str| (Contributor::Plugin(owner(number)), text.to_owned());
    let first = [entry(1, "zebra"), entry(1, "ant"), entry(2, "bee")];
    let (surfaces, refused) = surfaces.with_plugins(first);
    assert_eq!(refused, []);
    let all = [by(1, "zebra"), by(1, "ant"), by(2, "bee")];
    assert_eq!(names(&surfaces), [&own[..], &all].concat());
    // An update of the first one gives it another widget, and keeps its place.
    let updated = [entry(1, "zebra"), entry(1, "new"), entry(2, "bee")];
    let before = names(&surfaces);
    let (next, refused) = surfaces.with_plugins(updated);
    assert_eq!(refused, []);
    // Whoever asks can still leave everything as it is.
    assert_eq!(names(&surfaces), before);
    let all = [by(1, "zebra"), by(1, "new"), by(2, "bee")];
    assert_eq!(names(&next), [&own[..], &all].concat());
    // One that is refused does not keep the others out.
    let mut wide = declared("");
    wide.tab_host = true;
    let refused = of_plugin(owner(1), "zebra", wide);
    let id = refused.id.clone();
    let left = [refused, entry(2, "bee")];
    let (next, refused) = next.with_plugins(left);
    assert_eq!(refused, [Refused::Wide { id }]);
    assert_eq!(names(&next), [&own[..], &[by(2, "bee")]].concat());
    let (next, refused) = next.with_plugins([]);
    assert_eq!(refused, []);
    assert_eq!(names(&next), own);
}

#[test]
fn the_model_is_given_the_widget_types_of_the_surfaces() {
    let mut surfaces = Surfaces::default();
    let entries = [
        surface(NOTES, vec![widget("host:notes")]),
        surface(SurfaceId::new_static("search"), vec![activity("search")]),
        surface(LIST, vec![widget("host:list")]),
    ];
    for entry in entries {
        assert_eq!(surfaces.register(entry), Ok(()));
    }
    let board = of_plugin(owner(1), "board", declared(""));
    let (surfaces, refused) = surfaces.with_plugins([board]);
    assert_eq!(refused, []);
    let types = surfaces.widget_types();
    let named: Vec<&str> = types.types().iter().map(|t| t.id.as_str()).collect();
    let board = owner(1).widget_type("board");
    assert_eq!(named, ["host:notes", "host:list", &board]);
    assert!(types.own("host:list").is_some() && types.own(&board).is_none());
    for shown in surfaces.iter().filter_map(Surface::widget) {
        assert_eq!(types.contributed(shown.type_id()), Some(&shown.declared));
    }
}
