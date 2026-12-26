//! The widget types of a workbench: what their contributors declare, and what counts for the
//! documents that already have them ([`super::widgets`] tells which).
//!
//! The registry answers two questions:
//! - [`Registry::get`] is what is *held*: what the file is checked against, what the solver and the
//!   picture use, and what a widget that stays in its place keeps to.
//! - [`Registry::contributed`] is the declaration as its contributor made it: what the catalog, a
//!   bar's form, a slot, a transfer, a resize and the exchange format use.
//!
//! For GeppIO's own types the two are one, and a condition of the file. A plugin's type is held with
//! [`LEAST_SIZE`] and the regions where a document has it, whatever its plugin declares now: a
//! layout opens as the person left it when the plugin asks for more, and also when it is away. A
//! type that nobody contributes is held in the same way, with a declaration made here. A saved
//! composition is such a document too: when it is applied, a plugin's widget goes back to the place
//! and the size that the person saved, even where its plugin does not offer it any more.
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use geppio_i18n::{Msg, TextArg};

use super::presentations::Presentation;
use crate::freeform::constraint_in_region;
use crate::layout::policy::MAX_SIZE;
use crate::layout::{Constraint, PerRegion, Region, Size};

#[cfg(test)]
mod tests;

/// The least size of a widget whose type is not GeppIO's own: the least of GeppIO's own widgets, so
/// that it is always seen and can always be reached. No stored size lowers it.
pub const LEAST_SIZE: Size = Size::new(180.0, 105.0);

/// How the type of a plugin's widget begins. The name after it is made by the window and compared,
/// never read; for a type that nobody contributes this beginning chooses what the person is told
/// ([`missing_notice`]) and how small its widget can get, and nothing else.
pub const PLUGIN_TYPE: &str = "plugin:";

/// Frame appearance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    /// Card frame.
    Card,
    /// Seamless frame.
    Seamless,
}

/// How many presentations a type may have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    /// One view in one region.
    SingleView,
    /// One view per region (shared model).
    MultipleAreas,
}

/// A registered widget type. Metadata comes only from the caller's declarations; documents
/// cannot add fields or authority. Its identity is a stable id the declaring module owns.
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetType {
    /// Type identity (`host:…`).
    pub id: String,
    /// Catalog title.
    pub title: TextArg,
    /// Catalog category.
    pub category: Msg,
    /// Catalog description.
    pub description: TextArg,
    /// Frame appearance.
    pub appearance: Appearance,
    /// Presence rule.
    pub presence: Presence,
    /// Sizing contract.
    pub constraint: Constraint,
    /// The short identity the type's view uses instead of a qualified one (`summary`), also
    /// the key the application draws it by. Only the test samples have one.
    pub fixture: Option<String>,
    /// Presentations available in Main (`presentations.main`).
    pub presentations: Option<Vec<Presentation>>,
    /// Returning to Normal reuses the stored Normal seed.
    pub preserve_normal_geometry: bool,
    /// The frame can be maximized.
    pub maximize: bool,
    /// The type can host a tab group.
    pub tab_host: bool,
    /// The type can join a tab group.
    pub tab_member: bool,
}

/// The widget types of a workbench, in the order of registration.
///
/// It is cheap to clone: a view of the application keeps its own while it is drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Registry {
    /// Every contributed type as it is declared: GeppIO's own, then the plugins'.
    types: Arc<Vec<WidgetType>>,
    /// How many of them are GeppIO's own.
    own: usize,
    /// What is held of the plugins' types and of those that nobody contributes, by their id.
    held: Arc<BTreeMap<String, WidgetType>>,
}

