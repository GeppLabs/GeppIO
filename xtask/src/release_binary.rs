//! `check release-binary <path>`: a shipped executable holds no part of the test-only
//! automation channel. The channel's protocol name (`geppio-automation-v<n>`) is compiled only
//! into builds with the application's `automation` feature, so finding it means the channel is
//! in the build. `check policy` keeps the protocol name and this marker in step.

use crate::report::Violation;

/// Every version of the channel's protocol name starts with this.
pub const MARKER: &str = "geppio-automation-v";
/// The module that declares the protocol name.
pub const PROTOCOL_MODULE: &str = "src/geppio/src/channel/protocol.rs";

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

/// The executable at `path`, whose bytes are `bytes`, must not contain [`MARKER`].
pub fn check(path: &str, bytes: &[u8]) -> Vec<Violation> {
    if contains(bytes, MARKER.as_bytes()) {
        vec![Violation::new(
            path,
            format!(
                "contains `{MARKER}`: the automation channel is built in; ship a build without \
                 the `automation` feature"
            ),
        )]
    } else {
        Vec::new()
    }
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
        let found = check("target/uitest/geppio.exe", &with);
        assert_eq!(found.len(), 1);
        assert!(
            found[0]
                .to_string()
                .contains("the automation channel is built in")
        );
        assert!(check("target/release/geppio.exe", &[0u8; 8192]).is_empty());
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
}
