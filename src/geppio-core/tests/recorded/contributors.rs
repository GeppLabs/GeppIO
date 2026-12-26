//! Widget types that come and go with their contributors: a layout keeps the widgets whose type
//! nobody contributes, where the person can still move, resize and remove them, and what a plugin
//! declares counts for what the person does from then on, not for what is there.

use geppio_core::layout::{Direction, Gesture, Region, Size, Surface};
use geppio_core::workbench::codec::read_workbench;
use geppio_core::workbench::commands::ResizePair;
use geppio_core::workbench::compositions::{SlotIntention, capture_current_composition};
use geppio_core::workbench::model::evaluate_placement;
use geppio_core::workbench::portable::parse_portable_text;
use geppio_core::workbench::portable_compositions::{
    export_portable_composition, import_portable_composition, portable_dependencies,
};
use geppio_core::workbench::registry::{Registry, WidgetType, missing_notice};
use geppio_core::workbench::widgets::Held;
use geppio_core::workbench::{
    ApplyMode, EditSession, HOME, MemoryStore, PointerFrame, SessionError, SessionSurfaces,
    UserBar, product, samples, serialize_workbench,
};
use geppio_i18n::Msg;

use crate::common::json::{self, Json};
use crate::common::model::{plugin_widget, test_surfaces, test_types};
use crate::common::{array, get};
use crate::invariants::session::wide;

mod room;

const TERMINAL: &str = product::TYPES[2];
const LEAST: Size = Size::new(180.0, 105.0);

/// A plugin's widget that can be anywhere.
fn notes() -> WidgetType {
    plugin_widget("notes", Size::new(200.0, 120.0), &Region::ALL)
}

/// GeppIO's types and these.
fn with<'a>(plugins: impl IntoIterator<Item = &'a WidgetType>) -> Registry {
    Registry::with_plugins(product::types(), plugins.into_iter().cloned())
}

fn open(registry: &Registry, raw: &str) -> EditSession {
    EditSession::open(product::widgets_of(registry.clone()), Some(raw))
}

/// A new profile, in Edit.
fn fresh(registry: &Registry) -> EditSession {
    let mut session = EditSession::open(product::widgets_of(registry.clone()), None);
    session.begin(&wide()).expect("Edit opens");
    session
}

/// Ends Edit and gives what is stored.
fn conclude(session: &mut EditSession) -> String {
    let mut store = MemoryStore {
        raw: session.stored().map(str::to_owned),
    };
    session
        .conclude(&wide(), &mut store)
        .expect("the draft is saved");
    store.raw.expect("stored")
}

/// A stored layout with one widget of each type, each in its region.
fn stored(registry: &Registry, widgets: &[(&str, Region)]) -> String {
    let mut session = fresh(registry);
    for (type_id, region) in widgets {
        session
            .add_widget(type_id, *region, None, &wide())
            .expect("the widget fits");
    }
    conclude(&mut session)
}

/// Opens a layout that has to be readable.
fn kept(registry: &Registry, raw: &str) -> EditSession {
    let session = open(registry, raw);
    assert!(!session.recovery(), "{raw}");
    session
}

/// The one view of the type `type_id`.
fn view_of(session: &EditSession, type_id: &str) -> String {
    let mut views = session.draft().organization.views.iter();
    let own = views.find(|v| v.type_id == type_id);
    own.expect("a view of the type").id.clone()
}

fn size_of(session: &EditSession, type_id: &str) -> Size {
    let id = view_of(session, type_id);
    session.draft().placement(&id).expect("placed").size()
}

/// The stored document `raw` after `change`.
fn changed(raw: &str, change: impl FnOnce(&mut Json)) -> String {
    let mut document = json::parse(raw).expect("a stored document");
    change(&mut document);
    document.to_string()
}

/// The placement of a view in the stored document.
fn placement<'a>(document: &'a mut Json, view: &str) -> &'a mut Json {
    let placements = document["layout"]["placements"]
        .as_array_mut()
        .expect("placements");
    let own = placements.iter_mut().find(|p| p["id"] == view);
    own.expect("placed")
}

/// Makes the widget of `view` as wide and as high as this, as the person does by its corner.
fn resize(session: &mut EditSession, view: &str, to: Size) -> Result<(), SessionError> {
    let now = session.view(&wide()).0;
    let now = now.placement(view).expect("placed").size();
    let gesture = Gesture::Resize(Direction::Se);
    session.pickup(view, gesture, &wide())?;
    let frame = PointerFrame {
        dx: to.width - now.width,
        dy: to.height - now.height,
        over_origin: false,
    };
    let _ = session.preview(frame, &wide());
    session.commit_gesture()
}

