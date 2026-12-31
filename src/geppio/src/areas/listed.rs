//! What the plugins add to the catalog and to the layout: their widgets, in the order of the
//! installed plugins. Nothing of this starts a plugin.
//!
//! A widget is on the list once the files of its plugin are read, and while the plugin may have
//! widgets. What becomes of the plugin's runs is no part of it: one that failed, was stopped or
//! waits for a busy machine keeps its widgets, and so do all of them when the plugins' thread is
//! over. While the files of an update are read it has those of before. **The window hears of a list
//! only when it differs from the last,** since it makes its registry again for it: nothing that a
//! plugin does as it runs comes there.

use geppio_app_core::surfaces::{self, Showing, SurfaceId};
use geppio_core::layout::policy::MAX_SIZE;
use geppio_core::layout::{Constraint, PerRegion, Region, Size};
use geppio_core::workbench::registry::{Appearance, Presence};
use geppio_core::workbench::{SessionError, WidgetType};
use geppio_plugin_api::contribute::{self, Category, Shown};
use geppio_plugin_api::{LocalText, Locale};
use geppio_plugin_ui::Lock;
use gpui::{
    AnyElement, Context, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, div,
};

use super::files::Files;
use super::{AreaKey, Areas, Why};
use crate::contributed::Contributed;
use crate::i18n::Msg;
use crate::workbench::Workbench;

/// A widget of a plugin as the window lists it, in the language of now.
#[derive(Clone, PartialEq)]
pub(crate) struct Listed {
    /// The place of its plugin among the installed ones.
    place: usize,
    pub(super) key: AreaKey,
    pub(super) id: SurfaceId,
    /// What the person knows its plugin as.
    pub(super) plugin: SharedString,
    pub(super) widget: surfaces::Widget,
}

/// [`Areas::listed`] is another list from now on.
pub(crate) struct ListChanged;

impl EventEmitter<ListChanged> for Areas {}

impl Areas {
    /// The widgets of every plugin that may have them.
    pub(crate) fn listed(&self) -> &[Listed] {
        &self.listed
    }

    /// Makes the list again when something that it is made of moved.
    pub(super) fn lists(&mut self, cx: &mut Context<Self>) {
        if self.over || !std::mem::take(&mut self.relist) {
            return;
        }
        let mut next = Vec::new();
        let own = self.owners.iter();
        for (of, owner) in own.filter(|(of, _)| self.standing.may(of)) {
            match &owner.files {
                Some(files) => next.extend(files.lists(self.locale)),
                None if owner.awaited => {
                    let before = self.listed.iter().filter(|own| own.key.0 == *of);
                    next.extend(before.cloned());
                }
                None => {}
            }
        }
        next.sort_by_key(|own| own.place);
        if next != self.listed {
            self.listed = next;
            cx.emit(ListChanged);
        }
    }
}

impl Files {
    /// The widgets of the plugin, as `locale` has their texts.
    fn lists(&self, locale: Locale) -> impl Iterator<Item = Listed> + '_ {
        self.widgets.iter().map(move |(widget, shown)| {
            let name = widget.name();
            Listed {
                place: self.place,
                key: (self.owner.installation(), name.clone()),
                id: SurfaceId::of_plugin(self.owner, name),
                plugin: self.name.get(locale).to_owned().into(),
                widget: surfaces::Widget::of_plugin(
                    self.owner,
                    name,
                    declared(widget, shown, locale),
                ),
            }
        })
    }
}

