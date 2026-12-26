//! The workbench document's checks (`workbench.json`, the records of [`super::stored`]):
//! the layout against the registry's declarations, the organization's ids, limits and
//! cross-references. Registry declarations stay authoritative: a document cannot grant
//! capabilities or invent widget types. A type that nobody contributes keeps its widget's place
//! ([`read_workbench`]) and gives it nothing else.
use std::collections::BTreeMap;

use super::chrome::{check_chrome, check_patch, default_chrome};
use super::groups::{check_groups, groups_of, validate_groups};
use super::model::{
    BAR_ICONS, Composition, CompositionMode, FormatSlot, HOME, Organization, Positions, UserBar,
    View, WidgetGroups, WorkbenchSnapshot, active_parts, constraints_for_views, limits,
};
use super::names::{blank_char, name_len};
use super::portable::{stored_portable_composition, validate as validate_portable};
use super::presentations::{
    Presentation, Presentations, presentations_of, validate_presentation_edges,
};
use super::records::{
    BarV1, CompositionV1, FORMAT, FormatSlotV1, SavedV1, ViewV1, WorkbenchV1, document, identifier,
};
use super::registry::{Presence, Registry};
use super::widgets::{Held, derive};
use crate::freeform::schema::reject;
use crate::freeform::{
    CodecError, Layout, PlacementV1, ReferencesV1, check_layout, constraint_in_region,
};
use crate::layout::policy::{MAX_COORDINATE, MAX_WIDGETS};
use crate::layout::{Bounds, Placement, Region, collides};
use crate::stored;

const SYSTEM_COMPOSITIONS: [&str; 3] = ["system:default", "system:focus", "system:balanced"];

fn bounded<T>(items: &[T], cap: usize) -> Result<(), CodecError> {
    if items.len() > cap {
        return reject("Invalid bounded list");
    }
    Ok(())
}

fn name(value: &str) -> Result<String, CodecError> {
    if value.chars().all(blank_char) || name_len(value) > 100 {
        return reject("Invalid name");
    }
    Ok(value.to_owned())
}

fn unique<T>(items: Vec<T>, key: impl Fn(&T) -> &str) -> Result<Vec<T>, CodecError> {
    for (i, item) in items.iter().enumerate() {
        if items[..i].iter().any(|other| key(other) == key(item)) {
            return reject("Duplicate identity");
        }
    }
    Ok(items)
}

/// Distinct ids, at most `cap`.
fn strings(values: Vec<String>, cap: usize) -> Result<Vec<String>, CodecError> {
    bounded(&values, cap)?;
    if values.iter().any(|v| identifier(v).is_none()) {
        return reject("Invalid identity");
    }
    unique(values, |s| s.as_str())
}

/// Views of registered types, each with an id of its own: its type's fixture or
/// `<type>:view:…`.
fn check_views(records: Vec<ViewV1>, registry: &Registry) -> Result<Vec<View>, CodecError> {
    bounded(&records, MAX_WIDGETS)?;
    let mut views = Vec::with_capacity(records.len());
    for record in records {
        let t = registry.get(&record.type_id);
        let (Some(id), Some(t)) = (identifier(&record.id), t) else {
            return reject("Unknown widget owner/model/view");
        };
        let qualified = id.starts_with(&format!("{}:view:", t.id));
        if t.fixture.as_deref() != Some(id) && !qualified {
            return reject("Wrong host view identity");
        }
        views.push(View::new(id, &t.id));
    }
    unique(views, |v| v.id.as_str())
}

fn check_bar(record: BarV1, registry: &Registry) -> Result<UserBar, CodecError> {
    if !BAR_ICONS.contains(&record.icon.as_str()) || identifier(&record.id).is_none() {
        return reject("Invalid bar");
    }
    let members = strings(record.members, MAX_WIDGETS)?;
    if members.iter().any(|m| {
        !registry
            .get(m)
            .is_some_and(|t| t.constraint.allows(Region::Sidebar))
    }) {
        return reject("Invalid Sidebar membership");
    }
    if record.positions.len() > MAX_WIDGETS {
        return reject("Invalid bar geometry");
    }
    let mut positions = Positions::new();
    for p in record.positions {
        if !members.contains(&p.type_id)
            || positions.get(&p.type_id).is_some()
            || !(0.0..=MAX_COORDINATE).contains(&p.y)
        {
            return reject("Invalid bar geometry");
        }
        positions.set(&p.type_id, p.y);
    }
    Ok(UserBar {
        id: record.id,
        name: name(&record.name)?,
        user_named: record.user_named,
        icon: record.icon,
        archived: record.archived,
        members,
        positions,
    })
}

