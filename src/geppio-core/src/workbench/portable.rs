//! Portable composition files (`.geppio-layout.json`, `kind` `geppio-layout`, `version` 1,
//! `docs/architecture/data.md`): a composition's format, its widget types and their
//! arrangement, exchanged between people. A file is read strictly and within its limits; a
//! widget type it names enters no registry: it is matched against the local views when the
//! composition is applied.
use geppio_i18n::Msg;
use serde::{Deserialize, Serialize};

use super::chrome::{ChromePatch, ChromePatchEntry, ChromeRegion};
use super::model::{Composition, CompositionMode, FormatSlot};
use super::names::{blank_char, name_units};
use super::records::identifier;
use crate::freeform::CodecError;
use crate::freeform::SizeV1;
use crate::freeform::schema::refuse;
use crate::layout::policy::{MAX_COORDINATE, MAX_SIZE, MAX_WIDGETS};
use crate::layout::{Bounds, EPSILON, PerRegion, References, Region, Size, collides};
use crate::stored::{self, Format};

/// The largest composition file, in bytes.
const COMPOSITION_BYTES: usize = geppio_fs::limits::COMPOSITION;

/// The format of a portable composition file.
pub const FORMAT: Format = Format {
    kind: "geppio-layout",
    version: 1,
    max_bytes: COMPOSITION_BYTES,
};

/// The reference sizes of a stored recipe's regions that the recipe does not name.
const RECIPE_REFERENCE: References = PerRegion {
    main: Size::new(960.0, 620.0),
    sidebar: Size::new(185.0, 320.0),
    bottom: Size::new(960.0, 128.0),
};

/// A recipe rectangle.
#[derive(Clone, Debug, PartialEq)]
pub struct PortableRect {
    /// File-local key (`s1…` for slots, `v1…` view key for placements).
    pub key: String,
    /// Region (Main or Bottom).
    pub region: Region,
    /// Rectangle.
    pub bounds: Bounds,
    /// Preferred size (placements only).
    pub preferred: Option<Size>,
}

/// A recipe tab group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortableGroup {
    /// Frame view key.
    pub frame: String,
    /// Member view keys.
    pub members: Vec<String>,
    /// Active view key.
    pub active: String,
}

/// A validated recipe.
#[derive(Clone, Debug, PartialEq)]
pub struct PortableLayout {
    /// Recipe name (user content).
    pub name: String,
    /// Mode.
    pub mode: CompositionMode,
    /// Scopes (Main/Bottom).
    pub scopes: Vec<Region>,
    /// Reference size per scope, in scope order.
    pub reference: Vec<(Region, Size)>,
    /// Captured chrome sizes (Sidebar, Bottom).
    pub chrome: (Option<f64>, Option<f64>),
    /// Format slots.
    pub format: Vec<PortableRect>,
    /// Views: `(key, widget type id)`.
    pub views: Vec<(String, String)>,
    /// Placements.
    pub placements: Vec<PortableRect>,
    /// Groups.
    pub groups: Vec<PortableGroup>,
}

/// Version 1 of the file, as written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PortableV1 {
    kind: String,
    version: u32,
    name: String,
    mode: CompositionMode,
    scopes: Vec<Region>,
    reference: ScopeSizesV1,
    chrome: ChromeSizesV1,
    format: Vec<SlotV1>,
    views: Vec<ViewV1>,
    placements: Vec<PlacedV1>,
    groups: Vec<GroupV1>,
}

/// The reference size of each scope, and only of the scopes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScopeSizesV1 {
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    main: Option<SizeV1>,
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    bottom: Option<SizeV1>,
}

