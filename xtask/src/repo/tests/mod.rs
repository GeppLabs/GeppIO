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
        declaration: Some("// geppio-plugin.d.ts: API 1.0.\nold\n"),
        rendered_declaration: "// geppio-plugin.d.ts: API 1.0.\nnew\n",
    };
    let found = messages(&check(&inputs));
    let required = super::files::REQUIRED_FILES.len() - 1;
    assert_eq!(found.len(), required + 7, "{found:#?}");
    assert!(found[required].starts_with("LICENSE: SHA-256 is "));
    assert!(found[required + 1].starts_with("CHANGELOG.md: line 3: the first heading"));
    assert!(found[required + 2].starts_with("README.md: line 1: link `gone.md`"));
    assert!(found[required + 3].starts_with("deny.toml: line 1: absolute machine path"));
    assert!(found[required + 4].starts_with("AGENTS.md: the Git authority paragraph"));
    assert!(found[required + 5].starts_with("AGENTS.md: the Git authority paragraph"));
    assert!(found[required + 6].starts_with("sdk/geppio-plugin.d.ts: line 2: not what"));
}

#[test]
fn the_declaration_file_is_what_the_contract_renders() {
    use super::files::check_declaration;
    let rendered = "// geppio-plugin.d.ts: API 1.0.\na\nb\n";
    assert!(check_declaration(Some(rendered), rendered).is_empty());
    assert_eq!(
        messages(&check_declaration(None, rendered)),
        ["sdk/geppio-plugin.d.ts: required file not found"]
    );
    let older = "// geppio-plugin.d.ts: API 0.9.\na\nb\n";
    assert_eq!(
        messages(&check_declaration(Some(older), rendered)),
        [
            "sdk/geppio-plugin.d.ts: line 1: not what the plugin contract renders \
             (geppio_plugin_api::dts::render); run `cargo run --locked -p xtask -- bless`"
        ]
    );
    let shorter = "// geppio-plugin.d.ts: API 1.0.\na\n";
    assert!(messages(&check_declaration(Some(shorter), rendered))[0].contains("line 3:"));
    let crlf = rendered.replace('\n', "\r\n");
    assert_eq!(check_declaration(Some(&crlf), rendered).len(), 1);
}
