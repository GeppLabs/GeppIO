use super::*;
use crate::layout::{Bounds, Placement};
use crate::workbench::model::{View, initial_workbench};
use crate::workbench::product;
use crate::workbench::widgets::{Held, derive};

const NAME: &str = "plugin:0123456789abcdef0123456789abcdef:notes";

/// A widget type as a plugin may declare it.
fn plugin(id: &str, min: Size, default: Size, regions: &[Region]) -> WidgetType {
    WidgetType {
        id: id.to_owned(),
        title: TextArg::Plain("Notes".to_owned()),
        category: Msg::CatalogCategoryPlugins,
        description: TextArg::Plain("Notes of the plugin".to_owned()),
        appearance: Appearance::Card,
        presence: Presence::SingleView,
        constraint: Constraint {
            min,
            default,
            max: Size::new(MAX_SIZE, MAX_SIZE),
            resize_x: true,
            resize_y: true,
            region_min: PerRegion::default(),
            regions: regions.to_vec(),
        },
        fixture: None,
        presentations: None,
        preserve_normal_geometry: false,
        maximize: false,
        tab_host: false,
        tab_member: false,
    }
}

fn notes(min: Size, regions: &[Region]) -> WidgetType {
    plugin(NAME, min, Size::new(400.0, 300.0), regions)
}

/// What is held for a document that has a widget of each `(type, region, size)`.
fn having(widgets: &[(&str, Region, Size)]) -> Held {
    let mut document = initial_workbench();
    for (type_id, region, size) in widgets {
        let id = format!("{type_id}:view:{}", document.placements.len());
        document.organization.views.push(View::new(&*id, type_id));
        let bounds = Bounds::new(0.0, 0.0, size.width, size.height);
        document
            .placements
            .push(Placement::new(&id, *region, bounds));
    }
    let mut held = Held::default();
    held.snapshot(&document);
    held
}

fn ids(registry: &Registry) -> Vec<&str> {
    registry.types().iter().map(|t| t.id.as_str()).collect()
}

fn least(registry: &Registry, id: &str, region: Region) -> Size {
    let t = registry.get(id).expect("held");
    constraint_in_region(&t.constraint, region).min
}

#[test]
fn the_derived_registry_keeps_registration_order() {
    let size = Size::new(200.0, 150.0);
    let (first, second) = ("plugin:0:zebra", "plugin:0:ant");
    let types = [first, second].map(|id| plugin(id, size, size, &[Region::Main]));
    let contributed = Registry::with_plugins(product::types(), types);
    let order = [&product::TYPES[..], &[first, second]].concat();
    assert_eq!(ids(&contributed), order);
    // The documents have them the other way round, with one that nobody contributes.
    let held = having(&[
        ("host:later", Region::Main, size),
        (second, Region::Main, size),
        (product::TYPES[3], Region::Main, size),
    ]);
    let derived = derive(&contributed, &held);
    assert_eq!(ids(&derived), order);
    assert!(derived.has("host:later") && !contributed.has("host:later"));
}

#[test]
fn a_plugin_never_takes_the_place_of_one_of_geppios_types() {
    let small = Size::new(200.0, 150.0);
    let own = product::TYPES[2];
    let taken = plugin(own, small, small, &Region::ALL);
    let registry = Registry::with_plugins(product::types(), [taken]);
    assert_eq!(registry, product::registry());
    assert_eq!(registry.own(own), registry.contributed(own));
}

#[test]
fn geppios_own_types_are_held_as_they_are_declared() {
    let small = Size::new(10.0, 10.0);
    let widgets = product::TYPES.map(|id| (id, Region::Bottom, small));
    let registry = derive(&product::registry(), &having(&widgets));
    for declared in product::types() {
        assert_eq!(registry.get(&declared.id), Some(&declared));
        assert_eq!(registry.contributed(&declared.id), Some(&declared));
    }
}

