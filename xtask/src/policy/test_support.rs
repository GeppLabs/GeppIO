//! Test support stays in test builds: which features may turn it on, where a dependency may ask
//! for it, and which crate's tests must have it.
use crate::manifest::{self, Entry, Manifest};
use crate::report::Violation;

/// Member features that may enable test support (the UI framework's or GeppUI's, the model's
/// sample widgets): the test-only builds. A shipped build enables none of them.
const TEST_ONLY_FEATURES: [&str; 3] = ["test-support", "automation", "samples"];
/// The crate that the parts of the interface share ([`check_shared_test_support`]).
const SHARED: &str = "geppio-app-core";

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
pub fn check_test_only_features(path: &str, manifest: &Manifest) -> Vec<Violation> {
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

/// The tests of a crate that uses [`SHARED`] have its `test-support`: without it they share one
/// language and open the system's real message boxes, which a run of the whole workspace hides,
/// since another member's tests turn it on. And no feature turns it on, one of [`SHARED`]'s own
/// included: an automation build is the application, whose threads have the window's language.
pub fn check_shared_test_support(path: &str, manifest: &Manifest) -> Vec<Violation> {
    let entries = |table: &str| {
        manifest
            .table(table)
            .map(|table| table.entries.as_slice())
            .unwrap_or_default()
    };
    let mut violations = Vec::new();
    let of_shared = |entry: &&Entry| entry.key.split('.').next() == Some(SHARED);
    let supported = entries("dev-dependencies")
        .iter()
        .filter(of_shared)
        .filter_map(|entry| manifest::inline_table(&entry.value))
        .flatten()
        .filter(|(key, _)| key == "features")
        .filter_map(|(_, value)| manifest::string_array(&value))
        .flatten()
        .any(|feature| feature == "test-support");
    if let Some(entry) = entries("dependencies").iter().find(of_shared)
        && !supported
    {
        violations.push(Violation::at(
            path,
            entry.line,
            format!(
                "a crate that uses `{SHARED}` has it in `[dev-dependencies]` too, with \
                 `features = [\"test-support\"]`: its tests would open real message boxes"
            ),
        ));
    }
    let mut turned_on = vec![
        format!("{SHARED}/test-support"),
        format!("{SHARED}?/test-support"),
    ];
    let name = manifest
        .table("package")
        .and_then(|table| table.get("name"));
    if name == Some(format!("\"{SHARED}\"").as_str()) {
        turned_on.push("test-support".to_owned());
    }
    for entry in entries("features") {
        let enabled = manifest::string_array(&entry.value).unwrap_or_default();
        if enabled.iter().any(|feature| turned_on.contains(feature)) {
            violations.push(Violation::at(
                path,
                entry.line,
                format!(
                    "feature `{}` turns on the test support of `{SHARED}`, which only \
                     `[dev-dependencies]` may",
                    entry.key
                ),
            ));
        }
    }
    violations
}
