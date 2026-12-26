//! A layout has room for so many widgets: one whose type nobody contributes takes none where the
//! person cannot see it, and asks a region for no more than it needs.

use geppio_core::workbench::{delete_bar, update_bar};

use super::*;

/// One of GeppIO's own types that only a later version has.
fn later() -> WidgetType {
    let mut later = plugin_widget("later", Size::new(230.0, 120.0), &Region::ALL);
    later.id = "host:later".to_owned();
    later
}

/// The types of the version that has this one too.
fn with_later() -> Registry {
    Registry::new(product::types().into_iter().chain([later()]))
}

/// Whether the draft has a view of the type `type_id`, or a widget of it.
fn has(session: &EditSession, type_id: &str) -> bool {
    let draft = session.draft();
    let mut views = draft.organization.views.iter();
    let named = views.any(|v| v.type_id == type_id);
    let mut placed = draft.placements.iter();
    // Every widget has a view, so the two go together.
    assert!(placed.all(|p| draft.type_of(&p.id).is_some()));
    named
}

fn holding(raw: &str) -> MemoryStore {
    MemoryStore {
        raw: Some(raw.to_owned()),
    }
}

/// A bar with these widgets.
fn other(members: &[&str]) -> UserBar {
    UserBar {
        id: "bar:other".into(),
        name: "Other".into(),
        user_named: true,
        icon: "folder".into(),
        archived: false,
        members: members.iter().map(|m| (*m).to_owned()).collect(),
        positions: Default::default(),
    }
}

/// A layout that a later GeppIO saved, whose bar `bar:other` is archived and has its widget and one
/// of GeppIO's own.
fn with_an_archived_bar(own: &str) -> String {
    let mut session = fresh(&with_later());
    let two = other(&[&later().id, own]);
    let mut store = MemoryStore::default();
    session
        .save_bar(&two, &wide(), &mut store)
        .expect("the Sidebar has room for the two");
    let archived = UserBar {
        archived: true,
        ..bar(&session, &two.id)
    };
    let next = update_bar(session.draft(), &archived).expect("it can be archived");
    session
        .commit_organization(next, &mut store)
        .expect("it is archived");
    conclude(&mut session)
}

/// How many widgets and views of the type `type_id` the stored layout `raw` has.
fn stored_of(raw: &str, type_id: &str) -> (usize, usize) {
    let mut document = json::parse(raw).expect("a stored document");
    let views = document["organization"]["views"].as_array_mut();
    let views = views.expect("views").iter();
    let own: Vec<Json> = views
        .filter(|v| v["type"] == *type_id)
        .map(|v| v["id"].clone())
        .collect();
    let placements = document["layout"]["placements"].as_array_mut();
    let placements = placements.expect("placements").iter();
    let placed = placements.filter(|p| own.contains(&p["id"])).count();
    (placed, own.len())
}

#[test]
fn a_file_is_saved_without_what_nobody_can_see() {
    let (later, own) = (later().id, product::TYPES[1]);
    let raw = with_an_archived_bar(own);
    assert_eq!(stored_of(&raw, &later), (1, 1));
    let mut session = kept(&with([]), &raw);
    let mut store = holding(&raw);
    // An archived bar can be restored, so its widget is saved again as it is.
    let home = UserBar {
        name: "Notas".into(),
        user_named: true,
        ..bar(&session, HOME)
    };
    session
        .save_bar(&home, &wide(), &mut store)
        .expect("the bar is saved");
    let raw = store.raw.clone().expect("stored");
    assert_eq!(stored_of(&raw, &later), (1, 1));
    // With the bar goes the widget, in the same save, and GeppIO's own keeps its place.
    let next = delete_bar(session.draft(), "bar:other").expect("an archived bar");
    session
        .commit_organization(next, &mut store)
        .expect("it is deleted");
    let raw = store.raw.clone().expect("stored");
    assert_eq!(stored_of(&raw, &later), (0, 0));
    assert_eq!(stored_of(&raw, own), (1, 1));
    // So the next change outside Edit is not refused.
    session
        .save_bar(&home, &wide(), &mut store)
        .expect("the bar is saved");
}

#[test]
fn a_deleted_bar_takes_along_its_widget_that_nobody_contributes() {
    let (later, own) = (later().id, product::TYPES[1]);
    let raw = with_an_archived_bar(own);
    for editing in [true, false] {
        let mut session = kept(&with([]), &raw);
        let mut store = holding(&raw);
        assert!(has(&session, &later), "the bar can be restored with it");
        if editing {
            session.begin(&wide()).expect("Edit opens");
        }
        let next = delete_bar(session.draft(), "bar:other").expect("an archived bar");
        session
            .commit_organization(next, &mut store)
            .expect("it is deleted");
        assert!(!has(&session, &later));
        // One of GeppIO's own goes back where it was, in whatever bar it is put next.
        assert!(has(&session, own) && session.draft().placements.len() == 1);
        if editing {
            assert!(session.undo() && has(&session, &later));
            assert!(session.redo() && !has(&session, &later));
            session
                .conclude(&wide(), &mut store)
                .expect("the draft is saved");
        }
        assert_eq!(session.draft(), session.committed());
    }
}