impl Registry {
    /// A registry of GeppIO's own types; a later duplicate identity replaces the earlier entry in
    /// place.
    pub fn new(types: impl IntoIterator<Item = WidgetType>) -> Self {
        Self::with_plugins(types, [])
    }
    /// A registry of GeppIO's `own` types and then those of the `plugins`, for which
    /// [`plugin_may_declare`] holds. A plugin never takes the place of one of GeppIO's.
    pub fn with_plugins(
        own: impl IntoIterator<Item = WidgetType>,
        plugins: impl IntoIterator<Item = WidgetType>,
    ) -> Self {
        let mut types: Vec<WidgetType> = Vec::new();
        for t in own {
            match types.iter_mut().find(|e| e.id == t.id) {
                Some(slot) => *slot = t,
                None => types.push(t),
            }
        }
        let own = types.len();
        for t in plugins {
            match types.iter().position(|e| e.id == t.id) {
                Some(at) if at < own => {}
                Some(at) => types[at] = t,
                None => types.push(t),
            }
        }
        let declared = Self {
            types: Arc::new(types),
            own,
            held: Arc::default(),
        };
        declared.holding(&BTreeMap::new())
    }
    /// What is held of the type with an identity.
    pub fn get(&self, id: &str) -> Option<&WidgetType> {
        self.held.get(id).or_else(|| self.own(id))
    }
    /// Whether an identity is known: contributed, or named by a document that is kept.
    pub fn has(&self, id: &str) -> bool {
        self.get(id).is_some()
    }
    /// Every contributed type in order, as it is declared.
    pub fn types(&self) -> &[WidgetType] {
        &self.types
    }
    /// The declaration of the type with an identity, when a contributor is there for it.
    pub fn contributed(&self, id: &str) -> Option<&WidgetType> {
        self.types.iter().find(|t| t.id == id)
    }
    /// One of GeppIO's own types: the only ones that a file for other computers can name.
    pub fn own(&self, id: &str) -> Option<&WidgetType> {
        self.types.iter().take(self.own).find(|t| t.id == id)
    }
    fn plugins(&self) -> impl Iterator<Item = &WidgetType> {
        self.types.iter().skip(self.own)
    }
    /// What a new place for a widget of this type is judged by: its declaration or, when nobody
    /// contributes it, what is held.
    pub fn placeable(&self, id: &str) -> Option<&WidgetType> {
        self.contributed(id).or_else(|| self.get(id))
    }

    /// This registry for an act that gives a widget of the type `id` a new place: the sizes that
    /// its plugin declares now count for it. Those of the widgets around it do not.
    pub fn placing(&self, id: &str) -> Cow<'_, Self> {
        self.with_plugin(id, |held, declared| {
            let regions = std::mem::take(&mut held.regions);
            *held = Constraint {
                regions,
                ..declared.clone()
            };
        })
    }

    /// This registry for an act that changes the size of a widget of the type `id`, which has
    /// `size` in `region`: it gets no smaller than its plugin declares now, or than it is when that
    /// is less.
    pub fn resizing(&self, id: &str, region: Region, size: Size) -> Cow<'_, Self> {
        self.with_plugin(id, |held, declared| {
            let least = smaller(constraint_in_region(declared, region).min, size);
            *held.region_min.get_mut(region) = Some(larger(least, LEAST_SIZE));
        })
    }

    /// These declarations with what is held for documents that have the widgets of `places`, by
    /// type.
    pub(super) fn holding(&self, places: &BTreeMap<String, Places>) -> Self {
        let nowhere = Places::default();
        let plugins = self.plugins().map(|t| {
            let places = places.get(&t.id).unwrap_or(&nowhere);
            (t.id.clone(), as_kept(t, places))
        });
        let missing = places
            .iter()
            .filter(|(id, _)| self.contributed(id).is_none())
            .map(|(id, places)| (id.clone(), missing_type(id, places)));
        Self {
            held: Arc::new(plugins.chain(missing).collect()),
            ..self.clone()
        }
    }

    /// A copy in which `change` has changed what is held of a plugin's type, given what the plugin
    /// declares; this registry for any other type.
    fn with_plugin(
        &self,
        id: &str,
        change: impl FnOnce(&mut Constraint, &Constraint),
    ) -> Cow<'_, Self> {
        let Some(declared) = self.plugins().find(|t| t.id == id) else {
            return Cow::Borrowed(self);
        };
        let mut next = self.clone();
        if let Some(held) = Arc::make_mut(&mut next.held).get_mut(id) {
            change(&mut held.constraint, &declared.constraint);
        }
        Cow::Owned(next)
    }
}

