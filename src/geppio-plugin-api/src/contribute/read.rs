//! A manifest's `contributes`: its reserved members, its record and its checks. Each problem is
//! at the member it is about; a member nobody defined or reserved is `Malformed` at the
//! document, as everywhere in the manifest.

use alloc::string::String;
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Category, Contributions, Panel, Place, Region, Size, Sizes, StatusItem, Widget};
use crate::bind::Binding;
use crate::capability::Capability;
use crate::error::{ApiError, ManifestProblem, Pointer};
use crate::icon::{Icon, RESERVED_ICONS};
use crate::id::{DataPath, SurfaceName};
use crate::level::{ApiLevel, available};
use crate::limits;
use crate::manifest::{Manifest, at, grammar, length};
use crate::table::TextKey;

/// Members of `contributes` a later minor will define, refused as reserved: an App of its own,
/// commands with their keys and menus, notices, a project binding, settings, viewers and
/// windows.
pub const RESERVED_MEMBERS: &[&str] = &[
    "apps", "commands", "keys", "menus", "notices", "projects", "settings", "viewers", "windows",
];
/// Members of a widget a later minor will define: `presence` (several areas of one widget at
/// once), `presents` (the internal class) and `project` (a project binding).
pub const RESERVED_IN_WIDGET: &[&str] = &["presence", "presents", "project"];
/// Members of a panel a later minor will define.
pub const RESERVED_IN_PANEL: &[&str] = &["badge", "project"];
/// Members of a status item a later minor will define. `priority` and `side` have no meaning
/// today: a plugin's item comes after the host's own, in the order of installation.
pub const RESERVED_IN_STATUS_ITEM: &[&str] = &["command", "priority", "side"];
/// Values of a panel's `place` a later minor will define.
pub const RESERVED_PLACES: &[&str] = &["main", "window"];

/// Refuses a member a later minor will define, read on the value before the typed record, so
/// the answer does not depend on another fault. The first one, by its place: the members of
/// `contributes`, then each widget, panel and status item in order; in one object, the first
/// in the bytes' order of the names.
///
/// A minor that defines one of them reads it only from its own level on: below it the name is
/// still refused here, as [`ONCE_RESERVED`](crate::manifest::ONCE_RESERVED) does for a
/// top-level field. The recorded vocabulary holds the answer of each at 1.1.
pub(crate) fn reserved(contributes: &Value) -> Result<(), ApiError> {
    let root = Pointer::root().key("contributes");
    reserved_member(contributes, RESERVED_MEMBERS, &root)?;
    for (list, names) in [
        ("widgets", RESERVED_IN_WIDGET),
        ("panels", RESERVED_IN_PANEL),
        ("statusItems", RESERVED_IN_STATUS_ITEM),
    ] {
        let items = contributes.get(list).and_then(Value::as_array);
        let path = root.key(list);
        for (index, item) in items.into_iter().flatten().enumerate() {
            reserved_member(item, names, &path.index(index))?;
        }
    }
    Ok(())
}

