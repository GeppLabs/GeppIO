//! The product's widget types: the file editor, the Explorer, the terminal and Git changes.
//! The workbench model takes its registry from its caller; this is the set the application
//! supplies.
use geppio_i18n::Msg;

use super::compositions::system_compositions;
use super::model::initial_workbench;
use super::registry::{Appearance, Presence, Registry, WidgetType};
use super::widgets::WidgetSet;
use crate::layout::{Constraint, PerRegion, Region, Size};

/// The identity of the file editor's type.
pub const FILE_EDITOR: &str = "host:file-editor";
/// The identity of the Explorer's type.
pub const FILE_EXPLORER: &str = "host:file-explorer";
/// The identity of the terminal's type.
pub const TERMINAL: &str = "host:terminal";
/// The identity of the type of Git changes.
pub const GIT_CHANGES: &str = "host:git-changes";

/// The identities of the product's widget types, in catalog order.
pub const TYPES: [&str; 4] = [FILE_EDITOR, FILE_EXPLORER, TERMINAL, GIT_CHANGES];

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
        presentations: None,
        preserve_normal_geometry: false,
        maximize: true,
        tab_host: false,
        tab_member: false,
    }
}

/// The product's widget types, in the order of [`TYPES`].
pub fn types() -> [WidgetType; TYPES.len()] {
    use Region::{Bottom, Main, Sidebar};
    [
        host_type(
            FILE_EDITOR,
            Msg::WidgetsFileEditor,
            Msg::CatalogCategoryFilesEditor,
            Msg::WidgetsFileEditorDescription,
            Size::new(320.0, 240.0),
            Size::new(640.0, 480.0),
            &[Main],
        ),
        host_type(
            FILE_EXPLORER,
            Msg::WidgetsFileExplorer,
            Msg::CatalogCategoryFilesEditor,
            Msg::WidgetsFileExplorerDescription,
            Size::new(180.0, 160.0),
            Size::new(300.0, 400.0),
            &[Main, Sidebar],
        ),
        host_type(
            TERMINAL,
            Msg::CommonTerminal,
            Msg::CatalogCategoryTerminalTasks,
            Msg::WidgetsTerminalDescription,
            Size::new(320.0, 105.0),
            Size::new(640.0, 320.0),
            &[Main, Bottom],
        ),
        host_type(
            GIT_CHANGES,
            Msg::WidgetsGitChanges,
            Msg::CommonDevelopment,
            Msg::WidgetsGitChangesDescription,
            Size::new(180.0, 180.0),
            Size::new(320.0, 420.0),
            &[Main, Sidebar],
        ),
    ]
}

/// The product's registry: its own types.
pub fn registry() -> Registry {
    Registry::new(types())
}

/// What the product's workbench offers with the types of `registry`: empty regions to start
/// with and the presets' formats.
pub fn widgets_of(registry: Registry) -> WidgetSet {
    WidgetSet {
        registry,
        start: initial_workbench(),
        presets: system_compositions(),
    }
}

/// What the product's workbench offers with its own types.
pub fn widgets() -> WidgetSet {
    widgets_of(registry())
}
