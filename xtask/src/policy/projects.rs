//! The list of projects holds absolute paths, which are personal data: one module of the
//! application reads and writes its file. The check finds a file that names it elsewhere by
//! accident, a plugin's host least of all. It is no wall: a name that is put together as the
//! program runs passes.

use crate::report::Violation;
use crate::rust_source::{find_word, line_of, literals_at, strip};

/// Where the file may be named: the data folder's layout and the list's one module.
const OWNERS: [&str; 3] = [
    "src/geppio-fs/",
    "src/geppio/src/projects_fs.rs",
    "src/geppio/src/projects_fs/",
];
/// The names of the data folder's files, that of the list among them, and all of them together.
const FILES: &str = "ProfileFile";
const LIST: &str = "Projects";
const ALL: &str = "ALL";
/// The file's name on the disk.
const NAME: &str = concat!("projects", ".json");

/// A file outside [`OWNERS`] whose code names the list's file, tests included: as one of the data
/// folder's files, with all of them, or by the file's name in a string. Comments may say it.
pub fn check_project_list(path: &str, source: &str) -> Vec<Violation> {
    if OWNERS.iter().any(|owner| path.starts_with(owner)) {
        return Vec::new();
    }
    let code = strip(source);
    let mut named = Vec::new();
    if !find_word(&code, FILES).is_empty() {
        for word in [LIST, ALL] {
            let found = find_word(&code, word).into_iter();
            named
                .extend(found.map(|at| (line_of(&code, at), format!("`{word}` beside `{FILES}`"))));
        }
    }
    let strings = literals_at(source).into_iter();
    let strings = strings.filter(|(_, value)| value.contains(NAME));
    named.extend(strings.map(|(line, _)| (line, format!("\"{NAME}\""))));
    named
        .into_iter()
        .map(|(line, what)| {
            let message = format!(
                "{what}: only `{}` reads and writes the list of projects, which holds absolute \
                 paths (docs/architecture/security.md)",
                OWNERS[1]
            );
            Violation::at(path, line, message)
        })
        .collect()
}
