//! Library operations on portable recipes: export a saved
//! composition, import a recipe as a new inert record, list its widget dependencies and
//! resolve them against local views before the widgets are applied.
use std::collections::HashSet;

use geppio_i18n::{Msg, Text, TextArg};

use super::compositions::{ApplyMode, apply_composition};
use super::groups::{check_groups, validate_groups};
use super::model::{
    Composition, View, WidgetGroup, WidgetGroups, WorkbenchSnapshot, group_constraint, limits,
    model_id, surface_placements,
};
use super::names::{blank_char, reserved_names};
use super::portable::{
    PortableLayout, composition_record, portable_name, record, stored_portable_composition,
    validate,
};
use super::presentations::{Presentation, presentation_of};
use super::registry::{Presence, Registry};
use crate::freeform::schema::refuse;
use crate::freeform::{CodecError, constraint_in_region, region_label};
use crate::layout::{Placement, Size};

/// The recipe of a saved composition. A file for other computers names GeppIO's own widgets alone:
/// a composition with a plugin's widget, or with one that nobody contributes, is refused.
pub fn export_portable_composition(
    saved: &Composition,
    registry: &Registry,
) -> Result<PortableLayout, CodecError> {
    if saved.system {
        return refuse(Msg::CompositionsExportSavedOnly);
    }
    if let Some(recipe) = &saved.portable {
        let renamed = PortableLayout {
            name: saved.name.clone(),
            ..recipe.clone()
        };
        return validate(&record(&renamed));
    }
    for view in &saved.views {
        match registry.own(&view.type_id) {
            Some(t) if t.fixture.is_none() => {}
            _ => return refuse(Msg::CompositionsExportUnavailableWidget),
        }
    }
    match composition_record(saved) {
        Some(recipe) => validate(&recipe),
        None => refuse(Msg::CompositionsFileInvalid),
    }
}

/// The first `chars` characters of `value` (all of it when shorter).
fn char_prefix(value: &str, chars: usize) -> String {
    value.chars().take(chars).collect()
}

/// A recipe added to the library as a new inert record. The
/// name gains " (2)", " (3)"… until it differs, ignoring case, from every saved name and from
/// the built-in compositions' names in every interface language.
/// `id` is the new identity (`composition:<uuid>`).
pub fn import_portable_composition(
    source: &WorkbenchSnapshot,
    input: &PortableLayout,
    requested_name: &str,
    id: &str,
) -> Result<Composition, CodecError> {
    if source.organization.compositions.len() >= limits::COMPOSITIONS {
        return refuse(Msg::CompositionsLimitReached);
    }
    let names: HashSet<String> = reserved_names()
        .into_iter()
        .chain(
            source
                .organization
                .compositions
                .iter()
                .map(|c| c.name.to_lowercase()),
        )
        .collect();
    let base = portable_name(requested_name.trim_matches(blank_char))?;
    let mut name = base.clone();
    let mut i = 2;
    while names.contains(&name.to_lowercase()) {
        let suffix = format!(" ({i})");
        name = char_prefix(&base, 100usize.saturating_sub(suffix.len())) + &suffix;
        i += 1;
    }
    stored_portable_composition(id, &name, validate(&record(input))?)
}

/// A local view a recipe view can bind to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortableCandidate {
    /// Local view identity.
    pub id: String,
    /// "{title} · {region} · {n}".
    pub label: Text,
}

/// One recipe view and how it can be satisfied (`PortableDependency`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortableDependency {
    /// Recipe view key.
    pub key: String,
    /// Widget title, or the heading of every widget that is not GeppIO's own: what the file
    /// calls it is not shown.
    pub label: TextArg,
    /// Compatible local views.
    pub candidates: Vec<PortableCandidate>,
    /// Why the dependency cannot be satisfied, if it cannot.
    pub reason: Option<Msg>,
}