#[test]
fn a_missing_contributor_keeps_the_layout_readable() {
    let notes = notes();
    for region in Region::ALL {
        let raw = stored(&with([&notes]), &[(&notes.id, region)]);
        assert!(raw.contains(&notes.id));
        let session = kept(&with([]), &raw);
        let view = view_of(&session, &notes.id);
        let (shown, feasible) = session.view(&wide());
        assert!(*feasible.get(region), "{region:?}");
        assert_eq!(shown.placement(&view).map(|p| p.region), Some(region));
        // Its bytes are the same, so nothing has to be saved.
        let written = serialize_workbench(session.draft(), session.registry());
        assert_eq!(written.as_deref(), Ok(raw.as_str()));
        assert!(!session.normalization_pending());
        assert!(session.registry().contributed(&notes.id).is_none());
    }
}

/// The contributors are known before a document is opened: with none, a terminal that is too small
/// would be taken for the widget of somebody who is away.
#[test]
fn a_document_is_judged_by_the_types_that_geppio_has() {
    let raw = stored(&with([]), &[(TERMINAL, Region::Main)]);
    let view = view_of(&kept(&with([]), &raw), TERMINAL);
    let small = changed(&raw, |document| {
        let own = placement(document, &view);
        own["width"] = 200.0.into();
        own["preferred"]["width"] = 200.0.into();
    });
    assert!(open(&with([]), &small).recovery());
    assert!(
        !open(&Registry::default(), &small).recovery(),
        "without GeppIO's types it is the widget of nobody"
    );
}

#[test]
fn removing_a_contributor_leaves_a_missing_widget() {
    let notes = notes();
    let raw = stored(&with([&notes]), &[(&notes.id, Region::Main)]);
    let mut session = kept(&with([&notes]), &raw);
    let before = session.draft().clone();
    assert_eq!(session.set_registry(&with([])), Ok(()));
    assert_eq!(session.draft(), &before);
    let held = session.registry().get(&notes.id).expect("held");
    assert_eq!(held.title, Msg::WidgetsUnavailable.into());
    // It comes back as it was, with what it declares now.
    let larger = plugin_widget("notes", Size::new(900.0, 700.0), &[Region::Sidebar]);
    assert_eq!(session.set_registry(&with([&larger])), Ok(()));
    assert_eq!(session.draft(), &before);
    assert_eq!(session.registry().contributed(&notes.id), Some(&larger));
    assert_eq!(session.view(&wide()).0.placements, before.placements);
}

#[test]
fn a_missing_widget_can_be_moved_resized_and_removed() {
    let notes = notes();
    let both = [(notes.id.as_str(), Region::Main), (TERMINAL, Region::Main)];
    let raw = stored(&with([&notes]), &both);
    let mut session = kept(&with([]), &raw);
    session.begin(&wide()).expect("Edit opens");
    let view = view_of(&session, &notes.id);
    // Smaller, down to the least size of what is not GeppIO's own.
    resize(&mut session, &view, Size::new(190.0, 130.0)).expect("it fits");
    assert_eq!(size_of(&session, &notes.id), Size::new(190.0, 130.0));
    let _ = resize(&mut session, &view, Size::new(20.0, 20.0));
    let least = size_of(&session, &notes.id);
    assert!(least.width >= LEAST.width && least.height >= LEAST.height);
    // Moved inside its region, and not to one where no document has it.
    let from = session.draft().placement(&view).expect("placed").bounds();
    session
        .pickup(&view, Gesture::Move, &wide())
        .expect("a move begins");
    let frame = PointerFrame {
        dx: 300.0,
        dy: 40.0,
        over_origin: false,
    };
    session.preview(frame, &wide()).expect("a free place");
    session.commit_gesture().expect("moved");
    assert_ne!(
        session.draft().placement(&view).expect("placed").bounds(),
        from
    );
    let elsewhere = session.transfer_view(&view, Region::Bottom, None, &wide());
    assert_eq!(elsewhere, Err(SessionError::Rejected));
    // Nobody can add one more, and its removal takes its view along.
    let added = session.add_widget(&notes.id, Region::Sidebar, None, &wide());
    assert_eq!(added, Err(SessionError::Rejected));
    session.remove_view(&view).expect("removed");
    // Not even where it was: undo still holds the widget there.
    let again = session.add_widget(&notes.id, Region::Main, None, &wide());
    assert_eq!(again, Err(SessionError::Rejected));
    let named = |session: &EditSession| {
        let mut views = session.draft().organization.views.iter();
        views.any(|v| v.type_id == notes.id)
    };
    assert!(!named(&session));
    assert!(session.undo() && named(&session));
    assert!(session.draft().placement(&view).is_some());
    assert!(session.redo() && !named(&session));
    assert!(!conclude(&mut session).contains("plugin:"));
}

