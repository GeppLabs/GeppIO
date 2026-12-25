//! What a plugin adds to the interface, as its manifest says it: widgets for the catalog,
//! panels and a status item. The host lists them without running any code of the plugin, and
//! they grant nothing by themselves: each kind needs its capability declared, and a surface
//! appears only when the person places or opens it, or when the plugin shows it in answer to
//! what the person just did (`ui.show`).
//!
//! **Binding rules for hosts.**
//!
//! - A contribution is listed, shown and drawn only while the capability of its kind is
//!   allowed, and goes at once when it no longer is. Every plugin holds `ui.surface`, so a draw
//!   allowed by that alone would go on in a panel the person refused.
//! - Its texts go with its plugin's name ([`crate::text`]). A value that takes the place of a
//!   status item's text keeps the rules of that text: one that breaks them is refused, and the
//!   last good one stays.
//! - A widget may name a smallest size of one pixel. The host raises it to its own least size:
//!   a surface nobody can see would keep its plugin awake.
//!
//! A contribution holds no text and no content of its own: its texts are keys of the plugin's
//! tables ([`crate::table`]) and its first content a view, a file that shows until the plugin
//! draws. Only the reader of a manifest builds these types, and no method of theirs gives a
//! text's key: the texts for the host's own screens come, checked, from [`Manifest::shown`].
//!
//! ```compile_fail
//! fn unchecked(panel: &geppio_plugin_api::contribute::Panel) {
//!     let _ = panel.title();
//! }
//! ```
//!
//! Its name is there to read:
//!
//! ```
//! fn named(panel: &geppio_plugin_api::contribute::Panel) {
//!     let _ = panel.name();
//! }
//! ```
//!
//! [`Manifest::shown`]: crate::Manifest::shown

mod read;
mod shown;

use alloc::vec::Vec;

use serde::{Serialize, Serializer};

use crate::bind::Binding;
use crate::error::Pointer;
use crate::icon::Icon;
use crate::id::{DataPath, SurfaceName};
use crate::table::TextKey;

pub(crate) use read::{ContributesV1, across, contributions, reserved};
pub use read::{
    RESERVED_IN_PANEL, RESERVED_IN_STATUS_ITEM, RESERVED_IN_WIDGET, RESERVED_MEMBERS,
    RESERVED_PLACES,
};
pub(crate) use shown::shown;
pub use shown::{Shown, check_label};

/// Where the catalog lists a widget. Not `#[non_exhaustive]`: the host names every category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    /// `indicators`.
    Indicators,
    /// `organization`.
    Organization,
    /// `notes`.
    Notes,
    /// `development`.
    Development,
    /// `files`: files and the editor.
    Files,
    /// `terminal`: the terminal and tasks.
    Terminal,
    /// `plugins`: anything else.
    Plugins,
}

impl Category {
    /// Every category.
    pub const ALL: &[Category] = &[
        Category::Indicators,
        Category::Organization,
        Category::Notes,
        Category::Development,
        Category::Files,
        Category::Terminal,
        Category::Plugins,
    ];

    /// Its name in a manifest.
    pub fn name(self) -> &'static str {
        match self {
            Category::Indicators => "indicators",
            Category::Organization => "organization",
            Category::Notes => "notes",
            Category::Development => "development",
            Category::Files => "files",
            Category::Terminal => "terminal",
            Category::Plugins => "plugins",
        }
    }

    /// The minor that introduced it.
    pub fn since(self) -> u16 {
        match self {
            Category::Indicators
            | Category::Organization
            | Category::Notes
            | Category::Development
            | Category::Files
            | Category::Terminal
            | Category::Plugins => 1,
        }
    }

    /// The category named `name`.
    pub fn parse(name: &str) -> Option<Category> {
        Category::ALL.iter().copied().find(|c| c.name() == name)
    }
}

impl Serialize for Category {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// A region of the workbench a widget may be placed in. Not `#[non_exhaustive]`: the host
/// has every region.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Region {
    /// `main`.
    Main,
    /// `sidebar`.
    Sidebar,
    /// `bottom`.
    Bottom,
}

impl Region {
    /// Every region.
    pub const ALL: &[Region] = &[Region::Main, Region::Sidebar, Region::Bottom];

    /// Its name in a manifest.
    pub fn name(self) -> &'static str {
        match self {
            Region::Main => "main",
            Region::Sidebar => "sidebar",
            Region::Bottom => "bottom",
        }
    }

    /// The minor that introduced it.
    pub fn since(self) -> u16 {
        match self {
            Region::Main | Region::Sidebar | Region::Bottom => 1,
        }
    }

    /// The region named `name`.
    pub fn parse(name: &str) -> Option<Region> {
        Region::ALL.iter().copied().find(|r| r.name() == name)
    }
}

impl Serialize for Region {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// Where a panel opens. Not `#[non_exhaustive]`: the host has every place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Place {
    /// `activity`: beside the editor, opened from a button of the activity rail.
    Activity,
}

impl Place {
    /// Every place.
    pub const ALL: &[Place] = &[Place::Activity];

    /// Its name in a manifest.
    pub fn name(self) -> &'static str {
        match self {
            Place::Activity => "activity",
        }
    }

    /// The minor that introduced it.
    pub fn since(self) -> u16 {
        match self {
            Place::Activity => 1,
        }
    }

    /// The place named `name`.
    pub fn parse(name: &str) -> Option<Place> {
        Place::ALL.iter().copied().find(|p| p.name() == name)
    }
}