/// The widget dependencies of a portable record. Only GeppIO's own widgets can satisfy one.
pub fn portable_dependencies(
    source: &WorkbenchSnapshot,
    registry: &Registry,
    item: &Composition,
) -> Vec<PortableDependency> {
    let Some(recipe) = &item.portable else {
        return Vec::new();
    };
    let placements = surface_placements(source);
    let mut dependencies: Vec<PortableDependency> = recipe
        .views
        .iter()
        .map(|(key, entry)| {
            let id = entry.clone();
            let t = registry.own(&id);
            let label = t.map_or(Msg::WidgetsUnavailable.into(), |t| t.title.clone());
            let mut dependency = PortableDependency {
                key: key.clone(),
                label: label.clone(),
                candidates: Vec::new(),
                reason: None,
            };
            let group = recipe.groups.iter().find(|g| g.members.contains(key));
            let frame_key = group.map_or(key.as_str(), |g| g.frame.as_str());
            let Some(frame) = recipe.placements.iter().find(|p| p.key == frame_key) else {
                dependency.reason = Some(Msg::CompositionsDependencyIncompatible);
                return dependency;
            };
            let region = frame.region;
            let Some(t) = t else {
                dependency.reason = Some(Msg::CompositionsDependencyUnavailable);
                return dependency;
            };
            if t.presence == Presence::SingleView
                && recipe
                    .views
                    .iter()
                    .any(|(other, r)| other != key && *r == id)
            {
                dependency.reason = Some(Msg::CompositionsDependencySinglePresentation);
                return dependency;
            }
            if !t.constraint.allows(region)
                || group.is_some_and(|g| !t.tab_member || (g.frame == *key && !t.tab_host))
            {
                dependency.reason = Some(Msg::CompositionsDependencyIncompatible);
                return dependency;
            }
            let member_types: Option<Vec<String>> = group.map(|g| {
                g.members
                    .iter()
                    .map(|m| {
                        recipe
                            .views
                            .iter()
                            .find(|(k, _)| k == m)
                            .map_or_else(String::new, |(_, r)| r.clone())
                    })
                    .collect()
            });
            let constraint = match &member_types {
                Some(types) if types.iter().all(|t| registry.own(t).is_some()) => {
                    let refs: Vec<&str> = types.iter().map(String::as_str).collect();
                    group_constraint(&refs, registry)
                }
                _ => t.constraint.clone(),
            };
            let limits = constraint_in_region(&constraint, region);
            let (min, max) = (limits.min, limits.max);
            let size = Size::new(frame.bounds.width, frame.bounds.height);
            if [size, frame.preferred.unwrap_or(size)].iter().any(|s| {
                s.width < min.width
                    || s.height < min.height
                    || s.width > max.width
                    || s.height > max.height
            }) {
                dependency.reason = Some(Msg::CompositionsDependencyGeometry);
                return dependency;
            }
            let model = model_id(&id);
            let instances: Vec<&View> = source
                .organization
                .views
                .iter()
                .filter(|v| v.type_id == id && v.model_id == model)
                .collect();
            let omitted: Vec<&str> = instances
                .iter()
                .filter(|v| {
                    placements
                        .iter()
                        .any(|p| p.id == v.id && !item.scopes.contains(&p.region))
                })
                .map(|v| v.id.as_str())
                .collect();
            if !omitted.is_empty() && t.presence == Presence::SingleView {
                dependency.reason = Some(Msg::CompositionsDependencyOutside);
                return dependency;
            }
            for view in instances {
                if omitted.contains(&view.id.as_str())
                    || (presentation_of(source, &view.id) != Presentation::Normal
                        && group.is_some())
                {
                    continue;
                }
                let place = placements
                    .iter()
                    .find(|p| p.id == view.id)
                    .map_or(Msg::CompositionsNoPosition, |p| region_label(p.region));
                let n = dependency.candidates.len() + 1;
                dependency.candidates.push(PortableCandidate {
                    id: view.id.clone(),
                    label: Text::new(Msg::CompositionsCandidateLabel)
                        .arg(label.clone())
                        .arg(place)
                        .arg(n),
                });
            }
            if dependency.candidates.is_empty() {
                dependency.reason = Some(Msg::CompositionsDependencyNoInstance);
            }
            dependency
        })
        .collect();
    // There are at most two placements for a public type (one per portable region). If both
    // can only use the same presentation, a complete binding is impossible.
    let unique: Vec<(usize, String)> = dependencies
        .iter()
        .enumerate()
        .filter(|(_, d)| d.candidates.len() == 1)
        .map(|(i, d)| (i, d.candidates[0].id.clone()))
        .collect();
    for (i, id) in &unique {
        if unique.iter().any(|(j, other)| j != i && other == id) {
            dependencies[*i].reason = Some(Msg::CompositionsDependencyDistinct);
        }
    }
    dependencies
}