/// Bars: Home first and active, at most [`limits::ACTIVE_BARS`] other active ones.
fn check_bars(records: Vec<BarV1>, registry: &Registry) -> Result<Vec<UserBar>, CodecError> {
    bounded(&records, limits::SAVED_BARS + 1)?;
    let bars = records
        .into_iter()
        .map(|record| check_bar(record, registry))
        .collect::<Result<Vec<_>, _>>()?;
    let bars = unique(bars, |b| b.id.as_str())?;
    if bars.first().is_none_or(|b| b.id != HOME || b.archived)
        || bars.iter().filter(|b| !b.archived && b.id != HOME).count() > limits::ACTIVE_BARS
    {
        return reject("Protected Home or bar cap");
    }
    Ok(bars)
}

/// The placements of a document: the ordinary ones are checked together (clearance among
/// them); the Normal seed of an active Main panel is checked alone, against an unbounded Main
/// height, since it does not constrain the visible scene. Then every view is placed at most
/// once, a presence rule holds per type, and each bar's Sidebar members are present and clear.
fn check_document(
    reference: &ReferencesV1,
    raw: &[PlacementV1],
    views: &[View],
    registry: &Registry,
    bars: Option<&[UserBar]>,
    presentations: Option<&Presentations>,
    groups: Option<&WidgetGroups>,
) -> Result<Layout, CodecError> {
    let constraints = constraints_for_views(views, groups, registry);
    let panels: Vec<&str> = presentations
        .map(|p| {
            p.entries
                .iter()
                .filter(|e| e.presentation != Presentation::Normal)
                .map(|e| e.view_id.as_str())
                .collect()
        })
        .unwrap_or_default();
    let dormant = |p: &PlacementV1| p.region == Region::Main && panels.contains(&p.id.as_str());
    let ordinary: Vec<PlacementV1> = raw.iter().filter(|p| !dormant(p)).cloned().collect();
    let ordinary_count = ordinary.len();
    let sidebar_pairs = bars.is_some();
    let mut layout = check_layout(reference, &ordinary, &constraints, |a, b| {
        !sidebar_pairs || a.region != Region::Sidebar || b.region != Region::Sidebar
    })?;
    if raw.len() > MAX_WIDGETS {
        return reject("Duplicate panel identity");
    }
    let mut unbounded = *reference;
    unbounded.main.height = MAX_COORDINATE;
    let mut seeds: Vec<Placement> = Vec::new();
    for p in raw.iter().filter(|p| dormant(p)) {
        let parsed = check_layout(&unbounded, std::slice::from_ref(p), &constraints, |_, _| {
            true
        })?;
        seeds.extend(parsed.placements);
    }
    let all: Vec<Placement> = layout.placements.iter().chain(&seeds).cloned().collect();
    let mut distinct: Vec<&str> = Vec::new();
    for p in &all {
        if !distinct.contains(&p.id.as_str()) {
            distinct.push(&p.id);
        }
    }
    if ordinary_count + seeds.len() > MAX_WIDGETS || distinct.len() != raw.len() {
        return reject("Duplicate panel identity");
    }
    layout.placements = raw
        .iter()
        .map(|p| {
            all.iter()
                .find(|q| q.id == p.id)
                .cloned()
                .expect("every placement was checked")
        })
        .collect();
    check_presence(&layout.placements, views, registry)?;
    if let Some(bars) = bars {
        check_bar_members(&layout.placements, views, bars, groups)?;
    }
    Ok(layout)
}

/// A single-view type is placed once; a multi-area type once per region.
fn check_presence(
    placements: &[Placement],
    views: &[View],
    registry: &Registry,
) -> Result<(), CodecError> {
    let mut used: Vec<String> = Vec::new();
    for placement in placements {
        let view = views
            .iter()
            .find(|v| v.id == placement.id)
            .expect("checked placements have views");
        let t = registry
            .get(&view.type_id)
            .expect("checked views have types");
        let key = match t.presence {
            Presence::SingleView => t.id.clone(),
            Presence::MultipleAreas => {
                format!("{}:{}", t.id, placement.region.as_str())
            }
        };
        if used.contains(&key) {
            return reject("Occupied widget presence");
        }
        used.push(key);
    }
    Ok(())
}

