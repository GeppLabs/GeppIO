//! One size limit per file kind, in bytes, defined here only. The reader refuses a file above
//! its kind's limit before reading it, and the format's codec (`geppio-core`) takes the same
//! constant, so the two never disagree.

const KIB: usize = 1024;
const MIB: usize = 1024 * KIB;

/// `preferences.json`.
pub const PREFERENCES: usize = 64 * KIB;
/// `workbench.json`, and a workbench document imported from a file.
pub const WORKBENCH: usize = 64 * KIB;
/// `workspace-session.json`.
pub const WORKSPACE_SESSION: usize = 512 * KIB;
/// A `.geppio-layout.json` composition file.
pub const COMPOSITION: usize = 64 * KIB;
/// A project's `.geppio/tools.json`.
pub const PROJECT_REPORTS: usize = 64 * KIB;
/// A text document opened from a project, a byte-order mark included.
pub const DOCUMENT: usize = MIB;
/// The JSON header of `draft-recovery`.
pub const DRAFT_RECOVERY_HEADER: usize = 16 * KIB;
/// The copies of unsaved drafts in `draft-recovery`, together: eight documents.
pub const DRAFT_COPIES: usize = 8 * DOCUMENT;
/// `draft-recovery`: its 4-byte header length, the header and the copies.
pub const DRAFT_RECOVERY: usize = 4 + DRAFT_RECOVERY_HEADER + DRAFT_COPIES;
/// `projects.json`: the projects GeppIO knows. Its owner (`geppio-core`) bounds each project so
/// that the largest file it can write fits.
pub const PROJECTS: usize = 4 * MIB;
/// A plugin's manifest, `geppio-plugin.json`, a byte-order mark included. The plugin contract
/// (`geppio-plugin-api`) holds the same limit; the first crate that sees both checks they agree.
pub const PLUGIN_MANIFEST: usize = 64 * KIB;
/// One of a plugin's text tables, a byte-order mark included; the contract's limit too.
pub const PLUGIN_TEXTS: usize = 64 * KIB;
/// One of a plugin's view files, a byte-order mark included; the contract's limit too.
pub const PLUGIN_VIEW: usize = 256 * KIB;
/// A plugin's entry file, its bundle.
pub const PLUGIN_BUNDLE: usize = 2 * MIB;
/// `plugin-grants.json`: the grants the person gave plugins. Its owner (`geppio-plugin-host`)
/// bounds the number of grants so that the largest file it can write fits.
pub const PLUGIN_GRANTS: usize = 3 * MIB;
/// A plugin's own data file in `plugin-data`: its 1 MiB of keys and values written as the host
/// writes them, plus what the file adds around them (its owner, quotes, separators). Its owner
/// (`geppio-plugin-host`) checks that the largest file the storage budget allows fits.
pub const PLUGIN_DATA: usize = MIB + 16 * KIB;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_the_documented_sizes() {
        assert_eq!(PREFERENCES, 65_536);
        assert_eq!(WORKBENCH, 65_536);
        assert_eq!(WORKSPACE_SESSION, 524_288);
        assert_eq!(COMPOSITION, 65_536);
        assert_eq!(PROJECT_REPORTS, 65_536);
        assert_eq!(DOCUMENT, 1_048_576);
        assert_eq!(DRAFT_RECOVERY_HEADER, 16_384);
        assert_eq!(DRAFT_RECOVERY, 8 * 1_048_576 + 16_384 + 4);
        assert_eq!(PROJECTS, 4_194_304);
        assert_eq!(PLUGIN_MANIFEST, 65_536);
        assert_eq!(PLUGIN_TEXTS, 65_536);
        assert_eq!(PLUGIN_VIEW, 262_144);
        assert_eq!(PLUGIN_BUNDLE, 2_097_152);
        assert_eq!(PLUGIN_DATA, 1_064_960);
        assert_eq!(PLUGIN_GRANTS, 3_145_728);
    }
}