/// The smallest size that documents have of a type, in each region where they have it.
pub(super) type Places = PerRegion<Option<Size>>;

pub(super) fn smaller(a: Size, b: Size) -> Size {
    Size::new(a.width.min(b.width), a.height.min(b.height))
}

fn larger(a: Size, b: Size) -> Size {
    Size::new(a.width.max(b.width), a.height.max(b.height))
}

/// A plugin's type as it is held: where its plugin offers it and where the documents have it, and no
/// smallest size but the one of every widget that is not GeppIO's own.
fn as_kept(declared: &WidgetType, places: &Places) -> WidgetType {
    let mut kept = declared.clone();
    let c = &mut kept.constraint;
    for region in Region::ALL {
        if places.get(region).is_some() && !c.allows(region) {
            c.regions.push(region);
        }
    }
    c.min = LEAST_SIZE;
    c.region_min = PerRegion::default();
    kept
}

/// The declaration of a type that nobody contributes: only where the documents have it, in one place
/// at a time, and nothing that would need its contributor. One that is not a plugin's can be a type
/// of a later GeppIO, whose own smallest size is a condition of the file: it gets no smaller than
/// the documents have it, so that the later version opens what this one saves. The width in the
/// Sidebar and the height in the Bottom are those of the region and tell nothing of the widget:
/// kept as a least size, they would refuse a region that is made smaller.
fn missing_type(id: &str, places: &Places) -> WidgetType {
    let mut region_min = PerRegion::default();
    if !id.starts_with(PLUGIN_TYPE) {
        for region in Region::ALL {
            *region_min.get_mut(region) = places.get(region).map(|least| {
                let least = larger(least, LEAST_SIZE);
                match region {
                    Region::Main => least,
                    Region::Sidebar => Size::new(LEAST_SIZE.width, least.height),
                    Region::Bottom => Size::new(least.width, LEAST_SIZE.height),
                }
            });
        }
    }
    WidgetType {
        id: id.to_owned(),
        title: Msg::WidgetsUnavailable.into(),
        category: Msg::WidgetsUnavailable,
        description: missing_notice(id).into(),
        appearance: Appearance::Card,
        presence: Presence::SingleView,
        constraint: Constraint {
            min: LEAST_SIZE,
            default: LEAST_SIZE,
            max: Size::new(MAX_SIZE, MAX_SIZE),
            resize_x: true,
            resize_y: true,
            region_min,
            regions: Region::ALL
                .into_iter()
                .filter(|region| places.get(*region).is_some())
                .collect(),
        },
        fixture: None,
        presentations: None,
        preserve_normal_geometry: false,
        maximize: false,
        tab_host: false,
        tab_member: false,
    }
}

/// What a person reads in the place of a widget whose type nobody contributes.
pub fn missing_notice(id: &str) -> Msg {
    if id.starts_with(PLUGIN_TYPE) {
        Msg::WidgetsPluginNotInstalled
    } else {
        Msg::WidgetsUnknownWidget
    }
}

/// Whether a plugin may declare `t`: only what is still read when its plugin is away. A layout that
/// has something else of it would go to recovery at the next start, before the plugins are known.
pub fn plugin_may_declare(t: &WidgetType) -> bool {
    let c = &t.constraint;
    let from = |least: Size, size: Size| size.width >= least.width && size.height >= least.height;
    let most = Size::new(MAX_SIZE, MAX_SIZE);
    t.presence == Presence::SingleView
        && t.fixture.is_none()
        && t.presentations.is_none()
        && !t.tab_host
        && !t.tab_member
        && from(most, c.max)
        && from(c.default, most)
        && Region::ALL.into_iter().all(|region| {
            let min = constraint_in_region(c, region).min;
            from(LEAST_SIZE, min) && from(min, c.default)
        })
}