/// Every member of every bar is in the Sidebar (alone or in a tab group), and each bar's
/// stack keeps its clearance within the coordinate limit.
fn check_bar_members(
    placements: &[Placement],
    views: &[View],
    bars: &[UserBar],
    groups: Option<&WidgetGroups>,
) -> Result<(), CodecError> {
    for bar in bars {
        let present = |type_id: &str| {
            views.iter().any(|view| {
                view.type_id == type_id
                    && placements.iter().any(|p| {
                        p.region == Region::Sidebar
                            && (p.id == view.id
                                || groups.is_some_and(|g| {
                                    g.entries.iter().any(|group| {
                                        group.frame_id == p.id && group.members.contains(&view.id)
                                    })
                                }))
                    })
            })
        };
        if bar.members.iter().any(|t| !present(t)) {
            return reject("Missing Sidebar membership view");
        }
        let sidebar: Vec<Placement> = active_parts(placements, views, Some(bar), false)
            .into_iter()
            .filter(|p| p.region == Region::Sidebar)
            .collect();
        for (i, p) in sidebar.iter().enumerate() {
            if p.y + p.height > MAX_COORDINATE
                || sidebar[i + 1..]
                    .iter()
                    .any(|q| collides(&p.bounds(), &q.bounds()))
            {
                return reject("Invalid bar clearance");
            }
        }
    }
    Ok(())
}

/// Format slots: distinct ids, in the composition's scopes, inside the reference sizes and
/// not overlapping.
fn check_format(
    records: Vec<FormatSlotV1>,
    scopes: &[Region],
    reference: &crate::layout::References,
) -> Result<Vec<FormatSlot>, CodecError> {
    bounded(&records, MAX_WIDGETS)?;
    let mut format = Vec::with_capacity(records.len());
    for slot in records {
        let r = reference.get(slot.region);
        if identifier(&slot.id).is_none()
            || !scopes.contains(&slot.region)
            || slot.x < 0.0
            || slot.y < 0.0
            || slot.width <= 0.0
            || slot.height <= 0.0
            || slot.x + slot.width > r.width
            || slot.y + slot.height > r.height
        {
            return reject("Invalid format geometry");
        }
        format.push(FormatSlot {
            id: slot.id,
            region: slot.region,
            x: slot.x,
            y: slot.y,
            width: slot.width,
            height: slot.height,
        });
    }
    let format = unique(format, |s| s.id.as_str())?;
    for (i, slot) in format.iter().enumerate() {
        let a = Bounds::new(slot.x, slot.y, slot.width, slot.height);
        if format[i + 1..].iter().any(|other| {
            slot.region == other.region
                && collides(
                    &a,
                    &Bounds::new(other.x, other.y, other.width, other.height),
                )
        }) {
            return reject("Overlapping format slots");
        }
    }
    Ok(format)
}