#[test]
fn a_plugins_type_is_held_where_it_is_and_where_it_is_declared() {
    let min = Size::new(300.0, 200.0);
    let contributed = Registry::with_plugins([], [notes(min, &[Region::Main])]);
    let small = Size::new(190.0, 110.0);
    let registry = derive(&contributed, &having(&[(NAME, Region::Bottom, small)]));
    let held = &registry.get(NAME).expect("held").constraint;
    assert!(held.allows(Region::Main) && held.allows(Region::Bottom));
    assert!(!held.allows(Region::Sidebar));
    for region in [Region::Main, Region::Bottom] {
        assert_eq!(least(&registry, NAME, region), LEAST_SIZE);
    }
    // What the plugin declares is read untouched beside it.
    let declared = registry.contributed(NAME).expect("contributed");
    assert_eq!(declared.constraint.min, min);
    assert!(!declared.constraint.allows(Region::Bottom));
}

#[test]
fn a_type_that_nobody_contributes_is_held_only_where_documents_have_it() {
    let sizes = [Size::new(640.0, 320.0), Size::new(500.0, 400.0)];
    let later = "host:later";
    let held = having(&[
        (later, Region::Main, sizes[0]),
        (later, Region::Main, sizes[1]),
        (NAME, Region::Sidebar, sizes[0]),
    ]);
    let registry = derive(&product::registry(), &held);
    let missing = registry.get(later).expect("held");
    assert_eq!(missing.constraint.regions, [Region::Main]);
    // The smallest that a document has, one side at a time: a later GeppIO may ask for it.
    assert_eq!(
        least(&registry, later, Region::Main),
        Size::new(500.0, 320.0)
    );
    // A plugin's own smallest size is no condition of the file.
    assert_eq!(least(&registry, NAME, Region::Sidebar), LEAST_SIZE);
    for id in [later, NAME] {
        assert!(registry.contributed(id).is_none() && registry.own(id).is_none());
        let held = registry.get(id).expect("held");
        assert_eq!(held.title, Msg::WidgetsUnavailable.into());
        assert_eq!(held.description, missing_notice(id).into());
        assert!(!held.maximize && !held.tab_host && !held.tab_member);
        assert!(held.presentations.is_none() && held.fixture.is_none());
    }
    assert_eq!(missing_notice(later), Msg::WidgetsUnknownWidget);
    assert_eq!(missing_notice(NAME), Msg::WidgetsPluginNotInstalled);
    assert!(!registry.has("host:never"));
}

/// What a widget has as wide as the Sidebar or as high as the Bottom is not a size of its own.
#[test]
fn a_later_geppios_type_keeps_no_size_of_its_region() {
    let later = "host:later";
    let size = Size::new(500.0, 400.0);
    let held = having(&Region::ALL.map(|region| (later, region, size)));
    let registry = derive(&product::registry(), &held);
    for (region, asked) in [
        (Region::Main, size),
        (Region::Sidebar, Size::new(LEAST_SIZE.width, 400.0)),
        (Region::Bottom, Size::new(500.0, LEAST_SIZE.height)),
    ] {
        assert_eq!(least(&registry, later, region), asked, "{region:?}");
    }
}

#[test]
fn no_stored_size_lowers_the_least_size() {
    let tiny = Size::new(12.0, 8.0);
    let held = having(&[
        ("host:later", Region::Main, tiny),
        (NAME, Region::Main, tiny),
    ]);
    for contributed in [
        Registry::default(),
        Registry::with_plugins([], [notes(LEAST_SIZE, &[Region::Main])]),
    ] {
        let registry = derive(&contributed, &held);
        for id in ["host:later", NAME] {
            assert_eq!(least(&registry, id, Region::Main), LEAST_SIZE, "{id}");
        }
    }
}

/// Whatever a plugin may declare, what is held without it reads: each region and size that the
/// declaration allows, and nothing else that a document can have of a type.
#[test]
fn what_a_plugin_may_declare_is_read_without_it() {
    let sides = [
        (180.0, 105.0),
        (180.0, 300.0),
        (300.0, 105.0),
        (4000.0, 900.0),
    ];
    let mut read = 0;
    for (width, height) in sides {
        let min = Size::new(width, height);
        for regions in [&Region::ALL[..], &[Region::Main], &[]] {
            let mut declared = plugin(NAME, min, min, regions);
            declared.maximize = true;
            declared.constraint.region_min.bottom = Some(LEAST_SIZE);
            assert!(plugin_may_declare(&declared), "{min:?}");
            for region in regions {
                let c = constraint_in_region(&declared.constraint, *region);
                for size in [c.min, c.default, c.max] {
                    let held = having(&[(NAME, *region, size)]);
                    let without = derive(&Registry::default(), &held);
                    let kept = without.get(NAME).expect("held");
                    let kept_c = constraint_in_region(&kept.constraint, *region);
                    assert!(kept.constraint.allows(*region));
                    assert!(kept_c.min.width <= size.width && kept_c.min.height <= size.height);
                    assert!(kept_c.max.width >= size.width && kept_c.max.height >= size.height);
                    assert_eq!(kept.presence, declared.presence);
                    read += 1;
                }
            }
        }
    }
    assert_eq!(read, 4 * (3 + 1) * 3);
}