/// `widget` as the layout's model has it: a card of one view, which can be over all of Main as any
/// widget of GeppIO's can. Its id is made by who gives it to the window.
fn declared(widget: &contribute::Widget, shown: &Shown, locale: Locale) -> WidgetType {
    let size = |size: contribute::Size| Size::new(size.width().into(), size.height().into());
    let text = |text: &LocalText| text.get(locale).to_owned();
    let sizes = widget.sizes();
    let regions = widget.regions().iter().map(|region| match region {
        contribute::Region::Main => Region::Main,
        contribute::Region::Sidebar => Region::Sidebar,
        contribute::Region::Bottom => Region::Bottom,
    });
    WidgetType {
        id: String::new(),
        title: text(shown.title()).into(),
        category: category(widget.category()),
        description: shown.description().map(text).unwrap_or_default().into(),
        appearance: Appearance::Card,
        presence: Presence::SingleView,
        constraint: Constraint {
            min: size(sizes.min()),
            default: size(sizes.initial()),
            max: Size::new(MAX_SIZE, MAX_SIZE),
            resize_x: true,
            resize_y: true,
            region_min: PerRegion::default(),
            regions: regions.collect(),
        },
        fixture: None,
        presentations: None,
        preserve_normal_geometry: false,
        maximize: true,
        tab_host: false,
        tab_member: false,
    }
}

/// Where the catalog has a widget that its manifest puts in `category`.
fn category(category: Category) -> Msg {
    match category {
        Category::Indicators => Msg::CatalogCategoryIndicators,
        Category::Organization => Msg::CommonOrganization,
        Category::Notes => Msg::CommonNotes,
        Category::Development => Msg::CommonDevelopment,
        Category::Files => Msg::CatalogCategoryFilesEditor,
        Category::Terminal => Msg::CatalogCategoryTerminalTasks,
        Category::Plugins => Msg::CatalogCategoryPlugins,
    }
}

impl Listed {
    /// The surface that shows it, wherever the window has a place for a widget.
    fn surface(&self) -> surfaces::Surface<Workbench> {
        let key = self.key.clone();
        let (id, widget) = (self.id.clone(), self.widget.clone());
        surfaces::Surface::of_widget(id, widget, move |wb: &mut Workbench, showing, _, cx| {
            wb.plugin_area(&key, showing, cx)
        })
        .from_plugin(self.plugin.clone())
    }
}

impl Workbench {
    /// Has the widgets of the plugins as they are listed now, in the catalog and in the layout. No
    /// act of the person ends because of a plugin: while they drag something it waits, and is tried
    /// again with the frames until that is over ([`Workbench::follow_scene`]).
    pub(crate) fn list_plugins(&mut self, cx: &mut Context<Self>) {
        let Some(areas) = &self.plugins.areas else {
            return;
        };
        let listed = areas.read(cx).listed().iter();
        let surfaces = listed.map(Listed::surface).collect();
        // No plugin has an item in the status bar yet. What brings them gives both here: each call
        // takes the place of all that the plugins had.
        let contributed = Contributed {
            surfaces,
            items: Vec::new(),
        };
        self.plugins.owes_list = match self.set_contributed(contributed, cx) {
            Err(SessionError::GestureActive) => true,
            taken => {
                debug_assert!(
                    taken.is_ok_and(|not| not.surfaces.is_empty() && not.items.is_empty()),
                    "a manifest names each of its widgets once, within the sizes of a layout"
                );
                false
            }
        };
    }

    /// The area `key` in its frame, or why nothing of its plugin shows there. Around it is something
    /// that can have the focus, which is where the keyboard goes when what had it in the area is
    /// there no more, however that went. Another picture of the widget in one frame is empty: an
    /// area is one element.
    fn plugin_area(&mut self, key: &AreaKey, s: &Showing, cx: &mut Context<Self>) -> AnyElement {
        if !s.at.live() {
            return div().into_any_element();
        }
        let around = self.plugins.around(key, cx);
        let areas = self.plugins.areas.as_ref().map(|areas| areas.read(cx));
        let shown = areas.map_or(Err(Why::NotRunning), |areas| areas.place(key));
        let open = areas.is_some_and(|areas| areas.answers(key));
        let lock = match (open, self.dragging()) {
            (true, _) => Lock::Open,
            // What the pointer carries goes over it.
            (false, true) => Lock::Crossed,
            (false, false) => Lock::Locked,
        };
        let shown = match shown {
            Ok(area) => area.element(lock).into_any_element(),
            Err(why) => self.empty_place(&around.notice, why.says(), why.starts(), s, cx),
        };
        div()
            .size_full()
            .track_focus(&around.focus)
            .child(shown)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
