//! Manifest rules: the allowed tables, members taking every dependency from the workspace,
//! exact registry pins, path dependencies inside the repository (the root manifest may also
//! take the component libraries from GeppUI beside it, each from its one path) and the single
//! pinned git source of the UI framework.

use crate::manifest::{self, Entry, Manifest};
use crate::report::Violation;

const ROOT_TABLES: &[&str] = &[
    "workspace",
    "workspace.package",
    "workspace.dependencies",
    "workspace.lints.rust",
    "workspace.lints.clippy",
    "profile.dev",
    "profile.release",
    UITEST_PROFILE,
    PERF_PROFILE,
];
/// The two extra build profiles, for the two builds of the application with its `automation`
/// feature; each lands in its own folder and never overwrites the normal executable. This
/// one is the test-only automation build, in `target/uitest/`.
const UITEST_PROFILE: &str = "profile.uitest";
/// The optimised test build, in `target/perf/`: the release profile with debug assertions,
/// which the application's compile guard asks of every build with the `automation` feature,
/// and nothing else, so what it measures is the shipped build's code with those assertions.
const PERF_PROFILE: &str = "profile.perf";
/// Exactly the entries of `[profile.perf]`, as raw values.
const PERF_ENTRIES: [(&str, &str); 2] = [("inherits", "\"release\""), ("debug-assertions", "true")];
/// Exactly the entries of `[profile.uitest]`, as raw values.
const UITEST_ENTRIES: [(&str, &str); 1] = [("inherits", "\"dev\"")];
/// The profiles of the builds without the `automation` feature. Neither may set debug
/// assertions (the application's compile guard takes them as the sign of a test build, so the
/// shipped profile must never have them and the development profile keeps cargo's default)
/// nor reach a setting through a dotted key (`package.<name>.…`, `build-override.…`).
const PLAIN_PROFILES: [&str; 2] = ["profile.dev", "profile.release"];
/// Member features that may enable test support (the UI framework's or GeppUI's, the model's
/// sample widgets): the test-only builds. A shipped build enables none of them.
const TEST_ONLY_FEATURES: [&str; 3] = ["test-support", "automation", "samples"];
const MEMBER_TABLES: &[&str] = &[
    "package",
    "lib",
    "dependencies",
    "dev-dependencies",
    "build-dependencies",
    "lints",
    "features",
];
const MEMBER_ARRAY_TABLES: &[&str] = &["bin"];
const MEMBER_DEPENDENCY_TABLES: &[&str] =
    &["dependencies", "dev-dependencies", "build-dependencies"];

/// The one git repository a dependency may come from, and the crates taken from it.
pub const UI_FRAMEWORK_REPOSITORY: &str = "https://github.com/zed-industries/zed";
pub const UI_FRAMEWORK_CRATES: [&str; 2] = ["gpui", "gpui_platform"];

/// The lines of a manifest these checks cannot read.
pub fn check_lines(path: &str, manifest: &Manifest) -> Vec<Violation> {
    manifest
        .unreadable
        .iter()
        .map(|line| {
            Violation::at(
                path,
                *line,
                "not a table header or a `key = value` line with plain keys and no string over \
                 several lines or with an escape other than `\\\"` and `\\\\`",
            )
        })
        .collect()
}

/// Tables outside the allowed set, entries outside any table and unreadable lines.
pub(super) fn check_shape(
    path: &str,
    manifest: &Manifest,
    tables: &[&str],
    arrays: &[&str],
) -> Vec<Violation> {
    let mut violations = Vec::new();
    for entry in &manifest.top {
        violations.push(Violation::at(
            path,
            entry.line,
            format!("`{}` is outside any table", entry.key),
        ));
    }
    violations.extend(check_lines(path, manifest));
    for table in &manifest.tables {
        let allowed = if table.array { arrays } else { tables };
        if !allowed.contains(&table.name.as_str()) {
            let header = if table.array {
                format!("[[{}]]", table.name)
            } else {
                format!("[{}]", table.name)
            };
            violations.push(Violation::at(
                path,
                table.line,
                format!("table `{header}` is not allowed"),
            ));
        }
    }
    violations
}