#[test]
fn what_would_not_be_read_without_a_plugin_is_refused_of_it() {
    let fine = || notes(Size::new(200.0, 150.0), &Region::ALL);
    assert!(plugin_may_declare(&fine()));
    type Change = fn(&mut WidgetType);
    let wider: [(&str, Change); 12] = [
        ("areas", |t| t.presence = Presence::MultipleAreas),
        ("fixture", |t| t.fixture = Some("notes".to_owned())),
        ("presentations", |t| t.presentations = Some(Vec::new())),
        ("tab host", |t| t.tab_host = true),
        ("tab member", |t| t.tab_member = true),
        ("widest", |t| t.constraint.max.width = MAX_SIZE - 1.0),
        ("highest", |t| t.constraint.max.height = MAX_SIZE - 1.0),
        ("narrow", |t| t.constraint.min.width = 179.0),
        ("low", |t| t.constraint.min.height = 104.0),
        ("low in one region", |t| {
            t.constraint.region_min.bottom = Some(Size::new(200.0, 104.0));
        }),
        ("opens too small", |t| t.constraint.default.width = 199.0),
        ("opens too large", |t| {
            t.constraint.default.height = MAX_SIZE + 1.0;
        }),
    ];
    for (what, change) in wider {
        let mut declared = fine();
        change(&mut declared);
        assert!(!plugin_may_declare(&declared), "{what}");
    }
}

#[test]
fn a_new_place_is_judged_by_what_the_plugin_declares_now() {
    let min = Size::new(300.0, 200.0);
    let other = "plugin:0:other";
    let types = [
        notes(min, &[Region::Main]),
        plugin(other, min, min, &[Region::Main]),
    ];
    let contributed = Registry::with_plugins(product::types(), types);
    let small = Size::new(190.0, 110.0);
    let widgets = [(NAME, Region::Sidebar, small), (other, Region::Main, small)];
    let registry = derive(&contributed, &having(&widgets));
    let placing = registry.placing(NAME);
    assert_eq!(least(&placing, NAME, Region::Main), min);
    // The widget beside it keeps to what is held, and so does the region where this one is.
    assert_eq!(least(&placing, other, Region::Main), LEAST_SIZE);
    let held = placing.get(NAME).expect("held");
    assert!(held.constraint.allows(Region::Sidebar));
    assert_eq!(placing.placeable(NAME), registry.contributed(NAME));
    for id in [product::TYPES[0], "host:never"] {
        assert!(matches!(registry.placing(id), Cow::Borrowed(_)), "{id}");
    }
}

#[test]
fn a_resize_asks_for_the_declared_size_or_for_the_one_there_is() {
    let min = Size::new(300.0, 200.0);
    let contributed = Registry::with_plugins([], [notes(min, &[Region::Main])]);
    let registry = derive(&contributed, &Held::default());
    for (now, asked) in [
        ((500.0, 400.0), (300.0, 200.0)),
        ((250.0, 400.0), (250.0, 200.0)),
        ((250.0, 150.0), (250.0, 150.0)),
        ((180.0, 105.0), (180.0, 105.0)),
        ((90.0, 50.0), (180.0, 105.0)),
    ] {
        let size = Size::new(now.0, now.1);
        let resizing = registry.resizing(NAME, Region::Main, size);
        let asked = Size::new(asked.0, asked.1);
        assert_eq!(least(&resizing, NAME, Region::Main), asked, "{now:?}");
        assert_eq!(least(&resizing, NAME, Region::Bottom), LEAST_SIZE);
    }
}