#[test]
fn a_draft_undo_redo_and_cancel_keep_what_nobody_contributes_now() {
    let notes = notes();
    let registry = with([&notes]);
    let placed = |session: &EditSession| {
        let org = &session.draft().organization;
        let view = org.views.iter().find(|v| v.type_id == notes.id);
        view.is_some_and(|v| session.draft().placement(&v.id).is_some())
    };
    // One that is not saved yet stays when its plugin leaves.
    let mut session = fresh(&registry);
    session
        .add_widget(&notes.id, Region::Bottom, None, &wide())
        .expect("it fits");
    assert_eq!(session.set_registry(&with([])), Ok(()));
    assert!(placed(&session));
    kept(&with([]), &conclude(&mut session));
    // Redo gives back a widget that was undone while its plugin was here.
    let mut session = fresh(&registry);
    session
        .add_widget(&notes.id, Region::Bottom, None, &wide())
        .expect("it fits");
    assert!(session.undo() && !placed(&session));
    assert_eq!(session.set_registry(&with([])), Ok(()));
    assert!(session.redo() && placed(&session));
    let raw = conclude(&mut session);
    // Cancel gives back one that was removed before its plugin left.
    let mut session = kept(&registry, &raw);
    let saved = session.draft().clone();
    session.begin(&wide()).expect("Edit opens");
    let view = view_of(&session, &notes.id);
    session.remove_view(&view).expect("removed");
    assert_eq!(session.set_registry(&with([])), Ok(()));
    session.cancel();
    assert_eq!(session.draft(), &saved);
    // And one that was changed while it was away, after it came back.
    session.begin(&wide()).expect("Edit opens");
    session.remove_view(&view).expect("removed");
    let larger = plugin_widget("notes", Size::new(900.0, 700.0), &[Region::Main]);
    assert_eq!(session.set_registry(&with([&larger])), Ok(()));
    session.cancel();
    assert_eq!(session.draft(), &saved);
    assert!(!open(&with([]), &raw).recovery());
}

#[test]
fn a_change_of_contributors_waits_for_the_end_of_an_act() {
    let notes = notes();
    let registry = with([&notes]);
    let widgets = [
        (notes.id.as_str(), Region::Main),
        (product::TYPES[0], Region::Main),
    ];
    let raw = stored(&registry, &widgets);
    let opened = || {
        let mut session = kept(&registry, &raw);
        session.begin(&wide()).expect("Edit opens");
        session
    };
    let refused = |session: &mut EditSession| {
        let before = session.registry().clone();
        let change = session.set_registry(&with([]));
        assert_eq!(change, Err(SessionError::GestureActive));
        assert_eq!(session.registry(), &before);
    };
    // A widget held by the pointer.
    let mut session = opened();
    let view = view_of(&session, &notes.id);
    session
        .pickup(&view, Gesture::Move, &wide())
        .expect("a move begins");
    refused(&mut session);
    session.cancel_gesture().expect("the move ends");
    assert_eq!(session.set_registry(&with([])), Ok(()));
    // A tile of the catalog.
    let mut session = opened();
    session.begin_catalog_drag();
    refused(&mut session);
    session.finish_catalog_drag(false);
    assert_eq!(session.set_registry(&with([])), Ok(()));
    // The divider of two widgets, in Edit and out of it.
    for editing in [true, false] {
        let mut session = if editing {
            opened()
        } else {
            kept(&registry, &raw)
        };
        assert!(session.begin_pair());
        refused(&mut session);
        let intent = ResizePair {
            first: view_of(&session, &notes.id),
            second: view_of(&session, product::TYPES[0]),
            axis: geppio_core::layout::Axis::X,
            delta: 0.0,
        };
        let mut store = MemoryStore {
            raw: Some(raw.clone()),
        };
        let _ = session.end_pair(true, &intent, &mut store);
        assert_eq!(session.set_registry(&with([])), Ok(()));
    }
}

