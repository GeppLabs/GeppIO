//! The host workbench: the widget types its caller supplies ([`registry`]), the stored document,
//! edit commands, whole-intention history and the edit transaction. The product's widget types are
//! in [`product`]; the test samples, in `samples`, exist only in test builds.
#![warn(missing_docs)]
pub mod bars;
pub mod chrome;
pub mod codec;
pub mod commands;
pub mod compositions;
pub mod groups;
pub mod history;
pub mod maximize;
pub mod model;
pub mod names;
pub mod portable;
pub mod portable_compositions;
pub mod presentations;
pub mod product;
pub mod records;
pub mod registry;
#[cfg(any(test, feature = "samples"))]
pub mod samples;
pub mod scene;
pub mod session;
mod store;
pub mod widgets;

pub use bars::{configure_bar, delete_bar, reorder_bar, update_bar};
pub use chrome::{ChromePatch, ChromeRegion, RegionChrome, WorkbenchChrome, default_chrome};
pub use codec::{parse_workbench, read_workbench, serialize_workbench};
pub use commands::{
    ResizePair, add_widget, fit_targets, move_view, reconcile_bar_heights, remove_presence,
    resize_pair, swap_views,
};
pub use history::{EditHistory, FormatSignature, format_signature};
pub use model::{
    ApplyMode, Composition, CompositionMode, FormatSlot, FormatSource, HOME, LocalState,
    Organization, Positions, SessionDraft, SessionSlot, UserBar, View, WidgetGroup, WidgetGroups,
    WorkbenchSnapshot, active_placements, initial_workbench, snapshot_constraints,
};
pub use presentations::{Edge, Presentation, Presentations, WidgetPresentation};
pub use records::{FORMAT, snapshot_json};
pub use registry::{Presence, Registry, WidgetType};
pub use scene::{SessionSurfaces, project_view, settle_snapshot};
pub use session::{
    DropZones, EditSession, GestureKind, MemoryStore, PointerFrame, Preview, SessionError,
    StoreError, WorkbenchStore,
};
pub use widgets::WidgetSet;
