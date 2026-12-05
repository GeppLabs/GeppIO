//! Whole-intention edit history. A gesture owns one before/after pair; intermediate solver
//! frames never enter history. The history itself is the GeppUI Board's
//! ([`geppui_board::History`]); GeppIO supplies the draft type, its equality and the edit
//! signature.
use geppui_board::{Document, History};
use serde::Serialize;

use super::chrome::{ChromeV1, chrome_record};
use super::model::{SessionDraft, SessionSlot, WorkbenchSnapshot};
use super::presentations::{PresentationV1, presentation_records};
use super::records::{BarV1, ViewV1, bar_records};
use crate::freeform::{PlacementV1, ReferencesV1, SizeV1};
use crate::layout::Region;

/// A tab group as a format sees it: its id, frame and members, not the active tab.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct GroupSignature {
    id: String,
    frame: String,
    members: Vec<String>,
}

/// A reserved slot as a format sees it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct SlotSignature {
    id: String,
    region: Region,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    sidebar_bar: Option<String>,
    reference: SizeV1,
}

/// What makes a format, the edit session's measure of an edit: the reference sizes, the
/// placements, views, bars, region chrome, persistent presentations, tab groups (by id) and
/// reserved slots. Bar navigation and library metadata do not edit a format.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FormatSignature {
    reference: ReferencesV1,
    placements: Vec<PlacementV1>,
    views: Vec<ViewV1>,
    bars: Vec<BarV1>,
    chrome: ChromeV1,
    presentations: Vec<PresentationV1>,
    groups: Vec<GroupSignature>,
    slots: Vec<SlotSignature>,
}

/// The format signature of a snapshot with its reserved slots.
pub fn format_signature(snapshot: &WorkbenchSnapshot, slots: &[SessionSlot]) -> FormatSignature {
    let org = &snapshot.organization;
    let mut groups: Vec<GroupSignature> = org
        .groups
        .as_ref()
        .map(|g| {
            g.entries
                .iter()
                .map(|g| GroupSignature {
                    id: g.id.clone(),
                    frame: g.frame_id.clone(),
                    members: g.members.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    groups.sort_by(|a, b| a.id.cmp(&b.id));
    FormatSignature {
        reference: ReferencesV1::from(&snapshot.reference),
        placements: snapshot.placements.iter().map(PlacementV1::from).collect(),
        views: org
            .views
            .iter()
            .map(|v| ViewV1 {
                id: v.id.clone(),
                type_id: v.type_id.clone(),
            })
            .collect(),
        bars: bar_records(&org.bars),
        chrome: chrome_record(&org.chrome),
        presentations: presentation_records(&org.presentations),
        groups,
        slots: slots
            .iter()
            .map(|s| SlotSignature {
                id: s.id.clone(),
                region: s.region,
                x: s.x,
                y: s.y,
                width: s.width,
                height: s.height,
                sidebar_bar: s.sidebar_bar.clone(),
                reference: s.reference.into(),
            })
            .collect(),
    }
}

/// Undo/redo of whole intentions (`EditHistory`): the GeppUI Board's history over GeppIO's
/// session drafts. The edit session keeps
/// [`limits::HISTORY`](super::model::limits::HISTORY) intentions.
pub type EditHistory = History<SessionDraft>;

/// Two drafts are the same intention when their snapshots, slots, applied format and local
/// settings are equal.
impl Document for SessionDraft {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}