/// What a plugin declares now counts for a new place and for a resize; a widget that stays as it
/// is keeps its size and its region.
#[test]
fn a_raised_smallest_size_counts_from_then_on() {
    let small = plugin_widget("notes", LEAST, &Region::ALL);
    let id = small.id.as_str();
    let raw = stored(&with([&small]), &[(id, Region::Main)]);
    let mut session = kept(&with([&small]), &raw);
    session.begin(&wide()).expect("Edit opens");
    let view = view_of(&session, id);
    resize(&mut session, &view, Size::new(250.0, 150.0)).expect("it fits");
    let raw = conclude(&mut session);
    // The plugin asks for more, and not in Main any more.
    let larger = plugin_widget("notes", Size::new(240.0, 200.0), &[Region::Sidebar]);
    let registry = with([&larger]);
    let mut session = kept(&registry, &raw);
    assert_eq!(size_of(&session, id), Size::new(250.0, 150.0));
    session.begin(&wide()).expect("Edit opens");
    // Lower than what it declares and than it is: neither.
    let _ = resize(&mut session, &view, Size::new(180.0, 110.0));
    let now = size_of(&session, id);
    assert_eq!(now, Size::new(240.0, 150.0));
    // It cannot go where it is not declared any more, once it has left.
    session
        .transfer_view(&view, Region::Sidebar, None, &wide())
        .expect("the Sidebar takes it");
    assert_eq!(size_of(&session, id).height, 200.0);
    let back = session.transfer_view(&view, Region::Main, None, &wide());
    assert_eq!(back, Err(SessionError::Rejected));
    let raw = conclude(&mut session);
    for contributed in [with([]), with([&small]), registry] {
        kept(&contributed, &raw);
    }
}

#[test]
fn a_type_of_a_later_geppio_gets_no_smaller_than_it_is_stored() {
    let mut later = plugin_widget("later", Size::new(300.0, 250.0), &Region::ALL);
    later.id = "host:later".to_owned();
    let types = || product::types().into_iter().chain([later.clone()]);
    let raw = stored(&Registry::new(types()), &[(&later.id, Region::Main)]);
    let mut session = kept(&with([]), &raw);
    session.begin(&wide()).expect("Edit opens");
    let (view, was) = (view_of(&session, &later.id), size_of(&session, &later.id));
    let _ = resize(&mut session, &view, Size::new(200.0, 110.0));
    let now = size_of(&session, &later.id);
    assert!(now.width >= was.width && now.height >= was.height);
    resize(&mut session, &view, Size::new(700.0, 500.0)).expect("it grows");
    let raw = conclude(&mut session);
    kept(&Registry::new(types()), &raw);
}

/// The bar that `session` has under this id.
fn bar(session: &EditSession, id: &str) -> UserBar {
    let mut bars = session.draft().organization.bars.iter();
    bars.find(|b| b.id == id).expect("a bar").clone()
}

#[test]
fn a_bar_with_a_missing_widget_can_be_renamed() {
    let notes = notes();
    let raw = stored(&with([&notes]), &[(&notes.id, Region::Sidebar)]);
    for editing in [true, false] {
        let mut session = kept(&with([]), &raw);
        if editing {
            session.begin(&wide()).expect("Edit opens");
        }
        let mut store = MemoryStore {
            raw: Some(raw.clone()),
        };
        let mut home = bar(&session, HOME);
        assert_eq!(home.members, [notes.id.as_str()]);
        home.icon = "folder".into();
        home.name = "Notas".into();
        home.user_named = true;
        session
            .save_bar(&home, &wide(), &mut store)
            .expect("the bar is saved");
        assert_eq!(bar(&session, HOME).name, "Notas");
        assert_eq!(bar(&session, HOME).members, [notes.id.as_str()]);
        // Another bar cannot get it.
        let other = UserBar {
            id: "bar:other".into(),
            members: vec![notes.id.clone()],
            ..home
        };
        let saved = session.save_bar(&other, &wide(), &mut store);
        assert_eq!(saved, Err(SessionError::Rejected));
    }
}

/// A stored layout whose one composition has only the widgets of `types`, all in Main, with none
/// of them in the scene.
fn library(registry: &Registry, types: &[&str]) -> String {
    let mut session = fresh(registry);
    for type_id in types {
        session
            .add_widget(type_id, Region::Main, None, &wide())
            .expect("the widget fits");
    }
    let saved = capture_current_composition(
        session.draft(),
        "composition:1",
        "Mine",
        &[Region::Main],
        false,
        &[],
    );
    let mut store = MemoryStore::default();
    session
        .save_composition(saved, &mut store)
        .expect("the composition is saved");
    for type_id in types {
        let view = view_of(&session, type_id);
        session.remove_view(&view).expect("removed");
    }
    conclude(&mut session)
}

