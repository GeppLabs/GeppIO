//! The records of the workbench document, version 1 (`workbench.json`, `kind`
//! `geppio-workbench`; `docs/architecture/data.md`), and the conversion of a snapshot into
//! them. The records hold the file's shape only; [`super::codec`] checks what they say.
use serde::{Deserialize, Serialize};

use super::chrome::{ChromePatchV1, ChromeV1, chrome_record, patch_record};
use super::groups::{GroupV1, group_records};
use super::model::{
    Composition, CompositionMode, FormatSlot, Organization, Positions, UserBar, View,
    WorkbenchSnapshot,
};
use super::portable::{self, PortableV1};
use super::presentations::{PresentationV1, presentation_records};
use crate::freeform::{PlacementV1, ReferencesV1};
use crate::layout::policy::MAX_BYTES;
use crate::layout::{Placement, References, Region};
use crate::stored::{self, Format};

/// The format of the workbench document.
pub const FORMAT: Format = Format {
    kind: "geppio-workbench",
    version: 1,
    max_bytes: MAX_BYTES,
};

/// `^[a-zA-Z0-9][a-zA-Z0-9:._-]{0,159}$`: the ids of views, types, bars, compositions and
/// format slots.
pub(crate) fn identifier(value: &str) -> Option<&str> {
    let b = value.as_bytes();
    (!b.is_empty()
        && b.len() <= 160
        && b[0].is_ascii_alphanumeric()
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b':' | b'.' | b'_' | b'-')))
    .then_some(value)
}

/// The whole document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkbenchV1 {
    pub kind: String,
    pub version: u32,
    pub layout: LayoutV1,
    pub organization: OrganizationV1,
}

/// The reference sizes and the placements.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LayoutV1 {
    pub reference: ReferencesV1,
    pub placements: Vec<PlacementV1>,
}

/// Views, bars, the library, the region chrome, presentations and tab groups.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct OrganizationV1 {
    pub views: Vec<ViewV1>,
    pub bars: Vec<BarV1>,
    pub active_bar: String,
    pub compositions: Vec<CompositionV1>,
    pub favorites: Vec<String>,
    #[serde(deserialize_with = "stored::nullable")]
    pub default_composition: Option<String>,
    pub chrome: ChromeV1,
    pub presentations: Vec<PresentationV1>,
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub groups: Option<Vec<GroupV1>>,
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub composition_order: Option<Vec<String>>,
}

/// A view: its id and the id of its widget type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ViewV1 {
    pub id: String,
    #[serde(rename = "type")]
    pub type_id: String,
}

/// A Sidebar bar: its members are widget types, each with its saved position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct BarV1 {
    pub id: String,
    pub name: String,
    pub user_named: bool,
    pub icon: String,
    pub archived: bool,
    pub members: Vec<String>,
    pub positions: Vec<PositionV1>,
}

/// The saved top of a member type in a bar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PositionV1 {
    #[serde(rename = "type")]
    pub type_id: String,
    pub y: f64,
}

/// A library composition: a saved arrangement (`saved`) or an imported recipe (`portable`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CompositionV1 {
    pub id: String,
    pub name: String,
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub saved: Option<SavedV1>,
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub portable: Option<PortableV1>,
}

/// A saved arrangement: its mode, scopes, reference sizes, widgets, format slots, the region
/// chrome it remembers and its tab groups.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedV1 {
    pub mode: CompositionMode,
    pub scopes: Vec<Region>,
    pub reference: ReferencesV1,
    pub placements: Vec<PlacementV1>,
    pub views: Vec<ViewV1>,
    pub format: Vec<FormatSlotV1>,
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub chrome: Option<ChromePatchV1>,
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub groups: Option<Vec<GroupV1>>,
}

/// A format slot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FormatSlotV1 {
    pub id: String,
    pub region: Region,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

fn views(views: &[View]) -> Vec<ViewV1> {
    views
        .iter()
        .map(|v| ViewV1 {
            id: v.id.clone(),
            type_id: v.type_id.clone(),
        })
        .collect()
}

fn placements(placements: &[Placement]) -> Vec<PlacementV1> {
    placements.iter().map(PlacementV1::from).collect()
}

fn positions(positions: &Positions) -> Vec<PositionV1> {
    positions
        .iter()
        .map(|(type_id, y)| PositionV1 {
            type_id: type_id.to_owned(),
            y,
        })
        .collect()
}

pub(crate) fn bar_records(bars: &[UserBar]) -> Vec<BarV1> {
    bars.iter()
        .map(|b| BarV1 {
            id: b.id.clone(),
            name: b.name.clone(),
            user_named: b.user_named,
            icon: b.icon.clone(),
            archived: b.archived,
            members: b.members.clone(),
            positions: positions(&b.positions),
        })
        .collect()
}

fn format(slots: &[FormatSlot]) -> Vec<FormatSlotV1> {
    slots
        .iter()
        .map(|s| FormatSlotV1 {
            id: s.id.clone(),
            region: s.region,
            x: s.x,
            y: s.y,
            width: s.width,
            height: s.height,
        })
        .collect()
}

fn composition(c: &Composition) -> CompositionV1 {
    match &c.portable {
        Some(recipe) => CompositionV1 {
            id: c.id.clone(),
            name: c.name.clone(),
            saved: None,
            portable: Some(portable::record(recipe)),
        },
        None => CompositionV1 {
            id: c.id.clone(),
            name: c.name.clone(),
            saved: Some(SavedV1 {
                mode: c.mode,
                scopes: c.scopes.clone(),
                reference: ReferencesV1::from(&c.reference),
                placements: placements(&c.placements),
                views: views(&c.views),
                format: format(&c.format),
                chrome: c.chrome.as_ref().map(patch_record),
                groups: c.groups.as_ref().map(group_records),
            }),
            portable: None,
        },
    }
}

fn organization(org: &Organization) -> OrganizationV1 {
    OrganizationV1 {
        views: views(&org.views),
        bars: bar_records(&org.bars),
        active_bar: org.active_bar.clone(),
        compositions: org.compositions.iter().map(composition).collect(),
        favorites: org.favorites.clone(),
        default_composition: org.default_composition.clone(),
        chrome: chrome_record(&org.chrome),
        presentations: presentation_records(&org.presentations),
        groups: org.groups.as_ref().map(group_records),
        composition_order: org.composition_order.clone(),
    }
}

/// The record of a document with `reference` and `placements` in place of the snapshot's.
pub(crate) fn document(
    snapshot: &WorkbenchSnapshot,
    reference: &References,
    layout: &[Placement],
) -> WorkbenchV1 {
    WorkbenchV1 {
        kind: FORMAT.kind.to_owned(),
        version: FORMAT.version,
        layout: LayoutV1 {
            reference: ReferencesV1::from(reference),
            placements: placements(layout),
        },
        organization: organization(&snapshot.organization),
    }
}

/// The document text of a snapshot as it is, without the checks and the Sidebar adjustment
/// of [`super::codec::serialize_workbench`]: the form tests and diagnostics compare.
pub fn snapshot_json(snapshot: &WorkbenchSnapshot) -> String {
    stored::write(&document(
        snapshot,
        &snapshot.reference,
        &snapshot.placements,
    ))
    .unwrap_or_default()
}
