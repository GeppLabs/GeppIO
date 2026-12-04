use super::super::changelog::*;
use super::messages;

const MANIFEST: &str = "[workspace]\n\n[workspace.package]\nversion = \"0.2.0-beta.2\"\n";

#[test]
fn a_changelog_headed_by_the_workspace_version_passes() {
    let changelog = "# Changelog\n\n## 0.2.0-beta.2\n\n- b\n\n## 0.2.0-beta.1\n\n- a\n";
    assert!(check(Some(changelog), Some(MANIFEST)).is_empty());
    assert_eq!(workspace_version(MANIFEST).as_deref(), Some("0.2.0-beta.2"));
}

#[test]
fn a_first_heading_other_than_the_version_fails() {
    let changelog = "# Changelog\n\n## 0.2.0-beta.1\n\n## 0.2.0-beta.2\n";
    assert_eq!(
        messages(&check(Some(changelog), Some(MANIFEST))),
        vec![
            "CHANGELOG.md: line 3: the first heading is `0.2.0-beta.1`; the workspace version is \
             `0.2.0-beta.2`"
        ]
    );
}

#[test]
fn repeated_headings_fail_and_fenced_ones_are_ignored() {
    let changelog = "## 0.2.0-beta.2\n```\n## 0.2.0-beta.2\n```\n## 0.1.0\n## 0.1.0\n";
    assert_eq!(
        messages(&check(Some(changelog), Some(MANIFEST))),
        vec!["CHANGELOG.md: line 6: heading `0.1.0` appears more than once"]
    );
}

#[test]
fn a_missing_version_or_changelog_fails() {
    assert_eq!(
        messages(&check(None, Some("[package]\nversion = \"1\"\n"))),
        vec![
            "Cargo.toml: no readable `[workspace.package]` version",
            "CHANGELOG.md: file not found"
        ]
    );
    assert_eq!(
        messages(&check(Some("# Changelog\n"), Some(MANIFEST))),
        vec!["CHANGELOG.md: no `## ` version heading"]
    );
}
