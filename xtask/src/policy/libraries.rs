//! The reusable libraries (`src/geppui*/`) name no product: none of their files (code,
//! comments, tests and manifests) holds the product's name or its owner's, in any letter
//! case. The names come from the root manifest's `[workspace.package] repository` URL (its
//! last two path segments), so no tracked file lists them.

use crate::manifest::{self, Manifest};
use crate::report::Violation;

/// The folders of the reusable libraries: every member folder whose path starts so.
pub const LIBRARY_FOLDERS: &str = "src/geppui";

/// The product's names: the owner and the name of the repository the root manifest's
/// `[workspace.package] repository` points to, without a `.git` suffix. Empty when the key
/// is missing or not a URL with two path segments.
pub(crate) fn product_names(root_manifest: &str) -> Vec<String> {
    let manifest = Manifest::parse(root_manifest);
    let Some(url) = manifest
        .table("workspace.package")
        .and_then(|table| table.get("repository"))
        .and_then(manifest::string)
    else {
        return Vec::new();
    };
    let path = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
    let segments: Vec<&str> = path
        .trim_end_matches('/')
        .split('/')
        .skip(1)
        .filter(|segment| !segment.is_empty())
        .collect();
    match segments.as_slice() {
        [.., owner, name] => [*owner, name.trim_end_matches(".git")]
            .into_iter()
            .filter(|name| name.len() >= 3)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

/// A violation for each line of a library file that holds one of `names`.
pub(crate) fn check(names: &[String], files: &[(String, String)]) -> Vec<Violation> {
    let lowered: Vec<String> = names.iter().map(|name| name.to_lowercase()).collect();
    let mut violations = Vec::new();
    for (path, text) in files {
        if !path.starts_with(LIBRARY_FOLDERS) {
            continue;
        }
        for (index, line) in text.lines().enumerate() {
            let line = line.to_lowercase();
            if let Some(name) = names
                .iter()
                .zip(&lowered)
                .find(|(_, lowered)| line.contains(lowered.as_str()))
                .map(|(name, _)| name)
            {
                violations.push(Violation::at(
                    path,
                    index + 1,
                    format!(
                        "the library names the product (`{name}`): reusable libraries know \
                         nothing about the programs that use them (docs/architecture/crates.md)"
                    ),
                ));
            }
        }
    }
    violations
}
