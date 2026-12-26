//! Readers of the model's inputs from case values, and the JSON form of its layout results.

use crate::common::json::Json;
use geppio_core::freeform::CodecError;
use geppio_core::layout::{
    AlignmentGuide, AlignmentKey, AlignmentLocks, Anchor, Bounds, Constraint, Constraints, Gesture,
    PerRegion, Placement, ReflowResult, Region, Size, Surface,
};
use geppio_core::workbench::presentations::Presentation;
use geppio_core::workbench::registry::Appearance;
use geppio_core::workbench::{
    Positions, Presence, Registry, SessionSurfaces, UserBar, WidgetSet, WidgetType, product,
    samples,
};
use geppio_i18n::{Msg, TextArg};

use super::{Cases, array, count, flag, get, num, object, pt, text, with_some};

pub fn size(v: &Json) -> Size {
    Size::new(num(v, "width"), num(v, "height"))
}
pub fn bounds(v: &Json) -> Bounds {
    Bounds::new(num(v, "x"), num(v, "y"), num(v, "width"), num(v, "height"))
}
pub fn region(v: &Json) -> Region {
    Region::parse(v.as_str().expect("region string")).expect("known region")
}
pub fn regions(v: &Json) -> Vec<Region> {
    v.as_array().expect("regions").iter().map(region).collect()
}
pub fn per_region(v: &Json) -> PerRegion<Size> {
    PerRegion {
        main: size(get(v, "main")),
        sidebar: size(get(v, "sidebar")),
        bottom: size(get(v, "bottom")),
    }
}
pub fn placement(v: &Json) -> Placement {
    Placement {
        id: text(v, "id").to_owned(),
        region: region(get(v, "region")),
        x: num(v, "x"),
        y: num(v, "y"),
        width: num(v, "width"),
        height: num(v, "height"),
        preferred: size(get(v, "preferred")),
    }
}
pub fn placements(v: &Json) -> Vec<Placement> {
    v.as_array()
        .expect("placements array")
        .iter()
        .map(placement)
        .collect()
}
pub fn surface(v: &Json) -> Surface {
    Surface::new(
        region(get(v, "region")),
        num(v, "width"),
        num(v, "height"),
        get(v, "expanded").as_bool().expect("expanded"),
    )
}
pub fn constraint(v: &Json) -> Constraint {
    let mut region_min = PerRegion::<Option<Size>>::default();
    if let Some(min) = v.get("regionMin").and_then(Json::as_object) {
        for (key, value) in min.iter() {
            *region_min.get_mut(Region::parse(key).expect("region")) = Some(size(value));
        }
    }
    Constraint {
        min: size(get(v, "min")),
        default: size(get(v, "default")),
        max: size(get(v, "max")),
        resize_x: get(v, "resizeX").as_bool().expect("resizeX"),
        resize_y: get(v, "resizeY").as_bool().expect("resizeY"),
        region_min,
        regions: regions(get(v, "regions")),
    }
}
pub fn constraints(v: &Json) -> Constraints {
    v.as_object()
        .expect("constraints object")
        .iter()
        .map(|(id, c)| (id.to_owned(), constraint(c)))
        .collect()
}
pub fn gesture(v: &Json) -> Gesture {
    Gesture::parse(v.as_str().expect("gesture")).expect("known gesture")
}
pub fn session_surfaces(v: &Json) -> SessionSurfaces {
    SessionSurfaces {
        sizes: per_region(get(v, "sizes")),
        expanded: get(v, "expanded").as_bool().expect("expanded"),
    }
}
pub fn user_bar(v: &Json) -> UserBar {
    let mut positions = Positions::new();
    for p in array(v, "positions") {
        positions.set(text(p, "type"), num(p, "y"));
    }
    UserBar {
        id: text(v, "id").to_owned(),
        name: text(v, "name").to_owned(),
        user_named: flag(v, "userNamed"),
        icon: text(v, "icon").to_owned(),
        archived: flag(v, "archived"),
        members: array(v, "members")
            .iter()
            .map(|m| m.as_str().expect("member").to_owned())
            .collect(),
        positions,
    }
}

/// The region sizes of a compact window, for the rules that need no recorded result.
pub fn test_surfaces() -> SessionSurfaces {
    SessionSurfaces {
        sizes: PerRegion {
            main: Size::new(927.0, 494.0),
            sidebar: Size::new(253.0, 661.0),
            bottom: Size::new(903.0, 147.0),
        },
        expanded: false,
    }
}

