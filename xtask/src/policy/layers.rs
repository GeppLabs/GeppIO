//! What is drawn above the rest of a window has one order, the layer stack of `geppui::layers`:
//! nothing else sets a paint priority of the UI framework's.

use crate::report::Violation;
use crate::rust_source::{self, find_word, line_of};

/// The one folder that may name [`PAINTS_LATER`]: the layer stack's.
const STACK: &str = "../GeppUI/src/geppui/src/layers/";
/// The framework's names for drawing after the rest of the window, at a priority or none.
const PAINTS_LATER: [&str; 3] = ["deferred", "with_priority", "defer_draw"];

/// A name of [`PAINTS_LATER`] outside the layer stack, tests included. Comments and strings may
/// say it.
pub fn check_paint_priorities(path: &str, source: &str) -> Vec<Violation> {
    if path.starts_with(STACK) {
        return Vec::new();
    }
    let code = rust_source::strip(source);
    let mut found: Vec<(usize, &str)> = PAINTS_LATER
        .iter()
        .flat_map(|name| {
            find_word(&code, name)
                .into_iter()
                .map(move |at| (at, *name))
        })
        .collect();
    found.sort_unstable();
    found
        .into_iter()
        .map(|(at, name)| {
            let message = format!(
                "`{name}` draws outside the order of the window's layers; use \
                 `geppui::layers::layer` (docs/architecture/crates.md)"
            );
            Violation::at(path, line_of(&code, at), message)
        })
        .collect()
}
