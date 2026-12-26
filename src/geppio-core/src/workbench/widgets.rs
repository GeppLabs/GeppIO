//! The widgets of a workbench: the set that its caller gives, and which of them its documents have.
//! From the two comes what is held of each type ([`derive`]).
use std::collections::BTreeMap;

use super::model::{Composition, SessionDraft, View, WorkbenchSnapshot};
use super::records::{ViewV1, WorkbenchV1, identifier};
use super::registry::{Places, Registry, smaller};
use crate::freeform::PlacementV1;
use crate::layout::{Placement, Region, Size};

#[cfg(test)]
mod tests;

/// The widgets a workbench offers, supplied by its caller: the model knows no widget type of
/// its own. The product's comes from [`super::product::widgets_of`].
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetSet {
    /// Every widget type.
    pub registry: Registry,
    /// The scene of a profile without a stored document.
    pub start: WorkbenchSnapshot,
    /// The built-in compositions, in library order.
    pub presets: Vec<Composition>,
}

/// Where the documents that are kept have their widgets, by type: the committed one, the draft, the
/// ones that undo and redo give back. [`derive`] makes the held declarations from it.
#[derive(Clone, Debug, Default)]
pub struct Held {
    types: BTreeMap<String, Places>,
}

impl Held {
    /// Counts these documents and these drafts.
    pub fn of<'a>(
        documents: impl IntoIterator<Item = &'a WorkbenchSnapshot>,
        drafts: impl IntoIterator<Item = &'a SessionDraft>,
    ) -> Self {
        let mut held = Self::default();
        for document in documents {
            held.snapshot(document);
        }
        for draft in drafts {
            held.draft(draft);
        }
        held
    }

    /// Counts a document and its saved compositions.
    pub fn snapshot(&mut self, document: &WorkbenchSnapshot) {
        let org = &document.organization;
        self.scene(
            org.views.iter().map(names),
            document.placements.iter().map(sizes),
        );
        for saved in &org.compositions {
            self.scene(
                saved.views.iter().map(names),
                saved.placements.iter().map(sizes),
            );
        }
    }

    /// Counts a draft: its document, and the widgets that an emptied format holds aside.
    pub fn draft(&mut self, draft: &SessionDraft) {
        self.snapshot(&draft.snapshot);
        if let Some(source) = &draft.format_source {
            let views = draft.snapshot.organization.views.iter().map(names);
            self.scene(views, source.placements.iter().map(sizes));
        }
    }

    /// Counts a stored document before it is checked.
    pub(super) fn record(&mut self, document: &WorkbenchV1) {
        let org = &document.organization;
        let placements = &document.layout.placements;
        self.scene(
            org.views.iter().map(stored_names),
            placements.iter().map(stored),
        );
        for saved in org.compositions.iter().filter_map(|c| c.saved.as_ref()) {
            let views = saved.views.iter().map(stored_names);
            self.scene(views, saved.placements.iter().map(stored));
        }
    }

    /// Counts the widgets of one scene: its views, each with its type, and where they are.
    fn scene<'a>(
        &mut self,
        views: impl Iterator<Item = (&'a str, &'a str)>,
        placements: impl Iterator<Item = (&'a str, Region, Size)>,
    ) {
        let types: BTreeMap<&str, &str> = views
            .filter(|(_, type_id)| identifier(type_id).is_some())
            .collect();
        for type_id in types.values() {
            if !self.types.contains_key(*type_id) {
                self.types.insert((*type_id).to_owned(), Places::default());
            }
        }
        for (view, region, size) in placements {
            let places = types.get(view).and_then(|t| self.types.get_mut(*t));
            if let Some(least) = places.map(|places| places.get_mut(region)) {
                *least = Some(least.map_or(size, |least| smaller(least, size)));
            }
        }
    }
}

fn names(view: &View) -> (&str, &str) {
    (&view.id, &view.type_id)
}

fn stored_names(view: &ViewV1) -> (&str, &str) {
    (&view.id, &view.type_id)
}

/// Where a placement is, and the smaller of the size it has and the one it goes back to.
fn sizes(p: &Placement) -> (&str, Region, Size) {
    (&p.id, p.region, smaller(p.size(), p.preferred))
}

fn stored(p: &PlacementV1) -> (&str, Region, Size) {
    let least = smaller(Size::new(p.width, p.height), p.preferred.into());
    (&p.id, p.region, least)
}

/// The registry of what `contributed` declares, for the documents counted in `held`. It depends on
/// nothing else, so it is made again whole when the contributors change or another document comes.
pub fn derive(contributed: &Registry, held: &Held) -> Registry {
    contributed.holding(&held.types)
}
