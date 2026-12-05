//! Registry (`cases/registry.json`): the widget types of the recorded registries and the
//! scene each widget set starts with.

use geppio_core::json::{Json, JsonObject};
use geppio_core::layout::{Constraint, Region};
use geppio_core::workbench::model::{Appearance, Presence, WidgetType};
use geppio_core::workbench::{initial_workbench, samples, snapshot_json};

use crate::common::model::{registry, size_json, true_flags};
use crate::common::{Cases, EXACT, object, pt, pt_arg, text, with_some};

fn constraint_json(c: &Constraint) -> Json {
    let mut region_min = JsonObject::new();
    for region in Region::ALL {
        if let Some(min) = c.region_min.get(region) {
            region_min.insert(region.as_str(), size_json(*min));
        }
    }
    let value = object([
        ("min", size_json(c.min)),
        ("default", size_json(c.default)),
        ("max", size_json(c.max)),
        ("resizeX", c.resize_x.into()),
        ("resizeY", c.resize_y.into()),
        (
            "regions",
            Json::Array(c.regions.iter().map(|r| r.as_str().into()).collect()),
        ),
    ]);
    with_some(
        value,
        "regionMin",
        (!region_min.is_empty()).then_some(Json::Object(region_min)),
    )
}

fn type_json(t: &WidgetType) -> Json {
    let value = object([
        ("id", t.id.as_str().into()),
        ("owner", t.owner.as_str().into()),
        ("title", pt_arg(&t.title).into()),
        ("category", pt(t.category).into()),
        ("description", pt_arg(&t.description).into()),
        (
            "appearance",
            match t.appearance {
                Appearance::Card => "card",
                Appearance::Seamless => "seamless",
            }
            .into(),
        ),
        (
            "presence",
            match t.presence {
                Presence::SingleView => "single-view",
                Presence::MultipleAreas => "multiple-areas",
            }
            .into(),
        ),
        ("constraint", constraint_json(&t.constraint)),
    ]);
    let value = with_some(value, "fixture", t.fixture.as_deref().map(Json::from));
    let value = with_some(value, "widgetId", t.widget_id.as_deref().map(Json::from));
    let value = with_some(value, "pluginId", t.plugin_id.as_deref().map(Json::from));
    let presentations = t.presentations.as_ref().map(|p| {
        object([(
            "main",
            Json::Array(p.iter().map(|p| p.as_str().into()).collect()),
        )])
    });
    let value = with_some(value, "presentations", presentations);
    true_flags(
        value,
        &[
            ("missing", t.missing),
            ("preserveNormalGeometry", t.preserve_normal_geometry),
            ("maximize", t.maximize),
            ("tabHost", t.tab_host),
            ("tabMember", t.tab_member),
        ],
    )
}

#[test]
fn registries_match() {
    let cases = Cases::load("registry");
    let mut golden = cases.golden("registries", EXACT);
    for case in cases.section("registries") {
        let types = registry(text(&case, "name"))
            .types()
            .iter()
            .map(type_json)
            .collect();
        golden.record(&case, Json::Array(types));
    }
    golden.finish();
    let mut golden = cases.golden("initial", EXACT);
    for case in cases.section("initial") {
        let start = match text(&case, "name") {
            "demo" => samples::start(),
            "production" => initial_workbench(),
            other => panic!("unknown initial {other}"),
        };
        golden.record(&case, snapshot_json(&start).into());
    }
    golden.finish();
}
