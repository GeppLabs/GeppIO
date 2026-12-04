//! The changelog's first `## ` heading equals the workspace version, and every `## ` heading
//! is unique.

use std::collections::BTreeSet;

use super::links::outside_fences;
use crate::manifest::{self, Manifest};
use crate::report::Violation;

const CHANGELOG: &str = "CHANGELOG.md";
const ROOT_MANIFEST: &str = "Cargo.toml";

/// `[workspace.package].version` of the root manifest.
pub fn workspace_version(manifest: &str) -> Option<String> {
    let manifest = Manifest::parse(manifest);
    manifest::string(manifest.table("workspace.package")?.get("version")?)
}

pub fn check(changelog: Option<&str>, root_manifest: Option<&str>) -> Vec<Violation> {
    let mut violations = Vec::new();
    let version = root_manifest.and_then(workspace_version);
    if version.is_none() {
        violations.push(Violation::new(
            ROOT_MANIFEST,
            "no readable `[workspace.package]` version",
        ));
    }
    let Some(changelog) = changelog else {
        violations.push(Violation::new(CHANGELOG, "file not found"));
        return violations;
    };
    let headings: Vec<(usize, &str)> = outside_fences(changelog)
        .filter_map(|(line, text)| Some((line, text.strip_prefix("## ")?.trim())))
        .collect();
    match (headings.first(), version) {
        (None, _) => violations.push(Violation::new(CHANGELOG, "no `## ` version heading")),
        (Some((line, first)), Some(version)) if *first != version => {
            violations.push(Violation::at(
                CHANGELOG,
                *line,
                format!("the first heading is `{first}`; the workspace version is `{version}`"),
            ));
        }
        _ => {}
    }
    let mut seen = BTreeSet::new();
    for (line, heading) in headings {
        if !seen.insert(heading) {
            violations.push(Violation::at(
                CHANGELOG,
                line,
                format!("heading `{heading}` appears more than once"),
            ));
        }
    }
    violations
}
