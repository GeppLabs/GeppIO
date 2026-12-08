//! `check release-binary <path>`: a shipped executable holds no part of the test-only builds:
//! neither the automation channel nor the sample widgets. The channel's protocol name
//! (`geppio-automation-v<n>`) is compiled only into builds with the application's `automation`
//! feature, and the samples' description only into builds with the model's `samples` feature,
//! so finding either means a test-only part is in the build: the check passes on
//! `target/release/` and fails on the two test builds, `target/uitest/` and the optimised
//! `target/perf/`. `check policy` keeps both declarations and these markers in step.

use crate::report::Violation;

/// Every version of the channel's protocol name starts with this.
pub const MARKER: &str = "geppio-automation-v";
/// The module that declares the protocol name.
pub const PROTOCOL_MODULE: &str = "src/geppio/src/channel/protocol.rs";
/// The description of every sample widget type.
pub const SAMPLE_MARKER: &str = "Sample widget of the test build.";
/// The module that declares the samples' description.
pub const SAMPLES_MODULE: &str = "src/geppio-core/src/workbench/samples.rs";

/// The protocol module must declare `PROTOCOL` as a name the release check finds.
pub fn check_protocol(source: Option<&str>) -> Vec<Violation> {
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
pub fn check_samples(source: Option<&str>) -> Vec<Violation> {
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

/// The executable at `path`, whose bytes are `bytes`, must contain neither [`MARKER`] nor
/// [`SAMPLE_MARKER`].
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
        // Both test-only parts: two violations.
        with.extend_from_slice(MARKER.as_bytes());
        assert_eq!(check("target/uitest/geppio.exe", &with).len(), 2);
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
