//! `deps-hash`: a SHA-256 over the lockfile entries that come from a registry or a git
//! source, so it changes when a dependency changes and not when the workspace members (path
//! packages without a `source`) change their version. CI uses it as a cache key.

use geppio_core::digest::sha256_hex;

/// The lockfile's header and its `[[package]]` entries that have a `source`, each entry's
/// non-blank lines followed by one blank line.
pub fn dependency_entries(lockfile: &str) -> String {
    let mut out = String::new();
    let mut entry: Vec<&str> = Vec::new();
    let mut in_header = true;
    for line in lockfile.lines().chain(std::iter::once("[[package]]")) {
        if line == "[[package]]" {
            let from_source = entry.iter().any(|line| line.starts_with("source = "));
            if in_header || from_source {
                for kept in &entry {
                    out.push_str(kept);
                    out.push('\n');
                }
                out.push('\n');
            }
            in_header = false;
            entry.clear();
        }
        if !line.trim().is_empty() {
            entry.push(line);
        }
    }
    out
}

/// The hash over `lockfiles` (`(path, text)`), in the order given.
pub fn deps_hash(lockfiles: &[(&str, &str)]) -> String {
    let mut input = String::new();
    for (path, text) in lockfiles {
        input.push_str(&format!("# {path}\n"));
        input.push_str(&dependency_entries(text));
    }
    sha256_hex(input.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lockfile(member_version: &str, serde_version: &str) -> String {
        format!(
            "# generated\nversion = 4\n\n[[package]]\nname = \"member\"\nversion = \
             \"{member_version}\"\ndependencies = [\n \"serde\",\n]\n\n[[package]]\nname = \
             \"serde\"\nversion = \"{serde_version}\"\nsource = \
             \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"00\"\n"
        )
    }

    #[test]
    fn member_entries_are_left_out() {
        let entries = dependency_entries(&lockfile("0.1.0", "1.0.0"));
        assert_eq!(
            entries,
            "# generated\nversion = 4\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.0\"\n\
             source = \"registry+https://github.com/rust-lang/crates.io-index\"\n\
             checksum = \"00\"\n\n"
        );
    }

    #[test]
    fn a_member_version_bump_keeps_the_hash() {
        let before = deps_hash(&[("Cargo.lock", &lockfile("0.1.0", "1.0.0"))]);
        let after = deps_hash(&[("Cargo.lock", &lockfile("0.2.0", "1.0.0"))]);
        assert_eq!(before, after);
        assert_eq!(before.len(), 64);
    }

    #[test]
    fn a_dependency_change_or_another_lockfile_changes_the_hash() {
        let before = deps_hash(&[("Cargo.lock", &lockfile("0.1.0", "1.0.0"))]);
        let upgraded = deps_hash(&[("Cargo.lock", &lockfile("0.1.0", "1.0.1"))]);
        assert_ne!(before, upgraded);
        let text = lockfile("0.1.0", "1.0.0");
        let both = deps_hash(&[("Cargo.lock", &text), ("b/Cargo.lock", &text)]);
        assert_ne!(before, both);
    }
}
