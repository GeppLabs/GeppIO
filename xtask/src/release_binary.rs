//! `check release-binary <path>`: a shipped executable holds no part of the test-only builds:
//! neither the automation channel, nor the sample widgets, nor the test plugins. The channel's
//! protocol name (`geppio-automation-v<n>`) and the manifests of the test plugins are compiled only
//! into builds with the application's `automation` feature, and the samples' description only into
//! builds with the model's `samples` feature, so finding one means a test-only part is in the build:
//! the check passes on `target/release/` and fails on the two test builds, `target/uitest/` and the
//! optimised `target/perf/`. `check policy` keeps the declarations and these markers in step.

use crate::report::Violation;

/// Every version of the channel's protocol name starts with this.
pub const MARKER: &str = "geppio-automation-v";
/// The module that declares the protocol name.
pub const PROTOCOL_MODULE: &str = "src/geppio/src/channel/protocol.rs";
/// The description of every sample widget type.
pub const SAMPLE_MARKER: &str = "Sample widget of the test build.";
/// The module that declares the samples' description.
pub const SAMPLES_MODULE: &str = "src/geppio-core/src/workbench/samples.rs";
/// What the manifest of every test plugin has: they are all of one publisher that is nobody's.
pub const TEST_PLUGIN_MARKER: &str = r#""id": "acme."#;
/// The folder of the test plugins, some of which the test build of the application holds.
pub const TEST_PLUGINS: &str = "src/geppio-plugin-engine/tests/plugins";

/// Whether the file at `path` is the manifest of a test plugin.
pub fn is_test_manifest(path: &str) -> bool {
    let own = path.strip_prefix(TEST_PLUGINS);
    own.is_some_and(|own| own.starts_with('/') && own.ends_with("/geppio-plugin.json"))
}

/// The test-only parts must hold what the release check finds: `source` gives a module's text by
/// its path, and `manifests` are those of the test plugins ([`is_test_manifest`]).
pub fn check_markers<'a>(
    source: impl Fn(&str) -> Option<&'a str>,
    manifests: &[(String, String)],
) -> Vec<Violation> {
    let mut violations = check_protocol(source(PROTOCOL_MODULE));
    violations.extend(check_samples(source(SAMPLES_MODULE)));
    violations.extend(check_test_plugins(manifests));
    violations
}

/// The protocol module must declare `PROTOCOL` as a name the release check finds.
fn check_protocol(source: Option<&str>) -> Vec<Violation> {
    let declared = format!("pub const PROTOCOL: &str = \"{MARKER}");
    match source {
        Some(text) if text.contains(&declared) => Vec::new(),
        Some(_) => vec![Violation::new(
            PROTOCOL_MODULE,
            format!(
                "`PROTOCOL` must start with `{MARKER}`, the marker `check release-binary` looks for"
            ),
        )],
        None => vec![Violation::new(PROTOCOL_MODULE, "file not found")],
    }
}

/// The samples module must declare `DESCRIPTION` as the text the release check finds.
fn check_samples(source: Option<&str>) -> Vec<Violation> {
    let declared = format!("pub const DESCRIPTION: &str = \"{SAMPLE_MARKER}\";");
    match source {
        Some(text) if text.contains(&declared) => Vec::new(),
        Some(_) => vec![Violation::new(
            SAMPLES_MODULE,
            format!(
                "`DESCRIPTION` must be `{SAMPLE_MARKER}`, the marker `check release-binary` looks for"
            ),
        )],
        None => vec![Violation::new(SAMPLES_MODULE, "file not found")],
    }
}

/// The manifest of each test plugin, whether or not the application's test build holds it, must
/// have the text the release check finds.
fn check_test_plugins(manifests: &[(String, String)]) -> Vec<Violation> {
    if manifests.is_empty() {
        return vec![Violation::new(
            TEST_PLUGINS,
            "no manifest of a test plugin found",
        )];
    }
    let without = manifests
        .iter()
        .filter(|(_, text)| !text.contains(TEST_PLUGIN_MARKER));
    let said = without.map(|(path, _)| {
        Violation::new(
            path,
            format!(
                "holds no `{TEST_PLUGIN_MARKER}`, the marker `check release-binary` looks for: \
                 the id of a test plugin starts with `acme.`"
            ),
        )
    });
    said.collect()
}

/// The executable at `path`, whose bytes are `bytes`, must contain none of [`MARKER`],
/// [`SAMPLE_MARKER`] and [`TEST_PLUGIN_MARKER`].
pub fn check(path: &str, bytes: &[u8]) -> Vec<Violation> {
    let mut violations = Vec::new();
    if contains(bytes, MARKER.as_bytes()) {
        violations.push(Violation::new(
            path,
            format!(
                "contains `{MARKER}`: the automation channel is built in; ship a build without \
                 the `automation` feature"
            ),
        ));
    }
    if contains(bytes, SAMPLE_MARKER.as_bytes()) {
        violations.push(Violation::new(
            path,
            format!(
                "contains `{SAMPLE_MARKER}`: the sample widgets are built in; ship a build \
                 without the `automation` and `samples` features"
            ),
        ));
    }
    if contains(bytes, TEST_PLUGIN_MARKER.as_bytes()) {
        violations.push(Violation::new(
            path,
            format!(
                "contains `{TEST_PLUGIN_MARKER}`: the test plugins are built in; ship a build \
                 without the `automation` feature"
            ),
        ));
    }
    violations
}