impl Serialize for Place {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// A size in whole logical pixels, each side within
/// [`WIDGET_SIDE`](crate::limits::WIDGET_SIDE).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Size {
    width: u32,
    height: u32,
}

impl Size {
    /// The width.
    pub fn width(self) -> u32 {
        self.width
    }

    /// The height.
    pub fn height(self) -> u32 {
        self.height
    }
}

/// A widget's sizes: the smallest one within the first one on each axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Sizes {
    min: Size,
    default: Size,
}

impl Sizes {
    /// The smallest size it still works at.
    pub fn min(self) -> Size {
        self.min
    }

    /// The size it is placed with (`default` in the manifest).
    pub fn initial(self) -> Size {
        self.default
    }
}

/// A widget for the catalog, which lists it by its title, with a sentence under it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Widget {
    name: SurfaceName,
    title: TextKey,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<TextKey>,
    category: Category,
    sizes: Sizes,
    regions: Vec<Region>,
    #[serde(skip_serializing_if = "Option::is_none")]
    view: Option<DataPath>,
}

impl Widget {
    /// Its name.
    pub fn name(&self) -> &SurfaceName {
        &self.name
    }

    /// Where the catalog lists it.
    pub fn category(&self) -> Category {
        self.category
    }

    /// Its sizes.
    pub fn sizes(&self) -> Sizes {
        self.sizes
    }

    /// The regions the person may place it in, each once. Their order says nothing.
    pub fn regions(&self) -> &[Region] {
        &self.regions
    }

    /// What it shows until the plugin draws.
    pub fn view(&self) -> Option<&DataPath> {
        self.view.as_ref()
    }
}

/// A panel. Its title names its button.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Panel {
    name: SurfaceName,
    title: TextKey,
    icon: Icon,
    place: Place,
    #[serde(skip_serializing_if = "Option::is_none")]
    view: Option<DataPath>,
}

impl Panel {
    /// Its name.
    pub fn name(&self) -> &SurfaceName {
        &self.name
    }

    /// The icon of its button.
    pub fn icon(&self) -> Icon {
        self.icon
    }

    /// Where it opens.
    pub fn place(&self) -> Place {
        self.place
    }

    /// What it shows until the plugin draws.
    pub fn view(&self) -> Option<&DataPath> {
        self.view.as_ref()
    }
}

/// An item of the status bar: its icon, beside it its text or the value it is bound to, and its
/// title as its accessible name and its tooltip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StatusItem {
    name: SurfaceName,
    title: TextKey,
    icon: Icon,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<TextKey>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bind: Option<Binding>,
}

impl StatusItem {
    /// Its name.
    pub fn name(&self) -> &SurfaceName {
        &self.name
    }

    /// Its icon.
    pub fn icon(&self) -> Icon {
        self.icon
    }

    /// The value that takes the place of its text while the plugin sets one.
    pub fn bind(&self) -> Option<&Binding> {
        self.bind.as_ref()
    }
}

/// Everything a plugin contributes. Names are unique across the three lists: what happens in a
/// surface and what draws in it name it by its name alone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Contributions {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    widgets: Vec<Widget>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    panels: Vec<Panel>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    status_items: Vec<StatusItem>,
}

/// What every contribution has: where it is in the manifest, its name and its text keys.
struct Entry<'a> {
    path: Pointer,
    name: &'a SurfaceName,
    title: &'a TextKey,
    description: Option<&'a TextKey>,
    text: Option<&'a TextKey>,
}

impl Contributions {
    /// The widgets, in the manifest's order.
    pub fn widgets(&self) -> &[Widget] {
        &self.widgets
    }

    /// The panels, in the manifest's order.
    pub fn panels(&self) -> &[Panel] {
        &self.panels
    }

    /// The status items, in the manifest's order.
    pub fn status_items(&self) -> &[StatusItem] {
        &self.status_items
    }

    /// Whether there is none.
    pub fn is_empty(&self) -> bool {
        self.widgets.is_empty() && self.panels.is_empty() && self.status_items.is_empty()
    }

    /// The names of the surfaces, the contributions a plugin draws in: the widgets, then the
    /// panels.
    pub fn surfaces(&self) -> impl Iterator<Item = &SurfaceName> {
        let widgets = self.widgets.iter().map(Widget::name);
        widgets.chain(self.panels.iter().map(Panel::name))
    }

    /// The view files, in the order of the surfaces; a file two surfaces share, twice.
    pub(crate) fn views(&self) -> impl Iterator<Item = &DataPath> {
        let widgets = self.widgets.iter().filter_map(Widget::view);
        widgets.chain(self.panels.iter().filter_map(Panel::view))
    }

    /// Every contribution: the widgets, the panels, then the status items.
    fn entries(&self) -> Vec<Entry<'_>> {
        let root = Pointer::root().key("contributes");
        let path = |list: &str, index: usize| root.key(list).index(index);
        let widgets = self.widgets.iter().enumerate().map(|(index, w)| Entry {
            path: path("widgets", index),
            name: &w.name,
            title: &w.title,
            description: w.description.as_ref(),
            text: None,
        });
        let panels = self.panels.iter().enumerate().map(|(index, p)| Entry {
            path: path("panels", index),
            name: &p.name,
            title: &p.title,
            description: None,
            text: None,
        });
        let items = self
            .status_items
            .iter()
            .enumerate()
            .map(|(index, s)| Entry {
                path: path("statusItems", index),
                name: &s.name,
                title: &s.title,
                description: None,
                text: s.text.as_ref(),
            });
        widgets.chain(panels).chain(items).collect()
    }
}

#[cfg(test)]
mod tests;