#[test]
fn a_composition_of_missing_widgets_alone_is_kept_and_goes_back_to_the_scene() {
    let notes = notes();
    let raw = library(&with([&notes]), &[&notes.id]);
    let mut session = kept(&with([]), &raw);
    let item = session.composition("composition:1").expect("kept");
    assert_eq!(item.views.len(), 1);
    let scene = &session.draft().organization.views;
    assert!(scene.is_empty(), "no view without a place: {scene:?}");
    session.begin(&wide()).expect("Edit opens");
    session
        .apply_composition(&item, ApplyMode::Widgets, &wide())
        .expect("its widget has a place");
    let view = view_of(&session, &notes.id);
    assert!(session.draft().placement(&view).is_some());
    kept(&with([]), &conclude(&mut session));
}

/// A format chosen twice empties its area and holds the widgets of it aside.
#[test]
fn a_missing_widget_that_a_format_holds_aside_comes_back() {
    let notes = notes();
    let raw = stored(&with([&notes]), &[(&notes.id, Region::Main)]);
    let mut session = kept(&with([]), &raw);
    session.begin(&wide()).expect("Edit opens");
    let view = view_of(&session, &notes.id);
    let format = session.composition("system:focus").expect("GeppIO's own");
    let choose = |session: &mut EditSession| {
        let chosen = session.apply_composition(&format, ApplyMode::Format, &wide());
        chosen.expect("the format has room for one widget");
        session.draft().placement(&view).is_some()
    };
    assert!(choose(&mut session));
    assert!(!choose(&mut session));
    assert_eq!(view_of(&session, &notes.id), view);
    assert_eq!(session.set_registry(&with([])), Ok(()));
    // Saving in the middle of it does not give it up.
    let mut store = MemoryStore { raw: Some(raw) };
    session
        .save(&wide(), &mut store)
        .expect("the draft is saved");
    // Cancel does, for all that the session goes back to.
    let mut cancelled = session.clone();
    cancelled.cancel();
    assert!(cancelled.draft().organization.views.is_empty());
    assert_eq!(cancelled.draft(), cancelled.committed());
    assert_eq!(cancelled.checkpoint(), cancelled.committed());
    assert!(choose(&mut session));
    let raw = conclude(&mut session);
    let mut session = kept(&with([]), &raw);
    session.begin(&wide()).expect("Edit opens");
    // Ending Edit without it does, for the file too.
    assert!(choose(&mut session) && !choose(&mut session));
    assert!(!conclude(&mut session).contains(&notes.id));
    assert_eq!(session.draft(), session.committed());
}

#[test]
fn a_file_for_other_computers_has_no_widget_that_is_not_geppios_own() {
    let notes = notes();
    let registry = with([&notes]);
    let raw = library(&registry, &[&notes.id, TERMINAL]);
    let refused = Msg::CompositionsExportUnavailableWidget;
    // Whether the plugin is here or not.
    for contributed in [registry, with([])] {
        let session = kept(&contributed, &raw);
        let saved = session
            .saved_composition("composition:1")
            .expect("saved")
            .clone();
        let written = export_portable_composition(&saved, session.registry());
        assert_eq!(
            written.err().and_then(|e| e.notice()),
            Some(refused),
            "the name of a plugin's widget leaves this computer"
        );
    }
    // GeppIO's own alone is written, and by nobody's types it is refused too.
    let raw = library(&with([]), &[TERMINAL]);
    let session = kept(&with([]), &raw);
    let saved = session.saved_composition("composition:1").expect("saved");
    assert!(export_portable_composition(saved, session.registry()).is_ok());
    let nobody = export_portable_composition(saved, &Registry::default());
    assert_eq!(nobody.err().and_then(|e| e.notice()), Some(refused));
}

/// The recipe of a composition with the terminal, naming `type_id` in its place.
fn recipe(type_id: &str) -> String {
    let raw = library(&with([]), &[TERMINAL]);
    let session = kept(&with([]), &raw);
    let saved = session.saved_composition("composition:1").expect("saved");
    let recipe = export_portable_composition(saved, session.registry()).expect("written");
    let text = geppio_core::workbench::portable::serialize_portable_layout(&recipe);
    assert!(text.contains(TERMINAL));
    text.replace(TERMINAL, type_id)
}