/// Whether `needle` occurs in `haystack`.
fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    let Some((&first, rest)) = needle.split_first() else {
        return true;
    };
    let mut at = 0;
    while let Some(offset) = haystack
        .get(at..)
        .and_then(|tail| tail.iter().position(|&b| b == first))
    {
        let start = at + offset;
        if haystack.get(start + 1..start + needle.len()) == Some(rest) {
            return true;
        }
        at = start + 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_is_found_anywhere_and_only_whole() {
        assert!(contains(b"abc", b""));
        assert!(contains(b"xxgeppio-automation-v1", MARKER.as_bytes()));
        assert!(contains(b"geppio-automation-v1yy", MARKER.as_bytes()));
        // Any version of the protocol name.
        assert!(contains(b"geppio-automation-v2", MARKER.as_bytes()));
        assert!(!contains(b"geppio-automation-", MARKER.as_bytes()));
        assert!(!contains(b"geppio-automatio", MARKER.as_bytes()));
        assert!(!contains(b"", MARKER.as_bytes()));
    }

    #[test]
    fn a_build_with_the_channel_fails_and_one_without_passes() {
        let mut with = vec![0u8; 4096];
        with.extend_from_slice(MARKER.as_bytes());
        with.extend_from_slice(&[0; 16]);
        // Either test build: the unoptimised one and the optimised one.
        for path in ["target/uitest/geppio.exe", "target/perf/geppio.exe"] {
            let found = check(path, &with);
            assert_eq!(found.len(), 1);
            let message = found[0].to_string();
            assert!(message.starts_with(path), "{message}");
            assert!(message.contains("the automation channel is built in"));
        }
        assert!(check("target/release/geppio.exe", &[0u8; 8192]).is_empty());
    }

    #[test]
    fn a_build_with_the_samples_fails() {
        let mut with = vec![0u8; 4096];
        with.extend_from_slice(SAMPLE_MARKER.as_bytes());
        let found = check("target/uitest/geppio.exe", &with);
        assert_eq!(found.len(), 1);
        assert!(
            found[0]
                .to_string()
                .contains("the sample widgets are built in")
        );
        // Two test-only parts: two violations.
        with.extend_from_slice(MARKER.as_bytes());
        assert_eq!(check("target/uitest/geppio.exe", &with).len(), 2);
    }

    #[test]
    fn a_build_with_the_test_plugins_fails() {
        let mut with = vec![0u8; 4096];
        with.extend_from_slice(b"{\n  \"id\": \"acme.panel-form\",\n");
        let found = check("target/release/geppio.exe", &with);
        assert_eq!(found.len(), 1);
        let message = found[0].to_string();
        assert!(message.contains("the test plugins are built in"));
    }

    #[test]
    fn every_test_plugin_must_carry_the_marker() {
        let path = |name: &str| format!("{TEST_PLUGINS}/{name}/geppio-plugin.json");
        let text = |id: &str| format!("{{\n  \"id\": \"{id}\"\n}}\n");
        let own = |name: &str, id: &str| (path(name), text(id));
        let good = [own("form", "acme.form"), own("list", "acme.list")];
        assert!(check_test_plugins(&good).is_empty());
        let bad = [own("form", "acme.form"), own("list", "example.list")];
        let found = check_test_plugins(&bad);
        assert_eq!(found.len(), 1);
        let message = found[0].to_string();
        assert!(message.starts_with(&path("list")), "{message}");
        assert_eq!(check_test_plugins(&[]).len(), 1);
    }

    #[test]
    fn the_manifests_of_the_test_plugins_are_told_by_their_place() {
        let own = "src/geppio-plugin-engine/tests/plugins/form/geppio-plugin.json";
        assert!(is_test_manifest(own));
        for other in [
            "src/geppio-plugin-engine/tests/plugins/form/texts/en.json",
            "src/geppio-plugin-engine/tests/plugins-of-old/form/geppio-plugin.json",
            "sdk/form/geppio-plugin.json",
        ] {
            assert!(!is_test_manifest(other), "{other}");
        }
    }

    #[test]
    fn the_protocol_name_must_carry_the_marker() {
        let ok = "pub const PROTOCOL: &str = \"geppio-automation-v1\";
";
        assert!(check_protocol(Some(ok)).is_empty());
        let renamed = "pub const PROTOCOL: &str = \"geppio-remote-v1\";
";
        assert_eq!(check_protocol(Some(renamed)).len(), 1);
        assert_eq!(check_protocol(None).len(), 1);
    }

    #[test]
    fn the_samples_description_must_be_the_marker() {
        let ok = format!("pub const DESCRIPTION: &str = \"{SAMPLE_MARKER}\";\n");
        assert!(check_samples(Some(&ok)).is_empty());
        let changed = "pub const DESCRIPTION: &str = \"A sample.\";\n";
        assert_eq!(check_samples(Some(changed)).len(), 1);
        assert_eq!(check_samples(None).len(), 1);
    }
}