/// The first of `names`, which are in the bytes' order, that `object` holds.
fn reserved_member(object: &Value, names: &[&str], path: &Pointer) -> Result<(), ApiError> {
    match names.iter().find(|name| object.get(**name).is_some()) {
        Some(name) => Err(at(path.key(name), ManifestProblem::Reserved)),
        None => Ok(()),
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ContributesV1 {
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    widgets: Option<Vec<WidgetV1>>,
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    panels: Option<Vec<PanelV1>>,
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    status_items: Option<Vec<StatusItemV1>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WidgetV1 {
    name: String,
    title: String,
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    description: Option<String>,
    category: String,
    sizes: SizesV1,
    regions: Vec<String>,
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    view: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SizesV1 {
    min: SizeV1,
    default: SizeV1,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SizeV1 {
    width: u64,
    height: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PanelV1 {
    name: String,
    title: String,
    icon: String,
    place: String,
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    view: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusItemV1 {
    name: String,
    title: String,
    icon: String,
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    text: Option<String>,
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    bind: Option<String>,
}

/// The checked contributions of the record at `path`, in a manifest of `level`.
pub(crate) fn contributions(
    record: ContributesV1,
    level: ApiLevel,
    path: &Pointer,
) -> Result<Contributions, ApiError> {
    Ok(Contributions {
        widgets: list(
            record.widgets,
            limits::WIDGETS,
            level,
            &path.key("widgets"),
            widget,
        )?,
        panels: list(
            record.panels,
            limits::PANELS,
            level,
            &path.key("panels"),
            panel,
        )?,
        status_items: list(
            record.status_items,
            limits::STATUS_ITEMS,
            level,
            &path.key("statusItems"),
            status_item,
        )?,
    })
}

/// A list's length, then each of its items at its place.
fn list<R, T>(
    records: Option<Vec<R>>,
    max: usize,
    level: ApiLevel,
    path: &Pointer,
    read: fn(R, ApiLevel, &Pointer) -> Result<T, ApiError>,
) -> Result<Vec<T>, ApiError> {
    let records = records.unwrap_or_default();
    length(&records, max, path)?;
    records
        .into_iter()
        .enumerate()
        .map(|(index, record)| read(record, level, &path.index(index)))
        .collect()
}

fn widget(record: WidgetV1, level: ApiLevel, path: &Pointer) -> Result<Widget, ApiError> {
    Ok(Widget {
        name: name(&record.name, path)?,
        title: text_key(&record.title, path.key("title"))?,
        description: optional(record.description, path.key("description"), text_key)?,
        category: word(
            &record.category,
            path.key("category"),
            level,
            Category::parse,
            Category::since,
            &[],
        )?,
        sizes: sizes(&record.sizes, &path.key("sizes"))?,
        regions: regions(&record.regions, level, &path.key("regions"))?,
        view: optional(record.view, path.key("view"), data_path)?,
    })
}

fn panel(record: PanelV1, level: ApiLevel, path: &Pointer) -> Result<Panel, ApiError> {
    Ok(Panel {
        name: name(&record.name, path)?,
        title: text_key(&record.title, path.key("title"))?,
        icon: icon(&record.icon, level, path)?,
        place: word(
            &record.place,
            path.key("place"),
            level,
            Place::parse,
            Place::since,
            RESERVED_PLACES,
        )?,
        view: optional(record.view, path.key("view"), data_path)?,
    })
}

fn status_item(
    record: StatusItemV1,
    level: ApiLevel,
    path: &Pointer,
) -> Result<StatusItem, ApiError> {
    Ok(StatusItem {
        name: name(&record.name, path)?,
        title: text_key(&record.title, path.key("title"))?,
        icon: icon(&record.icon, level, path)?,
        text: optional(record.text, path.key("text"), text_key)?,
        bind: optional(record.bind, path.key("bind"), binding)?,
    })
}

fn icon(text: &str, level: ApiLevel, path: &Pointer) -> Result<Icon, ApiError> {
    let path = path.key("icon");
    word(text, path, level, Icon::parse, Icon::since, RESERVED_ICONS)
}

fn name(text: &str, path: &Pointer) -> Result<SurfaceName, ApiError> {
    SurfaceName::parse(text).map_err(grammar(path.key("name")))
}

fn text_key(text: &str, path: Pointer) -> Result<TextKey, ApiError> {
    TextKey::parse(text).map_err(grammar(path))
}

fn data_path(text: &str, path: Pointer) -> Result<DataPath, ApiError> {
    DataPath::parse(text).map_err(grammar(path))
}

fn binding(text: &str, path: Pointer) -> Result<Binding, ApiError> {
    Binding::parse(text).map_err(grammar(path))
}

/// A member that may be missing, read at `path` when it is there.
fn optional<T>(
    text: Option<String>,
    path: Pointer,
    read: fn(&str, Pointer) -> Result<T, ApiError>,
) -> Result<Option<T>, ApiError> {
    text.map(|text| read(&text, path)).transpose()
}

/// A word of a closed set in a manifest of `level`: one of its minor or an earlier one, else
/// reserved, of a later minor, or unknown. A name stays among the `reserved` ones when a minor
/// defines it, so below that minor it has the answer a host of an earlier one gives.
pub(super) fn word<T: Copy>(
    text: &str,
    path: Pointer,
    level: ApiLevel,
    parse: fn(&str) -> Option<T>,
    since: fn(T) -> u16,
    reserved: &[&str],
) -> Result<T, ApiError> {
    let problem = match parse(text) {
        Some(word) if available(since(word), level) => return Ok(word),
        _ if reserved.contains(&text) => ManifestProblem::Reserved,
        Some(word) => ManifestProblem::NotInApi { since: since(word) },
        None => ManifestProblem::Unknown,
    };
    Err(at(path, problem))
}

/// Each side in its range, then the smallest size within the first one on each axis.
fn sizes(record: &SizesV1, path: &Pointer) -> Result<Sizes, ApiError> {
    let min = size(&record.min, &path.key("min"))?;
    let path = path.key("default");
    let default = size(&record.default, &path)?;
    for (side, least, first) in [
        ("width", min.width, default.width),
        ("height", min.height, default.height),
    ] {
        if first < least {
            return Err(at(path.key(side), ManifestProblem::Range));
        }
    }
    Ok(Sizes { min, default })
}

fn size(record: &SizeV1, path: &Pointer) -> Result<Size, ApiError> {
    let side = |name: &str, value: u64| {
        u32::try_from(value)
            .ok()
            .filter(|_| limits::WIDGET_SIDE.contains(&value))
            .ok_or_else(|| at(path.key(name), ManifestProblem::Range))
    };
    Ok(Size {
        width: side("width", record.width)?,
        height: side("height", record.height)?,
    })
}

fn regions(names: &[String], level: ApiLevel, path: &Pointer) -> Result<Vec<Region>, ApiError> {
    if names.len() < *limits::REGIONS.start() {
        return Err(at(path.clone(), ManifestProblem::Range));
    }
    length(names, *limits::REGIONS.end(), path)?;
    let mut regions = Vec::new();
    for (index, name) in names.iter().enumerate() {
        let region = word(
            name,
            path.index(index),
            level,
            Region::parse,
            Region::since,
            &[],
        )?;
        if regions.contains(&region) {
            return Err(at(path.index(index), ManifestProblem::Duplicate));
        }
        regions.push(region);
    }
    Ok(regions)
}

/// The checks across items: one namespace for the names, each list's capability declared, and
/// the texts every contribution names.
pub(crate) fn across(manifest: &Manifest) -> Result<(), ApiError> {
    let contributions = &manifest.contributions;
    let entries = contributions.entries();
    for (index, entry) in entries.iter().enumerate() {
        let earlier = entries.get(..index).unwrap_or_default();
        if earlier.iter().any(|e| e.name == entry.name) {
            return Err(at(entry.path.key("name"), ManifestProblem::Duplicate));
        }
    }
    let root = Pointer::root().key("contributes");
    for (list, items, capability) in [
        ("widgets", contributions.widgets.len(), Capability::Widget),
        ("panels", contributions.panels.len(), Capability::Panel),
        (
            "statusItems",
            contributions.status_items.len(),
            Capability::StatusItem,
        ),
    ] {
        if items > 0 && manifest.declaration(capability).is_none() {
            return Err(at(root.key(list), ManifestProblem::CapabilityMissing));
        }
    }
    if !contributions.is_empty() && manifest.texts.is_none() {
        let path = Pointer::root().key("texts");
        return Err(at(path, ManifestProblem::TextMissing));
    }
    Ok(())
}
