mod changelog;
mod files;
mod links;

use super::*;
use crate::tree::Kind;

fn messages(violations: &[Violation]) -> Vec<String> {
    violations.iter().map(Violation::to_string).collect()
}

fn file_entries(paths: &[&str]) -> Vec<Entry> {
    paths
        .iter()
        .map(|path| Entry::new(*path, Kind::File))
        .collect()
}

#[test]
fn every_rule_contributes_to_the_repo_check() {
    let entries = file_entries(&["README.md"]);
    let markdown = vec![("README.md".to_owned(), "[gone](gone.md)".to_owned())];
    let text_files = vec![("deny.toml".to_owned(), "x = 'C:\\Users\\me'".to_owned())];
    let inputs = Inputs {
        entries: &entries,
        root_manifest: Some("[workspace.package]\nversion = \"1.0.0\"\n"),
        license: Some(b"not the licence"),
        changelog: Some("# Changelog\n\n## 0.9.0\n"),
        agents: Some("# Agents\n"),
        markdown: &markdown,
        text_files: &text_files,
        rust_sources: &[],
        user: None,
    };
    let found = messages(&check(&inputs));
    let required = super::files::REQUIRED_FILES.len() - 1;
    assert_eq!(found.len(), required + 5, "{found:#?}");
    assert!(found[required].starts_with("LICENSE: SHA-256 is "));
    assert!(found[required + 1].starts_with("CHANGELOG.md: line 3: the first heading"));
    assert!(found[required + 2].starts_with("README.md: line 1: link `gone.md`"));
    assert!(found[required + 3].starts_with("deny.toml: line 1: absolute machine path"));
    assert!(found[required + 4].starts_with("AGENTS.md: the Git authority paragraph"));
}