/// The root manifest. Returns its violations and the UI framework's pinned commit when the
/// two framework crates agree on one.
pub fn check_root(path: &str, text: &str) -> (Vec<Violation>, Option<String>) {
    let manifest = Manifest::parse(text);
    let mut violations = check_shape(path, &manifest, ROOT_TABLES, &[]);
    let mut revisions: Vec<(String, String)> = Vec::new();
    let entries = manifest
        .table("workspace.dependencies")
        .map(|table| table.entries.as_slice())
        .unwrap_or_default();
    for entry in entries {
        match manifest::string(&entry.value) {
            Some(version) => check_version(path, entry, &version, &mut violations),
            None => check_table_dependency(
                path,
                "",
                &crate::sibling::LIBRARIES,
                entry,
                &mut revisions,
                &mut violations,
            ),
        }
    }
    let pin = framework_pin(path, &revisions, &mut violations);
    violations.extend(check_workspace_features(path, &manifest));
    if let Some(table) = manifest.table(UITEST_PROFILE) {
        let exact = table.entries.len() == UITEST_ENTRIES.len()
            && UITEST_ENTRIES
                .iter()
                .all(|(key, value)| table.get(key) == Some(*value));
        if !exact {
            violations.push(Violation::at(
                path,
                table.line,
                "`[profile.uitest]` must contain exactly `inherits = \"dev\"`",
            ));
        }
    }
    for profile in PLAIN_PROFILES {
        // Every table of that name: a second one must not hide an entry from the rule.
        let entries = manifest
            .tables
            .iter()
            .filter(|table| table.name == profile)
            .flat_map(|table| &table.entries);
        for entry in entries {
            if entry.key == "debug-assertions" || entry.key.contains('.') {
                violations.push(Violation::at(
                    path,
                    entry.line,
                    format!(
                        "`{}` is not allowed in `[{profile}]`: debug assertions and \
                         per-package settings belong to no build without the `automation` \
                         feature",
                        entry.key
                    ),
                ));
            }
        }
    }
    if let Some(table) = manifest.table(PERF_PROFILE) {
        let exact = table.entries.len() == PERF_ENTRIES.len()
            && PERF_ENTRIES
                .iter()
                .all(|(key, value)| table.get(key) == Some(*value));
        if !exact {
            violations.push(Violation::at(
                path,
                table.line,
                "`[profile.perf]` must contain exactly `inherits = \"release\"` and \
                 `debug-assertions = true`",
            ));
        }
    }
    (violations, pin)
}

pub(super) fn check_version(
    path: &str,
    entry: &Entry,
    version: &str,
    violations: &mut Vec<Violation>,
) {
    if entry.key.contains('.') {
        violations.push(Violation::at(
            path,
            entry.line,
            format!("write `{}` as one `name = ...` entry", entry.key),
        ));
    } else if !version.starts_with('=') {
        violations.push(Violation::at(
            path,
            entry.line,
            format!(
                "`{}` version `{version}` is not an exact pin (`=x.y.z`)",
                entry.key
            ),
        ));
    }
}

/// A dependency written as an inline table: git, path or registry. `base` is the manifest's
/// folder relative to the repository root; `outside` lists the only dependencies that may
/// leave the repository, each by its name and its one path.
pub(super) fn check_table_dependency(
    path: &str,
    base: &str,
    outside: &[(&str, &str)],
    entry: &Entry,
    revisions: &mut Vec<(String, String)>,
    violations: &mut Vec<Violation>,
) {
    let name = entry.key.as_str();
    let Some(fields) = manifest::inline_table(&entry.value).filter(|_| !name.contains('.')) else {
        violations.push(Violation::at(
            path,
            entry.line,
            format!("`{name}` is not a version string or an inline table"),
        ));
        return;
    };
    let field = |key: &str| {
        fields
            .iter()
            .find(|(field, _)| field == key)
            .and_then(|(_, value)| manifest::string(value))
    };
    if let Some(url) = field("git") {
        let mut problems = Vec::new();
        if !UI_FRAMEWORK_CRATES.contains(&name) {
            problems.push("only the UI framework crates may come from git".to_owned());
        }
        if url != UI_FRAMEWORK_REPOSITORY {
            problems.push(format!(
                "git source `{url}` is not {UI_FRAMEWORK_REPOSITORY}"
            ));
        }
        if fields
            .iter()
            .any(|(key, _)| key == "branch" || key == "tag")
        {
            problems.push("pin by `rev` only, never by branch or tag".to_owned());
        }
        match field("rev") {
            Some(rev) if is_full_commit(&rev) => {
                if UI_FRAMEWORK_CRATES.contains(&name) {
                    revisions.push((name.to_owned(), rev));
                }
            }
            _ => problems.push("`rev` must be a full 40-character commit".to_owned()),
        }
        for problem in problems {
            violations.push(Violation::at(
                path,
                entry.line,
                format!("`{name}`: {problem}"),
            ));
        }
    } else if let Some(target) = field("path") {
        let allowed = outside
            .iter()
            .any(|(library, folder)| *library == name && *folder == target);
        if !allowed && !stays_inside(base, &target) {
            let only = if outside.is_empty() {
                String::new()
            } else {
                let paths: Vec<String> = outside
                    .iter()
                    .map(|(library, folder)| format!("`{library}` from `{folder}`"))
                    .collect();
                format!(
                    "; only GeppUI's libraries may, each from its path: {}",
                    paths.join(", ")
                )
            };
            violations.push(Violation::at(
                path,
                entry.line,
                format!("`{name}` path `{target}` leaves the repository{only}"),
            ));
        }
    } else {
        match field("version") {
            Some(version) => check_version(path, entry, &version, violations),
            None => violations.push(Violation::at(
                path,
                entry.line,
                format!("`{name}` has no exact version"),
            )),
        }
    }
}