/// Only GeppIO's own keep a place that no bar shows, whether the plugin is here or not.
#[test]
fn a_plugins_widget_leaves_with_its_last_bar() {
    let notes = notes();
    let raw = stored(&with([&notes]), &[(&notes.id, Region::Sidebar)]);
    let raw = changed(&raw, |document| {
        let placement = &mut document["layout"]["placements"][0];
        placement["height"] = json::parse("410").expect("a number");
        placement["preferred"]["height"] = json::parse("410").expect("a number");
    });
    for (editing, here) in [(true, true), (true, false), (false, true), (false, false)] {
        let registry = if here { with([&notes]) } else { with([]) };
        let mut session = kept(&registry, &raw);
        assert_eq!(size_of(&session, &notes.id).height, 410.0);
        let mut store = holding(&raw);
        if editing {
            session.begin(&wide()).expect("Edit opens");
        }
        let home = bar(&session, HOME);
        let without = UserBar {
            members: Vec::new(),
            ..home.clone()
        };
        session
            .save_bar(&without, &wide(), &mut store)
            .expect("the bar is saved");
        assert!(!has(&session, &notes.id));
        if editing {
            assert!(session.undo() && size_of(&session, &notes.id).height == 410.0);
            assert_eq!(bar(&session, HOME).members, home.members);
            assert!(session.redo() && !has(&session, &notes.id));
        } else {
            assert_eq!(session.draft(), session.committed());
            let raw = store.raw.clone().expect("stored");
            assert_eq!(stored_of(&raw, &notes.id), (0, 0));
        }
        // With its plugin here it is put in as any other, at the size of its type.
        assert_eq!(session.set_registry(&with([&notes])), Ok(()));
        session
            .save_bar(&home, &wide(), &mut store)
            .expect("the bar is saved");
        let height = size_of(&session, &notes.id).height;
        assert_eq!(height, notes.constraint.default.height);
    }
}

/// More widgets than a layout can have, one after another.
#[test]
fn a_removed_widget_of_a_plugin_makes_room_for_another() {
    let widget = |n: usize| plugin_widget(&format!("notes-{n}"), LEAST, &Region::ALL);
    let every: Vec<WidgetType> = (0..20).map(widget).collect();
    let mut session = fresh(&with(&every));
    let views = session.draft().organization.views.clone();
    for one in &every {
        session
            .add_widget(&one.id, Region::Main, None, &wide())
            .expect("there is room for a view");
        let view = view_of(&session, &one.id);
        session.remove_view(&view).expect("removed");
    }
    assert_eq!(session.draft().organization.views, views);
}

/// A plugin's widget whose sizes are all the least.
fn small(n: usize) -> WidgetType {
    let mut small = plugin_widget(&format!("small-{n}"), LEAST, &Region::ALL);
    small.constraint.default = LEAST;
    small
}

/// The 16 are counted without the widgets that the composition takes the place of.
#[test]
fn a_composition_has_the_room_of_what_it_replaces() {
    let every: Vec<WidgetType> = (0..19).map(small).collect();
    let registry = with(&every);
    let ids: Vec<&str> = every.iter().map(|one| one.id.as_str()).collect();
    let raw = library(&registry, &ids[..9]);
    for registry in [registry, with([])] {
        let mut session = kept(&with(&every), &raw);
        session.begin(&wide()).expect("Edit opens");
        for (n, id) in ids[9..].iter().enumerate() {
            let region = if n == 0 { Region::Bottom } else { Region::Main };
            session
                .add_widget(id, region, None, &wide())
                .expect("the widget fits");
        }
        assert_eq!(session.set_registry(&registry), Ok(()));
        let item = session.composition("composition:1").expect("kept");
        // The second time it takes its own place, and keeps its views.
        for _ in 0..2 {
            session
                .apply_composition(&item, ApplyMode::Widgets, &wide())
                .expect("there is room for its nine");
            assert_eq!(session.draft().placements.len(), 10);
            assert_eq!(session.draft().organization.views.len(), 10);
            assert!(has(&session, ids[0]) && has(&session, ids[9]) && !has(&session, ids[10]));
        }
        kept(&with([]), &conclude(&mut session));
    }
}

/// Nothing goes with it, so an edit that is undone is none, whoever left in the middle of it.
#[test]
fn a_contributor_that_leaves_is_no_change_of_the_persons() {
    let notes = notes();
    let raw = stored(&with([&notes]), &[(&notes.id, Region::Sidebar)]);
    for changed in [false, true] {
        let mut session = kept(&with([&notes]), &raw);
        session.begin(&wide()).expect("Edit opens");
        if changed {
            let without = UserBar {
                members: Vec::new(),
                ..bar(&session, HOME)
            };
            session
                .save_bar(&without, &wide(), &mut holding(&raw))
                .expect("the draft has the bar");
            session
                .add_widget(TERMINAL, Region::Main, None, &wide())
                .expect("the widget fits");
        }
        assert_eq!(session.has_pending(), changed);
        let before = (session.draft().clone(), session.committed().clone());
        assert_eq!(session.set_registry(&with([])), Ok(()));
        let after = (session.draft().clone(), session.committed().clone());
        assert_eq!(after, before);
        assert_eq!(session.has_pending(), changed);
        while session.undo() {}
        assert!(!session.has_pending() && has(&session, &notes.id));
    }
}

/// The width of the Sidebar and the height of the Bottom are not those of the widget there.
#[test]
fn a_region_can_be_made_smaller_with_a_type_of_a_later_geppio_in_it() {
    let later = later().id;
    for region in [Region::Sidebar, Region::Bottom] {
        let raw = stored(&with_later(), &[(&later, region)]);
        let mut less = wide();
        let size = less.sizes.get_mut(region);
        *size = match region {
            Region::Sidebar => Size::new(LEAST.width, size.height),
            _ => Size::new(size.width, LEAST.height),
        };
        let mut session = kept(&with([]), &raw);
        let mut store = holding(&raw);
        let named = UserBar {
            name: "Notas".into(),
            user_named: true,
            ..bar(&session, HOME)
        };
        session
            .save_bar(&named, &less, &mut store)
            .expect("the bar is saved");
        session.begin(&less).expect("Edit opens");
        session
            .conclude(&less, &mut store)
            .expect("the draft is saved");
        assert!(has(&session, &later), "{region:?}");
    }
}