/// A local application candidate, only after every binding is resolved together. `choices` maps recipe view keys to chosen local views;
/// `group_id` draws the identity of a group that does not exist yet.
pub fn resolve_portable_widgets(
    source: &WorkbenchSnapshot,
    registry: &Registry,
    item: &Composition,
    choices: &[(String, String)],
    group_id: &mut dyn FnMut() -> String,
) -> Option<Composition> {
    let recipe = item.portable.as_ref()?;
    if recipe.mode != super::model::CompositionMode::FormatWidgets || recipe.views.is_empty() {
        return None;
    }
    let refs = portable_dependencies(source, registry, item);
    if choices
        .iter()
        .any(|(key, _)| !refs.iter().any(|r| r.key == *key))
    {
        return None;
    }
    let mut bindings: Vec<(String, View)> = Vec::with_capacity(refs.len());
    for r in &refs {
        let chosen = choices
            .iter()
            .rev()
            .find(|(key, _)| *key == r.key)
            .map(|(_, id)| id.clone())
            .or_else(|| (r.candidates.len() == 1).then(|| r.candidates[0].id.clone()));
        let id = chosen.filter(|id| !id.is_empty())?;
        if r.reason.is_some()
            || bindings.iter().any(|(_, v)| v.id == id)
            || !r.candidates.iter().any(|c| c.id == id)
        {
            return None;
        }
        let view = source.organization.views.iter().find(|v| v.id == id)?;
        bindings.push((r.key.clone(), view.clone()));
    }
    let local = |key: &str| {
        bindings
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.id.clone())
    };
    let mut groups = Vec::with_capacity(recipe.groups.len());
    for group in &recipe.groups {
        let frame_id = local(&group.frame)?;
        let members = group
            .members
            .iter()
            .map(|m| local(m))
            .collect::<Option<Vec<_>>>()?;
        let existing = source
            .organization
            .groups
            .as_ref()
            .and_then(|g| g.entries.iter().find(|e| e.frame_id == frame_id))
            .map(|e| e.id.clone());
        groups.push(WidgetGroup {
            id: existing.unwrap_or_else(&mut *group_id),
            frame_id,
            members,
            active: local(&group.active)?,
        });
    }
    let placements = recipe
        .placements
        .iter()
        .map(|p| {
            let size = Size::new(p.bounds.width, p.bounds.height);
            Some(Placement {
                id: local(&p.key)?,
                region: p.region,
                x: p.bounds.x,
                y: p.bounds.y,
                width: p.bounds.width,
                height: p.bounds.height,
                preferred: p.preferred.unwrap_or(size),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let resolved = Composition {
        views: bindings.iter().map(|(_, v)| v.clone()).collect(),
        placements,
        portable: None,
        groups: if groups.is_empty() {
            item.groups.clone()
        } else {
            Some(WidgetGroups { entries: groups })
        },
        ..item.clone()
    };
    let applied = apply_composition(source, registry, &resolved, ApplyMode::Widgets)?;
    if let Some(groups) = &applied.organization.groups {
        check_groups(groups, &applied.organization.views, registry).ok()?;
    }
    validate_groups(&applied, registry).ok()?;
    Some(resolved)
}