/// The widget that a plugin calls `name`, as the window would name it in a layout: it is asked to
/// be no smaller than `min`, in these regions.
pub fn plugin_widget(name: &str, min: Size, regions: &[Region]) -> WidgetType {
    WidgetType {
        id: format!("plugin:0123456789abcdef0123456789abcdef:{name}"),
        title: TextArg::Plain(name.to_owned()),
        category: Msg::CatalogCategoryPlugins,
        description: TextArg::Plain(name.to_owned()),
        appearance: Appearance::Card,
        presence: Presence::SingleView,
        constraint: Constraint {
            min,
            default: Size::new(min.width.max(400.0), min.height.max(300.0)),
            max: Size::new(4096.0, 4096.0),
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

/// The widget types the recorded registries add to the samples' or the product's
/// (`cases/registry.json`, `shared.types`): types that host and join tab groups, offer
/// presentations or go in every region, which neither set has. Each declares its id, title,
/// description, regions and capabilities.
pub fn test_types() -> Vec<WidgetType> {
    let cases = Cases::load("registry");
    cases
        .shared("types")
        .as_array()
        .expect("types")
        .iter()
        .map(|t| {
            let everywhere = flag(t, "everywhere");
            let mut region_min = PerRegion::default();
            if everywhere {
                region_min.sidebar = Some(Size::new(150.0, 112.0));
                region_min.bottom = Some(Size::new(180.0, 105.0));
            }
            WidgetType {
                id: text(t, "id").to_owned(),
                title: TextArg::Plain(text(t, "title").to_owned()),
                category: Msg::CatalogCategoryPlugins,
                description: TextArg::Plain(text(t, "description").to_owned()),
                appearance: Appearance::Card,
                presence: Presence::SingleView,
                constraint: Constraint {
                    min: Size::new(180.0, 112.0),
                    default: size(get(t, "default")),
                    max: Size::new(4096.0, 4096.0),
                    resize_x: true,
                    resize_y: true,
                    region_min,
                    regions: if everywhere {
                        Region::ALL.to_vec()
                    } else {
                        vec![Region::Main]
                    },
                },
                fixture: None,
                presentations: flag(t, "presentations").then(|| {
                    vec![
                        Presentation::Normal,
                        Presentation::Docked,
                        Presentation::Overlay,
                    ]
                }),
                preserve_normal_geometry: flag(t, "preserveNormalGeometry"),
                maximize: flag(t, "maximize"),
                tab_host: flag(t, "tabbed"),
                tab_member: flag(t, "tabbed"),
            }
        })
        .collect()
}

/// A recorded registry by name: the samples' (`demo`) or the product's (`production`), each
/// also with the recorded test types (`tested`, `tested-production`).
pub fn registry(name: &str) -> Registry {
    match name {
        "demo" => samples::registry(),
        "production" => product::registry(),
        "tested" => Registry::new(
            samples::types()
                .into_iter()
                .chain(product::types())
                .chain(test_types()),
        ),
        "tested-production" => Registry::new(product::types().into_iter().chain(test_types())),
        other => panic!("unknown registry {other}"),
    }
}

/// The recorded registry with the samples' scene and presets (`demo`) or the product's.
pub fn widgets(name: &str, demo: bool) -> WidgetSet {
    let set = if demo {
        samples::widgets()
    } else {
        product::widgets()
    };
    WidgetSet {
        registry: registry(name),
        ..set
    }
}

/// The digest of a workbench serialization as the recorded results hold it.
pub fn recorded_digest(serialized: &str) -> String {
    super::fnv1a(serialized)
}

/// The diagnostic of a rejection, or the pt-BR text of a refusal the user reads.
pub fn rejection_text(error: &CodecError) -> String {
    error
        .notice()
        .map_or_else(|| error.message().to_owned(), |msg| pt(msg).to_owned())
}

// ---------------------------------------------------------------------------- results

pub fn size_json(s: Size) -> Json {
    object([("width", s.width.into()), ("height", s.height.into())])
}
pub fn bounds_json(b: Bounds) -> Json {
    object([
        ("x", b.x.into()),
        ("y", b.y.into()),
        ("width", b.width.into()),
        ("height", b.height.into()),
    ])
}
pub fn placement_json(p: &Placement) -> Json {
    object([
        ("id", p.id.as_str().into()),
        ("region", p.region.as_str().into()),
        ("x", p.x.into()),
        ("y", p.y.into()),
        ("width", p.width.into()),
        ("height", p.height.into()),
        ("preferred", size_json(p.preferred)),
    ])
}
pub fn placements_json(placements: &[Placement]) -> Json {
    Json::Array(placements.iter().map(placement_json).collect())
}
/// A solve: status, the reason when blocked, the placements and the counters.
pub fn result_json(r: &ReflowResult) -> Json {
    let value = object([
        ("status", r.status.as_str().into()),
        ("placements", placements_json(&r.placements)),
        ("states", count(r.states)),
        ("probes", count(r.probes)),
        ("candidates", count(r.candidates)),
    ]);
    with_some(
        value,
        "reason",
        r.reason.map(|reason| reason.as_str().into()),
    )
}
/// The held alignment locks: only the axes that hold one.
/// A lock as the recorded results write it: `peer:axis:own:target`, the anchors as the
/// fractions 0, 0.5 and 1, and `:gap` for a spacing alignment.
fn lock_text(key: &AlignmentKey) -> Json {
    let anchor = |a: Anchor| match a {
        Anchor::Start => "0",
        Anchor::Center => "0.5",
        Anchor::End => "1",
    };
    Json::from(format!(
        "{}:{}:{}:{}{}",
        key.peer,
        key.axis.as_str(),
        anchor(key.own),
        anchor(key.target),
        if key.spacing { ":gap" } else { "" }
    ))
}

pub fn locks_json(locks: &AlignmentLocks) -> Json {
    let value = with_some(object([]), "x", locks.x.as_ref().map(lock_text));
    with_some(value, "y", locks.y.as_ref().map(lock_text))
}
pub fn guide_json(g: &AlignmentGuide) -> Json {
    object([
        ("axis", g.axis.as_str().into()),
        ("peer", g.peer.as_str().into()),
        ("kind", g.kind.as_str().into()),
        ("line", g.line.into()),
        ("from", g.from.into()),
        ("to", g.to.into()),
        ("peerLine", g.peer_line.into()),
        ("gap", g.gap.into()),
    ])
}
pub fn guides_json(guides: &[AlignmentGuide]) -> Json {
    Json::Array(guides.iter().map(guide_json).collect())
}

/// The recorded booleans that are written only when true.
pub fn true_flags(mut value: Json, flags: &[(&str, bool)]) -> Json {
    for (key, on) in flags {
        if *on {
            value = with_some(value, key, Some(Json::Bool(true)));
        }
    }
    value
}