fn check_saved(
    id: &str,
    composition_name: &str,
    saved: SavedV1,
    registry: &Registry,
) -> Result<Composition, CodecError> {
    let saved_views = check_views(saved.views, registry)?;
    bounded(&saved.scopes, 3)?;
    let scopes = unique(saved.scopes, |r| r.as_str())?;
    let chrome = saved.chrome.as_ref().map(check_patch).transpose()?;
    if (scopes.is_empty() && chrome.is_none_or(|c| c.sidebar.is_none() && c.bottom.is_none()))
        || scopes.contains(&Region::Sidebar)
    {
        return reject("Invalid composition scopes");
    }
    let saved_groups = saved.groups.map(groups_of);
    if let Some(groups) = &saved_groups {
        check_groups(groups, &saved_views, registry)?;
    }
    let layout = check_document(
        &saved.reference,
        &saved.placements,
        &saved_views,
        registry,
        None,
        None,
        saved_groups.as_ref(),
    )?;
    if let Some(groups) = &saved_groups
        && !groups.entries.is_empty()
        && (saved.mode == CompositionMode::Format
            || groups.entries.iter().any(|g| {
                !layout
                    .placements
                    .iter()
                    .any(|p| p.id == g.frame_id && scopes.contains(&p.region))
            }))
    {
        return reject("Invalid scoped tab group");
    }
    let probe = WorkbenchSnapshot {
        reference: layout.reference,
        placements: layout.placements.clone(),
        organization: Organization {
            views: saved_views.clone(),
            bars: Vec::new(),
            active_bar: String::new(),
            compositions: Vec::new(),
            favorites: Vec::new(),
            default_composition: None,
            chrome: default_chrome(),
            presentations: Presentations::default(),
            groups: saved_groups.clone(),
            composition_order: None,
        },
    };
    validate_groups(&probe, registry)?;
    if layout
        .placements
        .iter()
        .any(|p| !scopes.contains(&p.region))
    {
        return reject("Invalid scoped placement");
    }
    let format = check_format(saved.format, &scopes, &layout.reference)?;
    if saved.mode == CompositionMode::Format
        && (!layout.placements.is_empty() || !saved_views.is_empty())
    {
        return reject("Format cannot restore executable widget references");
    }
    Ok(Composition {
        id: id.to_owned(),
        name: name(composition_name)?,
        system: false,
        scopes,
        reference: layout.reference,
        placements: layout.placements,
        views: saved_views,
        mode: saved.mode,
        format,
        chrome,
        groups: saved_groups,
        portable: None,
    })
}

/// A library composition: a `composition:…` id and either a saved arrangement or a recipe.
fn check_composition(
    record: CompositionV1,
    registry: &Registry,
) -> Result<Composition, CodecError> {
    let id = identifier(&record.id)
        .filter(|id| id.starts_with("composition:") && id.len() > 12)
        .map(str::to_owned);
    match (id, record.saved, record.portable) {
        (Some(id), None, Some(recipe)) => {
            let n = name(&record.name)?;
            stored_portable_composition(&id, &n, validate_portable(&recipe)?)
        }
        (Some(id), Some(saved), None) => check_saved(&id, &record.name, saved, registry),
        _ => reject("Invalid saved composition"),
    }
}

/// `id` as the window writes it into the ids of the elements it draws: letters lowercased and
/// digits kept, every other run of characters one hyphen.
pub fn drawn_id(id: &str) -> String {
    let words = id.split(|c: char| !c.is_ascii_alphanumeric());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    words.join("-").to_ascii_lowercase()
}

/// Two ids that are drawn as one would share the frame, the grip and the question before a
/// removal: with one of a type that nobody contributes, the file's own choice, the document is
/// refused. What the contributors name is theirs to keep apart.
fn check_drawn_ids(data: &WorkbenchV1, registry: &Registry) -> Result<(), CodecError> {
    let org = &data.organization;
    let saved = org.compositions.iter().filter_map(|c| c.saved.as_ref());
    let views = org.views.iter().chain(saved.flat_map(|s| &s.views));
    let known = |type_id: &str| registry.contributed(type_id).is_some();
    let contributed = registry.types().iter().map(|t| t.id.as_str());
    let mut types: BTreeMap<String, &str> = contributed.map(|id| (drawn_id(id), id)).collect();
    let mut drawn: BTreeMap<String, &ViewV1> = BTreeMap::new();
    for view in views {
        let (id, type_id) = (view.id.as_str(), view.type_id.as_str());
        if !known(type_id) && *types.entry(drawn_id(type_id)).or_insert(type_id) != type_id {
            return reject("Ambiguous widget owner/model/view");
        }
        let first = *drawn.entry(drawn_id(id)).or_insert(view);
        if first.id != id && !(known(type_id) && known(&first.type_id)) {
            return reject("Ambiguous widget owner/model/view");
        }
    }
    Ok(())
}

/// Reads a stored workbench document that can have widgets of types that nobody contributes now:
/// the document, and the registry that holds them with their places and those of `held`, the
/// documents that the caller keeps ([`derive`]).
pub fn read_workbench(
    raw: &str,
    contributed: &Registry,
    mut held: Held,
) -> Result<(WorkbenchSnapshot, Registry), CodecError> {
    let data: WorkbenchV1 = stored::read(raw, &FORMAT)?;
    held.record(&data);
    let registry = derive(contributed, &held);
    check_drawn_ids(&data, &registry)?;
    Ok((check_workbench(data, &registry)?, registry))
}

