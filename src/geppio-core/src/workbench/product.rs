//! The product's widget types: the file editor, the Explorer, the terminal and Git changes.
//! The workbench model takes its registry from its caller; this is the set the application
//! supplies.
use geppio_i18n::Msg;

use super::compositions::system_compositions;
use super::model::{
    Appearance, InstalledPlugin, Presence, Registry, WidgetSet, WidgetType, initial_workbench,
    plugin_types,
};
use crate::layout::{Constraint, PerRegion, Region, Size};

/// The identities of the product's widget types, in catalog order.
pub const TYPES: [&str; 4] = [
    "host:file-editor",
    "host:file-explorer",
    "host:terminal",
    "host:git-changes",
];

fn host_type(
    id: &str,
    title: Msg,
    category: Msg,
    description: Msg,
    min: Size,
    default: Size,
    regions: &[Region],
) -> WidgetType {
    WidgetType {
        id: id.to_owned(),
        owner: "host".to_owned(),
        title: title.into(),
        category,
        description: description.into(),
        appearance: Appearance::Card,
        presence: Presence::SingleView,
        constraint: Constraint {
            min,
            default,
            max: Size::new(24000.0, 24000.0),
            resize_x: true,
            resize_y: true,
            region_min: PerRegion::default(),
            regions: regions.to_vec(),
        },
        fixture: None,
        widget_id: None,
        plugin_id: None,
        missing: false,
        presentations: None,
        preserve_normal_geometry: false,
        maximize: true,
        tab_host: false,
        tab_member: false,
    }
}

/// The product's widget types, in the order of [`TYPES`].
pub fn types() -> Vec<WidgetType> {
    use Region::{Bottom, Main, Sidebar};
    let [editor, explorer, terminal, git] = TYPES;
    vec![
        host_type(
            editor,
            Msg::WidgetsFileEditor,
            Msg::CatalogCategoryFilesEditor,
            Msg::WidgetsFileEditorDescription,
            Size::new(320.0, 240.0),
            Size::new(640.0, 480.0),
            &[Main],
        ),
        host_type(
            explorer,
            Msg::WidgetsFileExplorer,
            Msg::CatalogCategoryFilesEditor,
            Msg::WidgetsFileExplorerDescription,
            Size::new(180.0, 160.0),
            Size::new(300.0, 400.0),
            &[Main, Sidebar],
        ),
        host_type(
            terminal,
            Msg::CommonTerminal,
            Msg::CatalogCategoryTerminalTasks,
            Msg::WidgetsTerminalDescription,
            Size::new(320.0, 105.0),
            Size::new(640.0, 320.0),
            &[Main, Bottom],
        ),
        host_type(
            git,
            Msg::WidgetsGitChanges,
            Msg::CommonDevelopment,
            Msg::WidgetsGitChangesDescription,
            Size::new(180.0, 180.0),
            Size::new(320.0, 420.0),
            &[Main, Sidebar],
        ),
    ]
}

/// The product's registry: its own types, then every widget of the installed plugins.
pub fn registry(plugins: &[InstalledPlugin]) -> Registry {
    Registry::new(types().into_iter().chain(plugin_types(plugins)))
}

/// What the product's workbench offers: its registry, empty regions to start with and the
/// presets' formats.
pub fn widgets(plugins: &[InstalledPlugin]) -> WidgetSet {
    WidgetSet {
        registry: registry(plugins),
        start: initial_workbench(),
        presets: system_compositions(),
    }
}