#[test]
fn an_import_shows_nothing_that_its_file_calls_a_widget() {
    let notes = notes();
    let registry = with([&notes]);
    let source = fresh(&registry);
    for type_id in ["GeppIO-Terminal", "plugin:0:terminal", &notes.id] {
        let recipe = parse_portable_text(&recipe(type_id)).expect("a recipe");
        let item = import_portable_composition(source.draft(), &recipe, "Other", "composition:2")
            .expect("imported");
        let needed = portable_dependencies(source.draft(), source.registry(), &item);
        let [needed] = &needed[..] else {
            panic!("one widget is needed: {needed:?}");
        };
        assert_eq!(needed.label, Msg::WidgetsUnavailable.into(), "{type_id}");
        assert_eq!(
            needed.reason,
            Some(Msg::CompositionsDependencyUnavailable),
            "{type_id}"
        );
        assert!(needed.candidates.is_empty());
    }
}

#[test]
fn a_refused_import_keeps_the_types_as_they_were() {
    let notes = notes();
    let raw = stored(&with([&notes]), &[(&notes.id, Region::Main)]);
    let mut session = EditSession::open(product::widgets_of(with([])), None);
    // This one has the missing widget already, and keeps it.
    let mut having = kept(&with([]), &raw);
    let view = view_of(&having, &notes.id);
    let broken = changed(&raw, |document| {
        placement(document, &view)["width"] = 10.0.into();
    });
    for session in [&mut session, &mut having] {
        let before = session.registry().clone();
        for refused in [&broken, "{not json"] {
            assert!(!session.import_preview(refused));
            assert_eq!(session.registry(), &before);
            assert!(!session.editing());
        }
    }
    assert!(session.import_preview(&raw));
    assert!(session.registry().has(&notes.id));
    assert!(session.draft().placement(&view).is_some());
    // The document that the preview may give way to is still held beside it.
    session.cancel();
    assert!(session.draft().placements.is_empty());
}

/// Views of missing types that no scene has, as the text of a stored document: `count` of them.
fn lost(count: usize) -> Vec<Json> {
    let view = |n: usize| {
        json::parse(&format!(
            r#"{{"id":"host:gone-{n}:view:1","type":"host:gone-{n}"}}"#
        ))
        .expect("a view")
    };
    (0..count).map(view).collect()
}

fn add_views(document: &mut Json, views: Vec<Json>) {
    let own = document["organization"]["views"]
        .as_array_mut()
        .expect("views");
    own.extend(views);
}

#[test]
fn views_that_nobody_can_place_do_not_use_up_the_layout() {
    let raw = stored(&with([]), &[(TERMINAL, Region::Main)]);
    let full = changed(&raw, |document| add_views(document, lost(15)));
    let mut session = kept(&with([]), &full);
    assert_eq!(session.draft().organization.views.len(), 1);
    session.begin(&wide()).expect("Edit opens");
    session
        .add_widget(product::TYPES[1], Region::Sidebar, None, &wide())
        .expect("there is room for a view");
    assert!(!conclude(&mut session).contains("gone"));
    // One more than a document can have is refused as ever.
    let over = changed(&raw, |document| add_views(document, lost(16)));
    assert!(open(&with([]), &over).recovery());
}

