//! Sample widgets for tests: seven synthetic widget types with fixed English titles, the scene
//! they start in and the presets that place them. Compiled only for tests and for the
//! test-only build of the application (the `samples` feature); a shipped build holds none of
//! them.
use geppio_i18n::{Msg, TextArg};

use super::compositions::system_compositions;
use super::model::{
    Appearance, Composition, InstalledPlugin, Positions, Presence, Registry, WidgetSet, WidgetType,
    WorkbenchSnapshot, initial_workbench, plugin_types,
};
use super::presentations::Presentation;
use super::product;
use crate::layout::policy::MAX_SIZE;
use crate::layout::{Bounds, Constraint, Constraints, PerRegion, Placement, Region, Size};

/// The description of every sample type. `xtask check release-binary` refuses an executable
/// that contains it: a shipped build holds no sample widget.
pub const DESCRIPTION: &str = "Sample widget of the test build.";

const INDICATORS: Msg = Msg::CatalogCategoryIndicators;

/// The sample widgets: `(fixture, title, category)`, in catalog order. A sample type is
/// `host:<fixture>` and its view is `<fixture>`.
pub const WIDGETS: [(&str, &str, Msg); 7] = [
    ("summary", "Overview", INDICATORS),
    ("queue", "Work queue", Msg::CommonOrganization),
    ("library", "Library", Msg::CommonOrganization),
    ("notes", "Open ideas", Msg::CommonNotes),
    ("activity", "Activity", Msg::CommonOrganization),
    ("properties", "Properties", Msg::CommonDevelopment),
    ("chart", "Rhythm", INDICATORS),
];

/// The title of a sample widget by its fixture name.
pub fn title(fixture: &str) -> Option<&'static str> {
    WIDGETS
        .iter()
        .find(|(name, _, _)| *name == fixture)
        .map(|(_, title, _)| *title)
}

fn define(width: f64, height: f64, regions: &[Region], dw: f64, dh: f64) -> Constraint {
    Constraint {
        min: Size::new(width, height),
        default: Size::new(dw, dh),
        max: Size::new(MAX_SIZE, MAX_SIZE),
        resize_x: true,
        resize_y: true,
        region_min: PerRegion::default(),
        regions: regions.to_vec(),
    }
}

/// The samples' content minima and default sizes, by fixture name.
pub fn constraints() -> Constraints {
    use Region::{Bottom, Main, Sidebar};
    let all = [Main, Sidebar, Bottom];
    let side = [Main, Sidebar];
    [
        ("summary", define(164.0, 112.0, &all, 230.0, 140.0)),
        ("queue", define(240.0, 160.0, &[Main], 400.0, 300.0)),
        ("library", define(180.0, 150.0, &side, 310.0, 230.0)),
        ("notes", define(164.0, 160.0, &side, 230.0, 300.0)),
        ("activity", define(180.0, 160.0, &side, 310.0, 380.0)),
        ("properties", define(240.0, 174.0, &side, 400.0, 310.0)),
        ("chart", define(164.0, 112.0, &all, 230.0, 160.0)),
    ]
    .into_iter()
    .map(|(id, c)| (id.to_owned(), c))
    .collect()
}

/// The seven sample types (`host:<fixture>`).
pub fn types() -> Vec<WidgetType> {
    let cs = constraints();
    WIDGETS
        .iter()
        .map(|&(fixture, title, category)| {
            let base = cs
                .get(fixture)
                .expect("every sample has a constraint")
                .clone();
            let region_min = PerRegion {
                main: None,
                sidebar: Some(Size::new(150.0, base.min.height)),
                bottom: (fixture == "summary" || fixture == "chart")
                    .then(|| Size::new(base.min.width, 105.0)),
            };
            WidgetType {
                id: format!("host:{fixture}"),
                owner: "host".to_owned(),
                title: TextArg::Plain(title.to_owned()),
                category,
                description: TextArg::Plain(DESCRIPTION.to_owned()),
                appearance: Appearance::Card,
                presence: if fixture == "notes" || fixture == "library" {
                    Presence::MultipleAreas
                } else {
                    Presence::SingleView
                },
                constraint: Constraint { region_min, ..base },
                fixture: Some(fixture.to_owned()),
                widget_id: None,
                plugin_id: None,
                missing: false,
                presentations: ["summary", "queue", "properties", "activity"]
                    .contains(&fixture)
                    .then(|| {
                        vec![
                            Presentation::Normal,
                            Presentation::Docked,
                            Presentation::Overlay,
                        ]
                    }),
                preserve_normal_geometry: false,
                maximize: false,
                tab_host: false,
                tab_member: false,
            }
        })
        .collect()
}

/// The samples, then the product's types, then every widget of the installed plugins.
pub fn registry(plugins: &[InstalledPlugin]) -> Registry {
    Registry::new(
        types()
            .into_iter()
            .chain(product::types())
            .chain(plugin_types(plugins)),
    )
}

/// The sample scene: four samples in Main, two in the Sidebar's Home bar and one in the
/// Bottom panel.
pub fn start() -> WorkbenchSnapshot {
    let mut snapshot = initial_workbench();
    snapshot.organization.views = WIDGETS
        .iter()
        .map(|(fixture, _, _)| super::model::View::new(*fixture, &format!("host:{fixture}")))
        .collect();
    let seeds = [
        ("summary", Region::Main, 0.0, 0.0, 778.5, 382.0),
        ("queue", Region::Main, 788.5, 0.0, 778.5, 382.0),
        ("properties", Region::Main, 0.0, 392.0, 778.5, 382.0),
        ("activity", Region::Main, 788.5, 392.0, 778.5, 382.0),
        ("notes", Region::Sidebar, 0.0, 0.0, 253.0, 300.0),
        ("library", Region::Sidebar, 0.0, 310.0, 253.0, 230.0),
        ("chart", Region::Bottom, 0.0, 0.0, 1543.0, 147.0),
    ];
    snapshot.placements = seeds
        .iter()
        .map(|&(id, region, x, y, w, h)| Placement::new(id, region, Bounds::new(x, y, w, h)))
        .collect();
    let home = &mut snapshot.organization.bars[0];
    home.members = vec!["host:notes".to_owned(), "host:library".to_owned()];
    home.positions = Positions::new();
    home.positions.set("host:notes", 0.0);
    home.positions.set("host:library", 310.0);
    snapshot
}

/// The presets with their samples: Focus places the overview and the work queue in its two
/// cells, Standard and Balanced the overview in Main and the rhythm in the Bottom panel.
pub fn presets() -> Vec<Composition> {
    let start = start();
    system_compositions()
        .into_iter()
        .map(|mut preset| {
            let ids: [&str; 2] = if preset.id == "system:focus" {
                ["summary", "queue"]
            } else {
                ["summary", "chart"]
            };
            preset.views = start
                .organization
                .views
                .iter()
                .filter(|v| ids.contains(&v.id.as_str()))
                .cloned()
                .collect();
            preset.placements = ids
                .iter()
                .zip(&preset.format)
                .map(|(id, slot)| {
                    Placement::new(
                        *id,
                        slot.region,
                        Bounds::new(slot.x, slot.y, slot.width, slot.height),
                    )
                })
                .collect();
            preset
        })
        .collect()
}

/// What a workbench of samples offers: the sample registry, the sample scene and the presets
/// with their samples.
pub fn widgets(plugins: &[InstalledPlugin]) -> WidgetSet {
    WidgetSet {
        registry: registry(plugins),
        start: start(),
        presets: presets(),
    }
}
