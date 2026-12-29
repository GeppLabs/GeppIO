//! A plugin gives its widget any title, also that of one of GeppIO's, so whatever names a widget says
//! whose it is (`Surface::called`). Three places have the plugin's name beside the title and read the
//! title alone. They are together in one module of the application, and nothing else reads it.

use crate::report::Violation;
use crate::rust_source::{find_word, line_of, strip};

/// Where the title may be read alone: the registry that has it, and the module of the three places.
const OWNERS: [&str; 3] = [
    "src/geppio-app-core/src/surfaces.rs",
    "src/geppio-app-core/src/surfaces/",
    "src/geppio/src/whose.rs",
];
/// What gives it.
const ALONE: &str = "bare_title";

/// A file outside [`OWNERS`] that reads the title of a widget without whose it is, tests included.
/// Comments and strings may say it.
pub fn check_titles(path: &str, source: &str) -> Vec<Violation> {
    if OWNERS.iter().any(|owner| path.starts_with(owner)) {
        return Vec::new();
    }
    let code = strip(source);
    let found = find_word(&code, ALONE).into_iter();
    found
        .map(|at| {
            let message = format!(
                "`{ALONE}` leaves out whose the widget is; use `Surface::called` or \
                 `Surface::title`: only `{}` reads the title alone (docs/architecture/plugins.md)",
                OWNERS[2]
            );
            Violation::at(path, line_of(&code, at), message)
        })
        .collect()
}