fn framework_pin(
    path: &str,
    revisions: &[(String, String)],
    violations: &mut Vec<Violation>,
) -> Option<String> {
    let mut pins: Vec<&str> = Vec::new();
    for name in UI_FRAMEWORK_CRATES {
        match revisions.iter().find(|(crate_name, _)| crate_name == name) {
            Some((_, rev)) => pins.push(rev),
            None => violations.push(Violation::new(
                path,
                format!("`{name}` must come from {UI_FRAMEWORK_REPOSITORY} at a pinned `rev`"),
            )),
        }
    }
    match pins.as_slice() {
        [first, second] if first == second => Some((*first).to_owned()),
        [_, _] => {
            violations.push(Violation::new(
                path,
                "`gpui` and `gpui_platform` must share one `rev`",
            ));
            None
        }
        _ => None,
    }
}

pub fn is_full_commit(rev: &str) -> bool {
    rev.len() == 40
        && rev
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Whether `target`, a path from the folder `base`, never climbs above the folder `base` itself
/// is named from: the repository's root for a manifest, the library's folder for a file a
/// library includes. An absolute path does.
pub fn stays_inside(base: &str, target: &str) -> bool {
    if target.starts_with(['/', '\\']) || target.contains(':') {
        return false;
    }
    let mut depth = base.split('/').filter(|part| !part.is_empty()).count();
    for part in target.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." if depth == 0 => return false,
            ".." => depth -= 1,
            _ => depth += 1,
        }
    }
    true
}

/// A member manifest: allowed tables, workspace dependencies only, workspace lints.
pub fn check_member(path: &str, text: &str) -> Vec<Violation> {
    let manifest = Manifest::parse(text);
    let mut violations = check_shape(path, &manifest, MEMBER_TABLES, MEMBER_ARRAY_TABLES);
    for table in manifest
        .tables
        .iter()
        .filter(|table| !table.array && MEMBER_DEPENDENCY_TABLES.contains(&table.name.as_str()))
    {
        // Only a normal dependency may be optional (turned on by a feature of the member).
        let optional = table.name == "dependencies";
        for entry in &table.entries {
            if !takes_workspace_dependency(entry, optional) {
                violations.push(Violation::at(
                    path,
                    entry.line,
                    format!("`{}` must be `name.workspace = true` or `{{ workspace = true, features = [...] }}`, optional only among `[dependencies]`", entry.key),
                ));
            }
        }
    }
    violations.extend(check_test_only_features(path, &manifest));
    // A `workspace` key would take the crate's inherited settings and dependencies from
    // another workspace's root than the one above it.
    let redirects = manifest
        .tables
        .iter()
        .filter(|table| !table.array && table.name == "package")
        .flat_map(|table| &table.entries)
        .filter(|entry| entry.key == "workspace" || entry.key.starts_with("workspace."));
    for entry in redirects {
        violations.push(Violation::at(
            path,
            entry.line,
            "`[package] workspace` is not allowed: a crate takes its workspace, and what it \
             inherits, from the root manifest above it",
        ));
    }
    let lints = manifest.table("lints");
    if lints.and_then(|table| table.get("workspace")) != Some("true") {
        let line = lints.map_or(1, |table| table.line);
        violations.push(Violation::at(
            path,
            line,
            "`[lints]` must contain `workspace = true`",
        ));
    }
    violations
}

