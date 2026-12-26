//! The commands on the Sidebar's bars: create, edit, delete and reorder. As every edit command,
//! each builds a private snapshot and returns `None` on any failure.
use super::commands::add_widget;
use super::model::{HOME, UserBar, WidgetGroup, WorkbenchSnapshot, frame_types, limits};
use super::names::{blank_char, name_len};
use super::registry::Registry;
use crate::freeform::constraint_in_region;
use crate::layout::{Region, Surface};

/// Creates or replaces a bar: a non-blank name of at most 100 characters,
/// unique members, a protected Home and the saved/active bar caps.
pub fn update_bar(source: &WorkbenchSnapshot, bar: &UserBar) -> Option<WorkbenchSnapshot> {
    if bar.name.chars().all(blank_char) || name_len(&bar.name) > 100 {
        return None;
    }
    for (i, m) in bar.members.iter().enumerate() {
        if bar.members[..i].contains(m) {
            return None;
        }
    }
    if bar.id == HOME && bar.archived {
        return None;
    }
    let mut next = source.clone();
    match next.organization.bars.iter_mut().find(|b| b.id == bar.id) {
        Some(old) => *old = bar.clone(),
        None => next.organization.bars.push(bar.clone()),
    }
    let active_count = |s: &WorkbenchSnapshot| {
        s.organization
            .bars
            .iter()
            .filter(|b| !b.archived && b.id != HOME)
            .count()
    };
    if next.organization.bars.len() > limits::SAVED_BARS + 1
        || active_count(&next) > limits::ACTIVE_BARS
    {
        return None;
    }
    if next.organization.active_bar == bar.id && bar.archived {
        next.organization.active_bar = HOME.to_owned();
    }
    Some(next)
}

/// A complete bar edit as one intention, built from the supplied baseline only: retained tab groups stay whole, other members are added in order.
pub fn configure_bar(
    source: &WorkbenchSnapshot,
    registry: &Registry,
    bar: &UserBar,
    surface: &Surface,
) -> Option<WorkbenchSnapshot> {
    if bar.members.iter().any(|id| {
        registry.get(id).is_none_or(|t| {
            constraint_in_region(&t.constraint, Region::Sidebar)
                .min
                .width
                > surface.width
        })
    }) {
        return None;
    }
    let canonical = Surface {
        width: source.reference.sidebar.width,
        ..*surface
    };
    let saved_members = source
        .organization
        .bars
        .iter()
        .find(|b| b.id == bar.id)
        .map(|b| b.members.clone());
    let owned: Vec<WidgetGroup> = source
        .organization
        .groups
        .as_ref()
        .map(|g| {
            g.entries
                .iter()
                .filter(|group| {
                    source
                        .placements
                        .iter()
                        .any(|p| p.id == group.frame_id && p.region == Region::Sidebar)
                        && saved_members.as_ref().is_some_and(|members| {
                            source
                                .type_of(&group.frame_id)
                                .is_some_and(|t| members.iter().any(|m| m == t))
                        })
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    if owned.iter().any(|group| {
        let count = frame_types(source, &group.frame_id)
            .iter()
            .filter(|t| bar.members.contains(t))
            .count();
        count > 0 && count < group.members.len()
    }) {
        return None;
    }
    let retained: Vec<&WidgetGroup> = owned
        .iter()
        .filter(|group| {
            frame_types(source, &group.frame_id)
                .iter()
                .all(|t| bar.members.contains(t))
        })
        .collect();
    let mut retained_types: Vec<String> = Vec::new();
    for group in &retained {
        for t in frame_types(source, &group.frame_id) {
            if !retained_types.contains(&t) {
                retained_types.push(t);
            }
        }
    }
    let mut next = update_bar(
        source,
        &UserBar {
            members: retained_types.clone(),
            ..bar.clone()
        },
    )?;
    if let Some(groups) = &mut next.organization.groups {
        groups.entries.retain(|group| {
            !owned.iter().any(|item| item.id == group.id)
                || retained.iter().any(|item| item.id == group.id)
        });
    }
    next.organization.active_bar = bar.id.clone();
    for type_id in &bar.members {
        if retained_types.contains(type_id) {
            continue;
        }
        next = add_widget(&next, registry, type_id, &canonical, None, None)?;
    }
    if let Some(saved) = next.organization.bars.iter_mut().find(|b| b.id == bar.id) {
        let members = saved.members.clone();
        saved.positions.retain(|id| members.iter().any(|m| m == id));
    }
    Some(next)
}

/// Deletes an archived custom bar and the Sidebar groups it owned.
pub fn delete_bar(source: &WorkbenchSnapshot, id: &str) -> Option<WorkbenchSnapshot> {
    let bar = source.organization.bars.iter().find(|b| b.id == id)?;
    if id == HOME || !bar.archived {
        return None;
    }
    let mut next = source.clone();
    if let Some(groups) = &mut next.organization.groups {
        groups.entries.retain(|group| {
            !source.placements.iter().any(|p| {
                p.id == group.frame_id
                    && p.region == Region::Sidebar
                    && source
                        .type_of(&p.id)
                        .is_some_and(|t| bar.members.iter().any(|m| m == t))
            })
        });
    }
    next.organization.bars.retain(|b| b.id != id);
    Some(next)
}

/// Moves a custom bar by `offset` places; Home stays first.
pub fn reorder_bar(source: &WorkbenchSnapshot, id: &str, offset: i64) -> Option<WorkbenchSnapshot> {
    let bars = &source.organization.bars;
    let from = bars
        .iter()
        .position(|b| b.id == id)
        .map_or(-1, |i| i as i64);
    let to = from + offset;
    if id == HOME || from < 1 || to < 1 || to >= bars.len() as i64 {
        return None;
    }
    let mut next = source.clone();
    let moved = next.organization.bars.remove(from as usize);
    next.organization.bars.insert(to as usize, moved);
    Some(next)
}
