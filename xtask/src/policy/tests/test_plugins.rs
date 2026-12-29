use super::super::test_plugins::*;
use super::super::{Inputs, check};
use super::messages;
use crate::metadata::Metadata;

const ROOT: &str = "src/geppio/src/main.rs";
const OWN: &str = "src/geppio/src/test_plugins.rs";
const FILE: &str = "src/geppio/src/plugins_ui.rs";
const DECLARED: &str = "mod a;\n#[cfg(feature = \"automation\")]\nmod test_plugins;\nmod b;\n";

fn found(path: &str, source: &str) -> Vec<String> {
    messages(&check_test_plugins(path, source))
}

#[test]
fn the_test_plugins_are_declared_for_the_test_build_alone() {
    assert!(found(ROOT, DECLARED).is_empty());
    assert!(found(ROOT, &DECLARED.replace('\n', "\r\n")).is_empty());
    assert!(found(ROOT, "mod plugins_ui;\n").is_empty());
    let said = |path: &str, line: usize| {
        format!(
            "{path}: line {line}: `main.rs` alone declares `test_plugins`, once, right under \
             `#[cfg(feature = \"automation\")]`: a shipped executable does not have it \
             (docs/architecture/security.md)"
        )
    };
    let always = DECLARED.replace("#[cfg(feature = \"automation\")]\n", "");
    assert_eq!(found(ROOT, &always), [said(ROOT, 2)]);
    let never_shipped = DECLARED.replace("feature = \"automation\"", "debug_assertions");
    assert_eq!(found(ROOT, &never_shipped), [said(ROOT, 3)]);
    let either = DECLARED.replace(
        "feature = \"automation\"",
        "any(feature = \"automation\", windows)",
    );
    assert_eq!(found(ROOT, &either), [said(ROOT, 3)]);
    let twice = format!("{DECLARED}#[path = \"x.rs\"]\npub mod test_plugins;\n");
    assert_eq!(found(ROOT, &twice), [said(ROOT, 3), said(ROOT, 6)]);
    assert_eq!(found(FILE, DECLARED), [said(FILE, 3)]);
}

/// Under another name the module would be in every build.
#[test]
fn nobody_brings_the_test_plugins_in_by_their_path() {
    let said = |path: &str, line: usize| {
        format!(
            "{path}: line {line}: names the file of the test plugins by its path: only \
             `mod test_plugins;` in `main.rs` brings it in, for the test build \
             (docs/architecture/security.md)"
        )
    };
    for source in [
        "mod a;\n#[path = \"test_plugins.rs\"]\nmod demo;\n",
        "mod a;\n#[path = \"../src/test_plugins.rs\"]\nmod demo;\n",
        "mod a;\ninclude!(\"test_plugins.rs\");\n",
        "mod a;\n#[cfg_attr(windows, path = r\"..\\src\\test_plugins.rs\")]\nmod demo;\n",
    ] {
        for path in [ROOT, FILE, "src/geppio-app-core/src/lib.rs"] {
            assert_eq!(found(path, source), [said(path, 2)], "{source}");
        }
    }
    let other = "#[path = \"plugins_start/tests.rs\"]\nmod demo;\n// test_plugins.rs\n";
    assert!(found(FILE, other).is_empty());
}

#[test]
fn nothing_else_holds_the_files_of_the_test_plugins() {
    let source = "const A: &[u8] =\n    include_bytes!(\"../../geppio-plugin-engine/tests/plugins/ticker/main.js\");\n";
    let said = |path: &str| {
        format!(
            "{path}: line 2: only `test_plugins.rs` holds the files of the engine's test plugins: \
             a shipped executable has none (docs/architecture/security.md)"
        )
    };
    for path in [FILE, ROOT, "src/geppio-app-core/src/plugins/mod.rs"] {
        assert_eq!(found(path, source), [said(path)]);
    }
    let by_the_other_bar = source.replace("tests/plugins", r"tests\\plugins");
    assert_eq!(found(FILE, &by_the_other_bar), [said(FILE)]);
    for free in [
        OWN,
        "src/geppio/src/plugins_start/tests.rs",
        "src/geppio-plugin-engine/tests/host/main.rs",
        "uitest/src/cases/plugins.rs",
    ] {
        assert!(found(free, source).is_empty(), "{free}");
    }
    assert!(found(FILE, "// tests/plugins/ticker/main.js\n").is_empty());
}

#[test]
fn nothing_else_of_the_application_gives_a_permission() {
    let allowed = [
        "use geppio_plugin_host::grants_file::FileProblem;",
        "use geppio_plugin_host::broker::{self, Standing};",
        "use geppio_plugin_host::{Installation, InstallationId};",
        "enum Ask { One } let grant = Ask::One;",
    ]
    .join("\n");
    assert!(
        found(FILE, &allowed).is_empty(),
        "{:#?}",
        found(FILE, &allowed)
    );
    let source = [
        "use geppio_plugin_host::grant::Ask;",
        "use geppio_plugin_host::{Clock, GrantStore};",
        "let f = geppio_plugin_host::GrantsFile::new(p, None);",
        "use geppio_plugin_host::*;",
        "use geppio_plugin_host::{self};",
        "use geppio_plugin_host as host;",
    ]
    .join("\n");
    let expected: Vec<String> = [
        (1, "names `geppio_plugin_host::grant`"),
        (2, "names `GrantStore`"),
        (3, "names `GrantsFile`"),
        (4, "names `geppio_plugin_host::*`"),
        (5, "names `geppio_plugin_host::self`"),
        (6, "renames `geppio_plugin_host`"),
    ]
    .iter()
    .map(|(line, what)| {
        format!(
            "{FILE}: line {line}: the application {what} outside `test_plugins.rs`: no person can \
             give a plugin a permission here yet, and nothing else may \
             (docs/architecture/security.md)"
        )
    })
    .collect();
    assert_eq!(found(FILE, &source), expected);
    for free in [
        OWN,
        "src/geppio/src/test_plugins/tests.rs",
        "src/geppio-app-core/src/plugins/cycle.rs",
    ] {
        assert!(found(free, &source).is_empty(), "{free}");
    }
}

/// `check policy` holds it over the sources it reads.
#[test]
fn check_policy_finds_test_plugins_in_every_build() {
    let sources = [(ROOT.to_owned(), "mod test_plugins;\n".to_owned())];
    let inputs = Inputs {
        metadata: &Metadata::default(),
        root_manifest: None,
        member_manifests: &[],
        engine_manifests: &[],
        lockfiles: &[],
        entries: &[],
        library_entries: &[],
        rust_sources: &sources,
        test_manifests: &[],
    };
    let own = found(ROOT, &sources[0].1);
    assert_eq!(own.len(), 1);
    assert!(messages(&check(&inputs)).contains(&own[0]));
}
