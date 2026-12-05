//! Whole-intention edit history. A gesture owns one
//! before/after pair; intermediate solver frames never enter history. The history itself is
//! the GeppUI Board's ([`geppui_board::History`]); GeppIO supplies the draft type, its
//! equality (the serialized layout and the local settings) and the edit signature.
use geppui_board::{Document, History};

use super::chrome::write_chrome;
use super::codec::{write_bars, write_placements, write_reference, write_snapshot, write_views};
use super::model::{SessionDraft, SessionSlot, WorkbenchSnapshot};
use super::presentations::write_presentations;
use crate::js;
use crate::json::{ObjectWriter, write_array};

fn write_slots(out: &mut String, slots: &[SessionSlot]) {
    write_array(out, slots, |o, s| {
        let mut w = ObjectWriter::new(o);
        w.string("id", &s.id)
            .string("region", s.region.as_str())
            .number("x", s.x)
            .number("y", s.y)
            .number("width", s.width)
            .number("height", s.height);
        if let Some(bar) = &s.sidebar_bar {
            w.string("sidebarBar", bar);
        }
        w.raw("reference", |o| super::codec::write_size(o, s.reference));
        w.end();
    });
}

/// The canonical edit signature of a format: bar navigation and library
/// metadata do not edit a format; persistent widget presentations do.
pub fn format_signature(snapshot: &WorkbenchSnapshot, slots: &[SessionSlot]) -> String {
    let org = &snapshot.organization;
    let mut groups: Vec<_> = org
        .groups
        .as_ref()
        .map(|g| g.entries.clone())
        .unwrap_or_default();
    groups.sort_by(|a, b| js::locale_compare(&a.id, &b.id));
    let mut out = String::new();
    let mut w = ObjectWriter::new(&mut out);
    w.raw("reference", |o| write_reference(o, &snapshot.reference))
        .raw("placements", |o| write_placements(o, &snapshot.placements))
        .raw("views", |o| write_views(o, &org.views))
        .raw("bars", |o| write_bars(o, &org.bars))
        .raw("chrome", |o| write_chrome(o, &org.chrome))
        .raw("presentations", |o| {
            write_presentations(o, &org.presentations)
        })
        .raw("groups", |o| {
            write_array(o, &groups, |o, g| {
                let mut w = ObjectWriter::new(o);
                w.string("id", &g.id)
                    .string("frameId", &g.frame_id)
                    .strings("members", &g.members);
                w.end();
            })
        })
        .raw("slots", |o| write_slots(o, slots));
    w.end();
    out
}

/// The draft's layout, slots and applied format as canonical JSON: with the local settings,
/// the equality the history uses to skip no-op intentions.
pub fn draft_json(draft: &SessionDraft) -> String {
    let mut out = String::new();
    let mut w = ObjectWriter::new(&mut out);
    w.raw("snapshot", |o| write_snapshot(o, &draft.snapshot))
        .raw("slots", |o| write_slots(o, &draft.slots))
        .nullable_string("formatId", draft.format_id.as_deref())
        .nullable_string("formatMode", draft.format_mode.map(|m| m.as_str()));
    match &draft.format_source {
        Some(source) => {
            w.raw("formatSource", |o| {
                let mut w = ObjectWriter::new(o);
                w.raw("placements", |o| write_placements(o, &source.placements))
                    .raw("reference", |o| write_reference(o, &source.reference));
                w.end();
            });
        }
        None => {
            w.null("formatSource");
        }
    }
    w.end();
    out
}

/// Undo/redo of whole intentions (`EditHistory`): the GeppUI Board's history over GeppIO's
/// session drafts. The edit session keeps
/// [`limits::HISTORY`](super::model::limits::HISTORY) intentions.
pub type EditHistory = History<SessionDraft>;

/// Two drafts are the same intention when they serialize alike ([`draft_json`]) and hold the
/// same local settings.
impl Document for SessionDraft {
    fn same(&self, other: &Self) -> bool {
        self.local == other.local && draft_json(self) == draft_json(other)
    }
}