/// Whether `entry` takes its dependency from the workspace, with features of its own and, when
/// `optional` allows it, `optional = true`.
fn takes_workspace_dependency(entry: &Entry, optional: bool) -> bool {
    if let Some(name) = entry.key.strip_suffix(".workspace") {
        return !name.contains('.') && entry.value == "true";
    }
    if entry.key.contains('.') {
        return false;
    }
    let Some(fields) = manifest::inline_table(&entry.value) else {
        return false;
    };
    let workspace = fields
        .iter()
        .any(|(key, value)| key == "workspace" && value == "true");
    let others_allowed = fields.iter().all(|(key, value)| {
        key == "workspace"
            || (key == "features" && manifest::string_array(value).is_some())
            || (optional && key == "optional" && value == "true")
    });
    workspace && others_allowed
}

/// The entries of a root manifest's `[workspace.dependencies]` that turn on a test-only feature
/// (by the last segment of its name, [`TEST_ONLY_FEATURES`]): every crate that takes the
/// dependency from the workspace would have it, shipped builds included. Used for this
/// workspace's root manifest and GeppUI's.
pub fn check_workspace_features(path: &str, manifest: &Manifest) -> Vec<Violation> {
    let mut violations = Vec::new();
    let entries = manifest
        .tables
        .iter()
        .filter(|table| !table.array && table.name == "workspace.dependencies")
        .flat_map(|table| &table.entries);
    for entry in entries {
        let features = manifest::inline_table(&entry.value)
            .into_iter()
            .flatten()
            .filter(|(key, _)| key == "features")
            .filter_map(|(_, value)| manifest::string_array(&value))
            .flatten();
        for feature in features {
            let name = feature.rsplit('/').next().unwrap_or(&feature);
            if TEST_ONLY_FEATURES.contains(&name) {
                violations.push(Violation::at(
                    path,
                    entry.line,
                    format!(
                        "`{}` turns on `{feature}` for every crate that takes it from the \
                         workspace, shipped builds included: test support is turned on only by \
                         a crate's `test-support`, `automation` or `samples` feature or in its \
                         `[dev-dependencies]`",
                        entry.key
                    ),
                ));
            }
        }
    }
    violations
}

/// Test support stays in test-only builds: only the `test-support`, `automation` and `samples`
/// features may enable one of those features of a dependency, `default` enables none, and a
/// normal dependency never asks for them.
fn check_test_only_features(path: &str, manifest: &Manifest) -> Vec<Violation> {
    let test_only = |feature: &str| {
        let name = feature.rsplit('/').next().unwrap_or(feature);
        TEST_ONLY_FEATURES.contains(&name)
    };
    let mut violations = Vec::new();
    for entry in manifest
        .table("features")
        .map(|table| table.entries.as_slice())
        .unwrap_or_default()
    {
        let Some(enabled) = manifest::string_array(&entry.value) else {
            violations.push(Violation::at(
                path,
                entry.line,
                format!("feature `{}` must be a list of strings", entry.key),
            ));
            continue;
        };
        let key = entry.key.as_str();
        let reaches = enabled.iter().any(|feature| test_only(feature));
        if reaches && !TEST_ONLY_FEATURES.contains(&key) {
            violations.push(Violation::at(
                path,
                entry.line,
                format!(
                    "feature `{key}` enables test support; only `test-support`, `automation` and `samples` may, and `default` never does"
                ),
            ));
        }
    }
    for entry in manifest
        .table("dependencies")
        .map(|table| table.entries.as_slice())
        .unwrap_or_default()
    {
        let asks = manifest::inline_table(&entry.value)
            .into_iter()
            .flatten()
            .filter(|(key, _)| key == "features")
            .filter_map(|(_, value)| manifest::string_array(&value))
            .flatten()
            .any(|feature| test_only(&feature));
        if asks {
            violations.push(Violation::at(
                path,
                entry.line,
                format!(
                    "`{}` enables test support in `[dependencies]`; use `[dev-dependencies]` or the `automation` feature",
                    entry.key
                ),
            ));
        }
    }
    violations
}