/// Reads a stored workbench document ([`stored::read`]) and checks it against `registry` as it is:
/// a type that it does not hold is refused. Rejections carry a fixed message.
pub fn parse_workbench(raw: &str, registry: &Registry) -> Result<WorkbenchSnapshot, CodecError> {
    check_workbench(stored::read(raw, &FORMAT)?, registry)
}

fn check_workbench(
    data: WorkbenchV1,
    registry: &Registry,
) -> Result<WorkbenchSnapshot, CodecError> {
    let source = data.organization;
    let views = check_views(source.views, registry)?;
    let bars = check_bars(source.bars, registry)?;
    let presentations = presentations_of(source.presentations, &views, registry)?;
    let groups = source.groups.map(groups_of);
    if let Some(groups) = &groups {
        check_groups(groups, &views, registry)?;
    }
    let layout = check_document(
        &data.layout.reference,
        &data.layout.placements,
        &views,
        registry,
        Some(&bars),
        Some(&presentations),
        groups.as_ref(),
    )?;
    if !bars
        .iter()
        .any(|b| b.id == source.active_bar && !b.archived)
    {
        return reject("Invalid active bar");
    }
    bounded(&source.compositions, limits::COMPOSITIONS)?;
    let compositions = source
        .compositions
        .into_iter()
        .map(|item| check_composition(item, registry))
        .collect::<Result<Vec<_>, _>>()?;
    let compositions = unique(compositions, |c| c.id.as_str())?;
    let favorites = strings(source.favorites, limits::FAVORITES)?;
    let known =
        |id: &str| SYSTEM_COMPOSITIONS.contains(&id) || compositions.iter().any(|c| c.id == id);
    if source
        .default_composition
        .as_ref()
        .is_some_and(|d| !favorites.contains(d))
        || favorites.iter().any(|f| !known(f))
    {
        return reject("Invalid favorite/default");
    }
    let chrome = check_chrome(&source.chrome)?;
    let composition_order = match source.composition_order {
        None => None,
        Some(order) => {
            let order = strings(order, limits::COMPOSITIONS + 3)?;
            if order.iter().any(|id| !known(id)) {
                return reject("Invalid composition order");
            }
            Some(order)
        }
    };
    let result = WorkbenchSnapshot {
        reference: layout.reference,
        placements: layout.placements,
        organization: Organization {
            views,
            bars,
            active_bar: source.active_bar,
            compositions,
            favorites,
            default_composition: source.default_composition,
            chrome,
            presentations,
            groups,
            composition_order,
        },
    };
    validate_presentation_edges(&result)?;
    validate_groups(&result, registry)?;
    Ok(result)
}

/// The document's bytes: the Sidebar's reference width follows its widest member minimum
/// and its height the stack; the result is checked by [`parse_workbench`] before it is
/// returned.
pub fn serialize_workbench(
    snapshot: &WorkbenchSnapshot,
    registry: &Registry,
) -> Result<String, CodecError> {
    let sidebar: Vec<&Placement> = snapshot
        .placements
        .iter()
        .filter(|p| p.region == Region::Sidebar)
        .collect();
    let mut minima = Vec::with_capacity(sidebar.len());
    for p in &sidebar {
        let t = snapshot.type_of(&p.id).and_then(|t| registry.get(t));
        let Some(t) = t else {
            // A placement without a registered view is rejected.
            return reject("Invalid snapshot");
        };
        minima.push(
            constraint_in_region(&t.constraint, Region::Sidebar)
                .min
                .width,
        );
    }
    let sidebar_width = minima
        .into_iter()
        .fold(snapshot.reference.sidebar.width, f64::max);
    let sidebar_height = sidebar
        .iter()
        .fold(snapshot.reference.sidebar.height, |h, p| {
            h.max(p.y + p.height)
        });
    let mut reference = snapshot.reference;
    reference.sidebar = crate::layout::Size::new(sidebar_width, sidebar_height);
    let placements: Vec<Placement> = snapshot
        .placements
        .iter()
        .map(|p| {
            let mut p = p.clone();
            if p.region == Region::Sidebar {
                p.width = sidebar_width;
            }
            p
        })
        .collect();
    let raw = stored::write(&document(snapshot, &reference, &placements))?;
    parse_workbench(&raw, registry)?;
    Ok(raw)
}
