//! Shared layout limits and the defaults of per-area parameters.
use crate::types::{Arrangement, Size, Surface};

/// Default clearance between widgets on a separating axis ([`Rules::gap`]).
///
/// [`Rules::gap`]: crate::types::Rules::gap
pub const DEFAULT_GAP: f64 = 10.0;
/// Maximum local travel of a displaced widget during broad search.
pub const MAX_LOCAL_TRAVEL: f64 = 1024.0;
/// Coordinate and world cap.
pub const MAX_COORDINATE: f64 = 100_000.0;
/// Default widget budget of an area ([`Rules::budget`]).
///
/// [`Rules::budget`]: crate::types::Rules::budget
pub const DEFAULT_WIDGET_BUDGET: usize = 16;
/// Default number of whole intentions an edit history keeps.
pub const DEFAULT_HISTORY_LIMIT: usize = 256;

/// The usable limit of a surface: an expanded surface whose rules honour expansion is
/// horizontally unbounded and a vertical stack is vertically unbounded (`surfaceLimit`).
pub fn surface_limit(s: &Surface) -> Size {
    Size {
        width: if s.expanded && s.rules.expandable {
            MAX_COORDINATE
        } else {
            s.width
        },
        height: if s.arrangement == Arrangement::VerticalStack {
            MAX_COORDINATE
        } else {
            s.height
        },
    }
}