#[test]
fn two_ids_that_would_be_drawn_as_one_are_refused() {
    let view = |id: &str, type_id: &str| {
        json::parse(&format!(r#"{{"id":"{id}","type":"{type_id}"}}"#)).expect("a view")
    };
    let raw = stored(&with([]), &[(TERMINAL, Region::Main)]);
    let own = view_of(&kept(&with([]), &raw), TERMINAL);
    let twin = own.replacen("host:terminal", "host.terminal", 1);
    let refused = [
        vec![view(&twin, "host.terminal")],
        vec![view("HOST:TERMINAL:view:9", "HOST:TERMINAL")],
        vec![
            view("host:later:view:1", "host:later"),
            view("host.later:view:2", "host.later"),
        ],
        vec![
            view("host:later:view:a.b", "host:later"),
            view("host:later:view:a-b", "host:later"),
        ],
    ];
    for views in refused {
        let text = changed(&raw, |document| add_views(document, views.clone()));
        assert!(open(&with([]), &text).recovery(), "{views:?}");
    }
    let apart = vec![
        view("host:later:view:1", "host:later"),
        view("host:later:view:2", "host:later"),
        view("host:latest:view:1", "host:latest"),
    ];
    kept(
        &with([]),
        &changed(&raw, |document| add_views(document, apart)),
    );
    // Two views of GeppIO's own type were never refused for it.
    let odd = [
        format!("{TERMINAL}:view:a.b"),
        format!("{TERMINAL}:view:a-b"),
    ];
    let odd = odd.iter().map(|id| view(id, TERMINAL)).collect();
    kept(
        &with([]),
        &changed(&raw, |document| add_views(document, odd)),
    );
}

/// Why the document is not read.
fn refusal(registry: &Registry, raw: &str) -> String {
    let read = read_workbench(raw, registry, Held::default());
    let error = read.expect_err("the document is refused");
    assert!(open(registry, raw).recovery());
    error.message().to_owned()
}

/// What a missing type cannot have: reading it would need to know what the type allows.
#[test]
fn a_missing_type_with_more_than_a_place_goes_to_recovery() {
    let nobody = with([]);
    let tested = Registry::new(product::types().into_iter().chain(test_types()));
    // Two types that can be tabs of one frame and be shown as panels.
    let mut tabs = tested.types().iter().filter(|t| t.tab_host);
    let (first, second) = (tabs.next().expect("a type"), tabs.next().expect("a type"));
    let raw = stored(&tested, &[(&first.id, Region::Main)]);
    kept(&nobody, &raw);
    let view = view_of(&kept(&tested, &raw), &first.id);
    let docked = changed(&raw, |document| {
        let entry = format!(
            r#"{{"view":"{view}","presentation":"docked","open":true,"anchor":"left",
                "preferred":{{"width":320,"height":320}},"position":{{"x":0,"y":0}}}}"#
        );
        document["organization"]["presentations"] =
            vec![json::parse(&entry).expect("a panel")].into();
    });
    kept(&tested, &docked);
    assert_eq!(
        refusal(&nobody, &docked),
        "Invalid presentation association or geometry"
    );
    let grouped = changed(&raw, |document| {
        let other = format!("{}:view:other", second.id);
        let member = format!(r#"{{"id":"{other}","type":"{}"}}"#, second.id);
        add_views(document, vec![json::parse(&member).expect("a view")]);
        let group = format!(
            r#"{{"id":"group:01234567-89ab-4def-8123-456789abcdef","frame":"{view}",
                "members":["{view}","{other}"],"active":"{other}"}}"#
        );
        document["organization"]["groups"] = vec![json::parse(&group).expect("a group")].into();
    });
    kept(&tested, &grouped);
    assert_eq!(refusal(&nobody, &grouped), "Invalid tab membership");
    // Smaller than what is seen and reached.
    let notes = notes();
    let raw = stored(&with([&notes]), &[(&notes.id, Region::Main)]);
    let view = view_of(&kept(&nobody, &raw), &notes.id);
    for (side, size) in [("width", 179.0), ("height", 104.0)] {
        let small = changed(&raw, |document| {
            let own = placement(document, &view);
            own[side] = size.into();
            own["preferred"][side] = size.into();
        });
        assert_eq!(refusal(&nobody, &small), "Invalid widget constraints");
    }
    // Twice in one scene, one beside the other.
    let twice = changed(&raw, |document| {
        let own = placement(document, &view);
        for (side, size) in [("x", 0.0), ("y", 0.0), ("width", 200.0), ("height", 200.0)] {
            own[side] = size.into();
        }
        let id = format!("{}:view:second", notes.id);
        let mut second = own.clone();
        second["id"] = id.clone().into();
        second["x"] = 300.0.into();
        let view = format!(r#"{{"id":"{id}","type":"{}"}}"#, notes.id);
        add_views(document, vec![json::parse(&view).expect("a view")]);
        let placements = document["layout"]["placements"].as_array_mut();
        placements.expect("placements").push(second);
    });
    assert_eq!(refusal(&nobody, &twice), "Occupied widget presence");
}

