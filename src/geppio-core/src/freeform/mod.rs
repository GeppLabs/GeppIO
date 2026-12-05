//! GeppIO's freeform adapters: region policy, stable viewport projection, the geometry of
//! stored layouts and the minimal region transfer route.
#![warn(missing_docs)]
pub mod policy;
pub mod projection;
pub mod schema;
pub mod transfer;

pub use policy::{constraint_in_region, constraints_for};
pub use projection::{Projection, project_region};
pub use schema::{
    CodecError, Layout, PlacementV1, ReferencesV1, SizeV1, check_layout, check_references,
};
pub use transfer::{region_label, region_target, transfer};
