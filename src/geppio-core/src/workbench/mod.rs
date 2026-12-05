//! The host workbench: the widget registry its caller supplies, the stored document, edit
//! commands, whole-intention history and the edit transaction. The product's widget types are
//! in [`product`]; the test samples, in `samples`, exist only in test builds.
#![warn(missing_docs)]
pub mod chrome;
pub mod codec;
pub mod commands;
pub mod compositions;
pub mod groups;
pub mod history;
pub mod maximize;
pub mod model;
pub mod names;
pub mod notifications;
pub mod portable;
pub mod portable_compositions;
pub mod presentations;
pub mod product;
#[cfg(any(test, feature = "samples"))]
pub mod samples;
pub mod session;

pub use chrome::{ChromePatch, ChromeRegion, RegionChrome, WorkbenchChrome, default_chrome};
pub use codec::{parse_workbench, serialize_workbench, snapshot_json};
pub use commands::{
    ResizePair, add_widget, configure_bar, delete_bar, fit_targets, move_view,
    reconcile_bar_heights, remove_presence, reorder_bar, resize_pair, swap_views, update_bar,
};
pub use history::{EditHistory, draft_json, format_signature};
pub use model::{
    ApplyMode, Composition, CompositionMode, FormatSlot, FormatSource, HOME, InstalledPlugin,
    LocalState, Organization, PluginWidget, Positions, Presence, Registry, SessionDraft,
    SessionSlot, UserBar, View, WidgetGroup, WidgetGroups, WidgetSet, WidgetType,
    WorkbenchSnapshot, active_placements, initial_workbench, snapshot_constraints,
};
pub use presentations::{Edge, Presentation, Presentations, WidgetPresentation};
pub use session::{
    DropZones, EditSession, GestureKind, MemoryStore, PointerFrame, Preview, SessionError,
    SessionSurfaces, WorkbenchStore, project_view, settle_snapshot,
};
