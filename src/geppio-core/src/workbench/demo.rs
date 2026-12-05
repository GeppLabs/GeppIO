//! The seven demonstration widget types of the registry (`host:<fixture>`): their titles
//! and categories as messages, sizes and presentations.

use geppio_i18n::Msg;

use super::model::{Appearance, Presence, WidgetType};
use super::presentations::Presentation;
use crate::freeform::constraints;
use crate::layout::{Constraint, PerRegion, Size};

const INDICATORS: Msg = Msg::CatalogCategoryIndicators;

/// The seven demo fixtures: `(fixture, title, category)`.
pub const DEMO_WIDGETS: [(&str, Msg, Msg); 7] = [
    ("summary", Msg::WidgetsSummary, INDICATORS),
    ("queue", Msg::WidgetsQueue, Msg::CommonOrganization),
    ("library", Msg::WidgetsLibrary, Msg::CommonOrganization),
    ("notes", Msg::WidgetsNotes, Msg::CommonNotes),
    ("activity", Msg::WidgetsActivity, Msg::CommonOrganization),
    ("properties", Msg::WidgetsProperties, Msg::CommonDevelopment),
    ("chart", Msg::WidgetsChart, INDICATORS),
];

/// The seven demo widget types (`host:<fixture>`), retired unless `demo_fixtures`.
pub fn demo_types(demo_fixtures: bool) -> Vec<WidgetType> {
    let cs = constraints();
    DEMO_WIDGETS
        .iter()
        .map(|&(fixture, title, category)| {
            let base = cs.get(fixture).expect("fixture constraint").clone();
            let region_min = PerRegion {
                main: None,
                sidebar: Some(Size::new(150.0, base.min.height)),
                bottom: (fixture == "summary" || fixture == "chart")
                    .then(|| Size::new(base.min.width, 105.0)),
            };
            WidgetType {
                id: format!("host:{fixture}"),
                owner: "host".to_owned(),
                title: title.into(),
                category,
                description: Msg::DemoWidgetDescription.into(),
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
                retired: !demo_fixtures,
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