/// The region sizes the composition sets.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChromeSizesV1 {
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    sidebar: Option<RegionSizeV1>,
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    bottom: Option<RegionSizeV1>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegionSizeV1 {
    size: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SlotV1 {
    key: String,
    region: Region,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// A view: its file-local key and the id of its widget type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ViewV1 {
    key: String,
    #[serde(rename = "type")]
    type_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlacedV1 {
    view: String,
    region: Region,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    preferred: SizeV1,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupV1 {
    frame: String,
    members: Vec<String>,
    active: String,
}

fn invalid<T>() -> Result<T, CodecError> {
    refuse(Msg::CompositionsFileInvalid)
}

fn bounded<T>(items: &[T]) -> Result<(), CodecError> {
    if items.len() > MAX_WIDGETS {
        return invalid();
    }
    Ok(())
}

fn number(n: f64, min: f64, max: f64) -> Result<f64, CodecError> {
    if n >= min && n <= max {
        Ok(n)
    } else {
        invalid()
    }
}

/// A positive size of at most `max` on each axis.
fn size(width: f64, height: f64, max: f64) -> Result<Size, CodecError> {
    Ok(Size::new(
        number(width, f64::from_bits(1), max)?,
        number(height, f64::from_bits(1), max)?,
    ))
}

/// A recipe or composition name: non-blank, at most 100 UTF-16 units and no control
/// characters.
pub fn portable_name(value: &str) -> Result<String, CodecError> {
    if value.chars().all(blank_char)
        || name_units(value) > 100
        || value
            .chars()
            .any(|c| matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}'))
    {
        return invalid();
    }
    Ok(value.to_owned())
}

fn distinct<T: PartialEq>(values: &[T]) -> Result<(), CodecError> {
    for (i, v) in values.iter().enumerate() {
        if values[..i].contains(v) {
            return invalid();
        }
    }
    Ok(())
}

fn clearance(cells: &[PortableRect]) -> Result<(), CodecError> {
    for (i, cell) in cells.iter().enumerate() {
        if cells[i + 1..]
            .iter()
            .any(|other| other.region == cell.region && collides(&cell.bounds, &other.bounds))
        {
            return invalid();
        }
    }
    Ok(())
}

/// The scopes, the reference size of each and the chrome sizes, checked.
type Frame = (Vec<Region>, Vec<(Region, Size)>, (Option<f64>, Option<f64>));

fn frame(record: &PortableV1) -> Result<Frame, CodecError> {
    bounded(&record.scopes)?;
    if record.scopes.contains(&Region::Sidebar) {
        return invalid();
    }
    distinct(&record.scopes)?;
    let named = [
        (Region::Main, record.reference.main),
        (Region::Bottom, record.reference.bottom),
    ];
    if named
        .iter()
        .any(|(region, size)| size.is_some() != record.scopes.contains(region))
    {
        return invalid();
    }
    let mut reference = Vec::with_capacity(record.scopes.len());
    for &scope in &record.scopes {
        let found = named
            .iter()
            .find(|(r, _)| *r == scope)
            .and_then(|(_, s)| *s);
        let Some(dims) = found else {
            return invalid();
        };
        reference.push((scope, size(dims.width, dims.height, MAX_COORDINATE)?));
    }
    let mut chrome = (None, None);
    for (part, entry) in [
        (ChromeRegion::Sidebar, &record.chrome.sidebar),
        (ChromeRegion::Bottom, &record.chrome.bottom),
    ] {
        let Some(entry) = entry else { continue };
        if part == ChromeRegion::Bottom && !record.scopes.contains(&Region::Bottom) {
            return invalid();
        }
        let limits = part.limits();
        let value = number(entry.size, limits.min, limits.max)?;
        match part {
            ChromeRegion::Sidebar => chrome.0 = Some(value),
            ChromeRegion::Bottom => chrome.1 = Some(value),
        }
    }
    if record.scopes.is_empty() && chrome.0.is_none() {
        return invalid();
    }
    Ok((record.scopes.clone(), reference, chrome))
}

/// A rectangle inside its scope's reference size: slots fit the reference exactly, a Main
/// placement may extend to the right up to the coordinate limit.
fn rect(
    reference: &[(Region, Size)],
    region: Region,
    (x, y, width, height): (f64, f64, f64, f64),
    slot: bool,
) -> Result<Bounds, CodecError> {
    let Some(limit) = reference
        .iter()
        .find(|(s, _)| *s == region)
        .map(|(_, b)| *b)
    else {
        return invalid();
    };
    let dims = size(width, height, if slot { MAX_COORDINATE } else { MAX_SIZE })?;
    let x = number(x, 0.0, MAX_COORDINATE)?;
    let y = number(y, 0.0, MAX_COORDINATE)?;
    let max_x = if !slot && region == Region::Main {
        MAX_COORDINATE
    } else {
        limit.width
    };
    if x + dims.width > max_x || y + dims.height > limit.height + if slot { 0.0 } else { EPSILON } {
        return invalid();
    }
    Ok(Bounds::new(x, y, dims.width, dims.height))
}

/// The groups of a recipe: frames placed, members known and not placed apart from the frame,
/// no member in two groups and no two views of one type among a group's hidden members.
fn groups(
    record: &PortableV1,
    views: &[(String, String)],
    placed: &[&str],
) -> Result<(Vec<PortableGroup>, Vec<String>), CodecError> {
    let type_of = |key: &str| {
        views
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, t)| t.clone())
    };
    let known = |key: &String| -> Result<String, CodecError> {
        match type_of(key) {
            Some(_) => Ok(key.clone()),
            None => invalid(),
        }
    };
    bounded(&record.groups)?;
    let mut members: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for group in &record.groups {
        let frame = known(&group.frame)?;
        let active = known(&group.active)?;
        bounded(&group.members)?;
        let order = group
            .members
            .iter()
            .map(known)
            .collect::<Result<Vec<_>, _>>()?;
        if order.len() < 2
            || !order.contains(&active)
            || !order.contains(&frame)
            || !placed.contains(&frame.as_str())
        {
            return invalid();
        }
        for key in &order {
            if members.contains(key)
                || (*key != frame
                    && (placed.contains(&key.as_str())
                        || views
                            .iter()
                            .any(|(other, _)| other != key && type_of(other) == type_of(key))))
            {
                return invalid();
            }
            members.push(key.clone());
        }
        out.push(PortableGroup {
            frame,
            members: order,
            active,
        });
    }
    Ok((out, members))
}

/// Checks a recipe record, its kind and version included (a recipe stored inside another
/// document is read with that document). Every refusal is the same message.
pub(crate) fn validate(record: &PortableV1) -> Result<PortableLayout, CodecError> {
    if record.kind != FORMAT.kind || record.version != FORMAT.version {
        return invalid();
    }
    let (scopes, reference, chrome) = frame(record)?;
    bounded(&record.format)?;
    let mut format = Vec::with_capacity(record.format.len());
    for (i, slot) in record.format.iter().enumerate() {
        let key = format!("s{}", i + 1);
        if slot.key != key {
            return invalid();
        }
        let dims = (slot.x, slot.y, slot.width, slot.height);
        format.push(PortableRect {
            key,
            region: slot.region,
            bounds: rect(&reference, slot.region, dims, true)?,
            preferred: None,
        });
    }
    bounded(&record.views)?;
    let mut views: Vec<(String, String)> = Vec::with_capacity(record.views.len());
    for (i, view) in record.views.iter().enumerate() {
        let key = format!("v{}", i + 1);
        if view.key != key || identifier(&view.type_id).is_none() {
            return invalid();
        }
        views.push((key, view.type_id.clone()));
    }
    let type_of = |key: &str| views.iter().rev().find(|(k, _)| k == key).map(|(_, t)| t);
    bounded(&record.placements)?;
    let mut placements = Vec::with_capacity(record.placements.len());
    for p in &record.placements {
        let bounds = rect(&reference, p.region, (p.x, p.y, p.width, p.height), false)?;
        let bottom = reference.iter().find(|(r, _)| *r == Region::Bottom);
        if p.region == Region::Bottom
            && (bounds.y != 0.0 || Some(bounds.height) != bottom.map(|(_, b)| b.height))
        {
            return invalid();
        }
        if type_of(&p.view).is_none() {
            return invalid();
        }
        placements.push(PortableRect {
            key: p.view.clone(),
            region: p.region,
            bounds,
            preferred: Some(size(p.preferred.width, p.preferred.height, MAX_SIZE)?),
        });
    }
    distinct(&placements.iter().map(|p| p.key.clone()).collect::<Vec<_>>())?;
    distinct(
        &placements
            .iter()
            .map(|p| (p.region, type_of(&p.key).cloned()))
            .collect::<Vec<_>>(),
    )?;
    clearance(&placements)?;
    clearance(&format)?;
    let placed: Vec<&str> = placements.iter().map(|p| p.key.as_str()).collect();
    let (groups, members) = groups(record, &views, &placed)?;
    if views
        .iter()
        .any(|(k, _)| !placed.contains(&k.as_str()) && !members.contains(k))
        || (record.mode == CompositionMode::Format && !views.is_empty())
    {
        return invalid();
    }
    let recipe = PortableLayout {
        name: portable_name(&record.name)?,
        mode: record.mode,
        scopes,
        reference,
        chrome,
        format,
        views,
        placements,
        groups,
    };
    if serialize_portable_layout(&recipe).len() > COMPOSITION_BYTES {
        return invalid();
    }
    Ok(recipe)
}

/// The record of a recipe.
pub(crate) fn record(recipe: &PortableLayout) -> PortableV1 {
    let size_of = |region: Region| {
        recipe
            .reference
            .iter()
            .find(|(r, _)| *r == region)
            .map(|(_, s)| SizeV1::from(*s))
    };
    let region_size = |size: Option<f64>| size.map(|size| RegionSizeV1 { size });
    PortableV1 {
        kind: FORMAT.kind.to_owned(),
        version: FORMAT.version,
        name: recipe.name.clone(),
        mode: recipe.mode,
        scopes: recipe.scopes.clone(),
        reference: ScopeSizesV1 {
            main: size_of(Region::Main),
            bottom: size_of(Region::Bottom),
        },
        chrome: ChromeSizesV1 {
            sidebar: region_size(recipe.chrome.0),
            bottom: region_size(recipe.chrome.1),
        },
        format: recipe
            .format
            .iter()
            .map(|slot| SlotV1 {
                key: slot.key.clone(),
                region: slot.region,
                x: slot.bounds.x,
                y: slot.bounds.y,
                width: slot.bounds.width,
                height: slot.bounds.height,
            })
            .collect(),
        views: recipe
            .views
            .iter()
            .map(|(key, type_id)| ViewV1 {
                key: key.clone(),
                type_id: type_id.clone(),
            })
            .collect(),
        placements: recipe
            .placements
            .iter()
            .map(|p| PlacedV1 {
                view: p.key.clone(),
                region: p.region,
                x: p.bounds.x,
                y: p.bounds.y,
                width: p.bounds.width,
                height: p.bounds.height,
                preferred: SizeV1::from(p.preferred.unwrap_or_default()),
            })
            .collect(),
        groups: recipe
            .groups
            .iter()
            .map(|g| GroupV1 {
                frame: g.frame.clone(),
                members: g.members.clone(),
                active: g.active.clone(),
            })
            .collect(),
    }
}

/// The record of a saved composition as a recipe: its views keyed `v1…` in order and its
/// slots keyed `s1…`. `None` when a placement or a group names a view the composition does
/// not hold.
pub(crate) fn composition_record(saved: &Composition) -> Option<PortableV1> {
    let key = |id: &str| {
        saved
            .views
            .iter()
            .position(|v| v.id == id)
            .map(|i| format!("v{}", i + 1))
    };
    let side = saved.chrome.and_then(|c| c.sidebar).and_then(|e| e.size);
    let bottom = saved.chrome.and_then(|c| c.bottom).and_then(|e| e.size);
    let bottom = bottom.filter(|_| saved.scopes.contains(&Region::Bottom));
    let size_of = |region: Region| {
        saved
            .scopes
            .contains(&region)
            .then(|| SizeV1::from(*saved.reference.get(region)))
    };
    let placements = saved
        .placements
        .iter()
        .map(|p| {
            Some(PlacedV1 {
                view: key(&p.id)?,
                region: p.region,
                x: p.x,
                y: p.y,
                width: p.width,
                height: p.height,
                preferred: SizeV1::from(p.preferred),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let groups = saved
        .groups
        .as_ref()
        .map_or(&[][..], |g| &g.entries[..])
        .iter()
        .map(|group| {
            Some(GroupV1 {
                frame: key(&group.frame_id)?,
                members: group
                    .members
                    .iter()
                    .map(|m| key(m))
                    .collect::<Option<Vec<_>>>()?,
                active: key(&group.active)?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(PortableV1 {
        kind: FORMAT.kind.to_owned(),
        version: FORMAT.version,
        name: saved.name.clone(),
        mode: saved.mode,
        scopes: saved.scopes.clone(),
        reference: ScopeSizesV1 {
            main: size_of(Region::Main),
            bottom: size_of(Region::Bottom),
        },
        chrome: ChromeSizesV1 {
            sidebar: side.map(|size| RegionSizeV1 { size }),
            bottom: bottom.map(|size| RegionSizeV1 { size }),
        },
        format: saved
            .format
            .iter()
            .enumerate()
            .map(|(i, slot)| SlotV1 {
                key: format!("s{}", i + 1),
                region: slot.region,
                x: slot.x,
                y: slot.y,
                width: slot.width,
                height: slot.height,
            })
            .collect(),
        views: saved
            .views
            .iter()
            .enumerate()
            .map(|(i, view)| ViewV1 {
                key: format!("v{}", i + 1),
                type_id: view.type_id.clone(),
            })
            .collect(),
        placements,
        groups,
    })
}

/// A library record holding an inert recipe.
pub fn stored_portable_composition(
    id: &str,
    name: &str,
    portable: PortableLayout,
) -> Result<Composition, CodecError> {
    let name = portable_name(name)?;
    let mut reference = RECIPE_REFERENCE;
    for (region, size) in &portable.reference {
        *reference.get_mut(*region) = *size;
    }
    Ok(Composition {
        id: id.to_owned(),
        name,
        system: false,
        scopes: portable.scopes.clone(),
        reference,
        placements: Vec::new(),
        views: Vec::new(),
        mode: portable.mode,
        format: portable
            .format
            .iter()
            .map(|slot| FormatSlot {
                id: slot.key.clone(),
                region: slot.region,
                x: slot.bounds.x,
                y: slot.bounds.y,
                width: slot.bounds.width,
                height: slot.bounds.height,
            })
            .collect(),
        chrome: Some(ChromePatch {
            sidebar: portable.chrome.0.map(|size| ChromePatchEntry {
                size: Some(size),
                visible: None,
            }),
            bottom: portable.chrome.1.map(|size| ChromePatchEntry {
                size: Some(size),
                visible: None,
            }),
        }),
        groups: None,
        portable: Some(portable),
    })
}

/// A recipe file's text: version 1 of the format ([`stored::read`]), then [`validate`].
pub fn parse_portable_text(text: &str) -> Result<PortableLayout, CodecError> {
    let record: PortableV1 = stored::read(text, &FORMAT)
        .map_err(|_| CodecError::Refused(Msg::CompositionsFileInvalid))?;
    validate(&record)
}

/// The file bytes of a recipe.
pub fn serialize_portable_layout(recipe: &PortableLayout) -> String {
    stored::write(&record(recipe)).unwrap_or_default()
}

#[cfg(test)]
mod tests;
