//! Readers of the model's inputs from case values, and the JSON form of its layout results.

use geppio_core::freeform::CodecError;
use geppio_core::json::Json;
use geppio_core::layout::{
    AlignmentGuide, AlignmentLocks, Bounds, Constraint, Constraints, Gesture, PerRegion, Placement,
    ReflowResult, Region, Size, Surface,
};
use geppio_core::workbench::{
    InstalledPlugin, PluginWidget, Positions, Registry, SessionSurfaces, UserBar, WidgetSet,
    product, samples,
};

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
    for (k, y) in get(v, "positions").as_object().expect("positions").iter() {
        positions.set(k, y.as_f64().expect("position"));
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

/// The plugins installed in the recorded registries (`cases/registry.json`).
pub fn plugins() -> Vec<InstalledPlugin> {
    let cases = Cases::load("registry");
    cases
        .shared("plugins")
        .as_array()
        .expect("plugins")
        .iter()
        .map(|p| {
            let widgets = |key: &str| {
                array(p, key)
                    .iter()
                    .map(|w| PluginWidget {
                        id: text(w, "id").to_owned(),
                        title: text(w, "title").to_owned(),
                    })
                    .collect()
            };
            InstalledPlugin {
                id: text(p, "id").to_owned(),
                name: text(p, "name").to_owned(),
                api_version: num(p, "apiVersion") as u32,
                widgets: widgets("widgets"),
                recovery_widgets: widgets("recoveryWidgets"),
            }
        })
        .collect()
}

/// A recorded registry by name: the samples' (`demo`) or the product's (`production`), each
/// also with the recorded plugins.
pub fn registry(name: &str) -> Registry {
    match name {
        "demo" => samples::registry(&[]),
        "production" => product::registry(&[]),
        "plugins" => samples::registry(&plugins()),
        "plugins-production" => product::registry(&plugins()),
        other => panic!("unknown registry {other}"),
    }
}

/// The recorded registry with the samples' scene and presets (`demo`) or the product's.
pub fn widgets(name: &str, demo: bool) -> WidgetSet {
    let set = if demo {
        samples::widgets(&[])
    } else {
        product::widgets(&[])
    };
    WidgetSet {
        registry: registry(name),
        ..set
    }
}

/// The digest of a workbench serialization as the recorded results hold it: they were
/// recorded when the default bar stored its pt-BR name instead of the id of its name
/// (`bars.default_tools`).
pub fn recorded_digest(serialized: &str) -> String {
    super::fnv1a(&serialized.replace("bars.default_tools", "Ferramentas"))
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
pub fn locks_json(locks: &AlignmentLocks) -> Json {
    let value = with_some(object([]), "x", locks.x.as_deref().map(Json::from));
    with_some(value, "y", locks.y.as_deref().map(Json::from))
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