/// Sixteen widgets of missing types, with ids of 160 bytes, as large as a widget can be.
#[test]
fn the_longest_names_and_the_largest_sizes_open_without_their_contributor() {
    let type_id = |n: usize| format!("plugin:{n:02}:{}", "x".repeat(110));
    let view_id = |n: usize| format!("{}:view:{}", type_id(n), "y".repeat(34));
    assert_eq!(view_id(0).len(), 160);
    let notes = notes();
    let raw = stored(&with([&notes]), &[(&notes.id, Region::Main)]);
    let largest = changed(&raw, |document| {
        let mut one = document["layout"]["placements"][0].clone();
        for side in ["width", "height"] {
            one[side] = 4096.0.into();
            one["preferred"][side] = 4096.0.into();
        }
        document["layout"]["reference"]["main"]["height"] = 4096.0.into();
        let views = (0..16).map(|n| {
            let view = format!(r#"{{"id":"{}","type":"{}"}}"#, view_id(n), type_id(n));
            json::parse(&view).expect("a view")
        });
        document["organization"]["views"] = views.collect::<Vec<_>>().into();
        let placements = (0..16).map(|n| {
            let mut own = one.clone();
            own["id"] = view_id(n).into();
            own["x"] = (n as f64 * 4106.0).into();
            own["y"] = 0.0.into();
            own
        });
        document["layout"]["placements"] = placements.collect::<Vec<_>>().into();
    });
    let session = kept(&with([]), &largest);
    assert_eq!(session.draft().placements.len(), 16);
    let (shown, _) = session.view(&wide());
    assert_eq!(shown.placements.len(), 16);
    let written = serialize_workbench(session.draft(), session.registry());
    kept(&with([]), &written.expect("it can be saved"));
}

/// The most types that one file can name, each in a composition of the library.
#[test]
fn a_full_file_of_missing_types_opens() {
    let notes = notes();
    let raw = library(&with([&notes]), &[&notes.id]);
    let mut types = 0;
    let full = changed(&raw, |document| {
        let library = &mut document["organization"]["compositions"];
        let mut one = library[0].clone();
        one["saved"]["placements"] = Json::Array(Vec::new());
        let compositions = (0..70).map(|c| {
            let mut own = one.clone();
            own["id"] = format!("composition:{c}").into();
            let views = (0..16).map(|_| {
                types += 1;
                let text = format!(r#"{{"id":"h{types}:view:","type":"h{types}"}}"#);
                json::parse(&text).expect("a view")
            });
            own["saved"]["views"] = views.collect::<Vec<_>>().into();
            own
        });
        let compositions: Vec<Json> = compositions.collect();
        *library = compositions.into();
    });
    assert!(full.len() <= geppio_fs_limit(), "{} bytes", full.len());
    let session = kept(&with([]), &full);
    assert_eq!(types, 1_120);
    let known = (1..=types).filter(|n| session.registry().has(&format!("h{n}")));
    assert_eq!(known.count(), types);
    let written = serialize_workbench(session.draft(), session.registry());
    let written = json::parse(&written.expect("written")).expect("a document");
    let library = array(get(&written, "organization"), "compositions");
    assert_eq!(library.len(), 70);
}

/// The size limit of the stored document.
fn geppio_fs_limit() -> usize {
    geppio_core::workbench::FORMAT.max_bytes
}

#[test]
fn the_slots_and_the_catalog_take_only_what_somebody_contributes() {
    let notes = notes();
    let raw = stored(&with([&notes]), &[(&notes.id, Region::Main)]);
    let session = kept(&with([]), &raw);
    let surface: Surface = wide().surface(Region::Sidebar);
    let intention = SlotIntention::Catalog(notes.id.clone());
    assert!(!session.slot_accepts("main:0", &intention, &wide()));
    let registry = session.registry();
    assert!(registry.types().iter().all(|t| t.id != notes.id));
    let judged = evaluate_placement(
        session.draft(),
        registry,
        &notes.id,
        surface.region,
        geppio_core::workbench::model::Operation::Catalog,
        &[],
    );
    assert!(judged.is_err());
    assert_eq!(missing_notice(&notes.id), Msg::WidgetsPluginNotInstalled);
}

/// The samples' types are GeppIO's own too: their documents read as ever.
#[test]
fn a_document_without_missing_types_reads_as_it_did() {
    let registry = samples::registry();
    let session = EditSession::open(samples::widgets(), None);
    let raw = serialize_workbench(session.draft(), &registry).expect("written");
    let (read, held) = read_workbench(&raw, &registry, Held::default()).expect("read");
    let parsed = geppio_core::workbench::parse_workbench(&raw, &registry);
    assert_eq!(Ok(read), parsed);
    assert_eq!(held, registry);
    let surfaces: SessionSurfaces = test_surfaces();
    assert_eq!(
        session.view(&surfaces),
        geppio_core::workbench::project_view(session.draft(), &held, &surfaces)
    );
}
