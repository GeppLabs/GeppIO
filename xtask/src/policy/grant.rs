//! A folder opens by the person's own choice, which the Explorer asks for. So the Explorer alone
//! takes the window's grant on it, changes it and brings it back; another part that needs the
//! grant asks for a copy that holds the folder alone. The compiler would let any part do the same,
//! since each has the window's project and these calls are public. The check finds a file that
//! names one of them elsewhere, tests included. It is no wall: a new project put in the place of
//! the window's passes, and so does a copy of the whole grant made through `store`, which the
//! remembered project and the folders that follow the disk read.

use crate::report::Violation;
use crate::rust_source::{find_word, line_of, strip};

/// The crates that have the window's project.
const CRATES: [&str; 2] = ["src/geppio/src/", "src/geppio-app-core/src/"];
/// The Explorer, and the project itself.
const OWNERS: [&str; 4] = [
    "src/geppio/src/explorer_view.rs",
    "src/geppio/src/explorer_view/",
    "src/geppio-app-core/src/project.rs",
    "src/geppio-app-core/src/project/",
];
/// The calls that take the grant itself, or bring one.
const CALLS: [&str; 4] = ["lend", "give_back", "give_up", "store_mut"];

/// A file of [`CRATES`] outside [`OWNERS`] whose code names one of [`CALLS`].
pub fn check_grant(path: &str, source: &str) -> Vec<Violation> {
    let within = |places: &[&str]| places.iter().any(|place| path.starts_with(place));
    if !within(&CRATES) || within(&OWNERS) {
        return Vec::new();
    }
    let code = strip(source);
    let mut violations = Vec::new();
    for call in CALLS {
        for at in find_word(&code, call) {
            let message = format!(
                "`{call}`: only the Explorer (`{}`) takes the grant on the open folder and brings \
                 it back; another part asks the project for a copy with `grant` \
                 (docs/architecture/security.md)",
                OWNERS[0]
            );
            violations.push(Violation::at(path, line_of(&code, at), message));
        }
    }
    violations
}
