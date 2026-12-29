use super::super::containment::*;
use super::{Inputs, beside, check, messages, metadata};
use crate::metadata::{Metadata, Target};
use crate::report::Violation;
use crate::tree::{Entry, Kind};

const LIBRARY: &str = "../GeppUI/src/geppui";
const MANIFEST: &str = "../GeppUI/src/geppui/Cargo.toml";
const FILE: &str = "../GeppUI/src/geppui/src/editor/view.rs";
const RULE: &str =
    "these checks read a library's code only in its own folder (docs/architecture/crates.md)";

fn target(kind: &[&str], src_path: &str) -> Target {
    Target {
        name: "sample".to_owned(),
        kind: kind.iter().map(|word| (*word).to_owned()).collect(),
        src_path: src_path.to_owned(),
        edition: "2024".to_owned(),
    }
}

/// The one target of a library as it must be.
fn plain() -> Target {
    target(&["lib"], "../GeppUI/src/geppui/src/lib.rs")
}

/// `geppui` as cargo reports it, with `targets`.
fn library(targets: Vec<Target>) -> Metadata {
    let mut metadata = beside(metadata(&[("geppui", &[])], &[], &[]), &["geppui"]);
    metadata.packages[0].targets = targets;
    metadata
}

/// What `check_targets` says of `geppui` with `targets`, without the manifest and the rule
/// around it.
fn said(targets: Vec<Target>) -> Vec<String> {
    findings(&library(targets))
}

fn findings(metadata: &Metadata) -> Vec<String> {
    messages(&check_targets(metadata))
        .iter()
        .map(|message| {
            message
                .strip_prefix(&format!("{MANIFEST}: `geppui` "))
                .and_then(|rest| rest.strip_suffix(&format!("; {RULE}")))
                .unwrap_or_else(|| panic!("{message}"))
                .to_owned()
        })
        .collect()
}

/// The violations of [`FILE`] holding `source`, as `line: what`.
fn found(source: &str) -> Vec<String> {
    messages(&check_source(FILE, source))
        .iter()
        .map(|message| {
            message
                .strip_prefix(&format!("{FILE}: line "))
                .and_then(|rest| rest.strip_suffix(&format!("; {RULE}")))
                .unwrap_or_else(|| panic!("{message}"))
                .replace(": the library ", ": ")
        })
        .collect()
}

/// The other tests call each rule by itself: this one confirms that `check policy` runs them.
#[test]
fn the_whole_check_runs_the_rules_of_the_libraries_code() {
    let mut script = target(&["custom-build"], "../GeppUI/src/geppui/gen.rs");
    script.edition = "2018".to_owned();
    let guest = "src/geppio-plugin-engine/module/guest/Cargo.toml";
    let violations = check(&Inputs {
        metadata: &library(vec![plain(), script]),
        root_manifest: None,
        member_manifests: &[],
        engine_manifests: &[(guest.to_owned(), Some("[package]\n".to_owned()))],
        lockfiles: &[],
        entries: &[],
        library_entries: &[Entry::new("../GeppUI/src/geppui/target", Kind::Directory)],
        rust_sources: &[(FILE.to_owned(), "#!\ninclude!(\"a.rs\");".to_owned())],
        test_manifests: &[],
    });
    let places: Vec<&str> = violations
        .iter()
        .filter(|violation| violation.to_string().ends_with(RULE))
        .map(|violation| violation.path.as_str())
        .collect();
    assert_eq!(places, [MANIFEST, "../GeppUI/src/geppui/target", FILE]);
    // And the rules that make these checks read a file as the compiler does.
    for (path, what) in [
        (MANIFEST, "compiled as edition 2018"),
        (guest, "the module's edition is 2024"),
        (FILE, "a line that is not Rust"),
    ] {
        let found =
            |violation: &&Violation| violation.path == path && violation.message.contains(what);
        assert_eq!(violations.iter().filter(found).count(), 1, "{what}");
    }
}

#[test]
fn a_plain_library_with_its_own_tests_passes() {
    let own = vec![
        plain(),
        target(&["test"], "../GeppUI/src/geppui/tests/keys.rs"),
        target(&["bench"], "../GeppUI/src/geppui/benches/a.rs"),
        target(&["example"], "../GeppUI/src/geppui/examples/a.rs"),
    ];
    assert_eq!(said(own), Vec::<String>::new());
    // The rule is the libraries': a crate of this repository may have a build script.
    let mut own_crate = metadata(&[("geppio-i18n", &[])], &["geppio-i18n"], &[]);
    own_crate.packages[0].targets = vec![target(&["custom-build"], "src/geppio-i18n/build.rs")];
    assert!(check_targets(&own_crate).is_empty());
}

#[test]
fn a_library_with_a_build_script_is_refused() {
    let script = target(&["custom-build"], "../GeppUI/src/geppui/gen.rs");
    assert_eq!(
        said(vec![plain(), script]),
        [
            "has a build script, `../GeppUI/src/geppui/gen.rs`: remove it, since it runs code \
             of its own in every build"
        ]
    );
}

#[test]
fn a_library_that_links_is_refused() {
    let mut metadata = library(vec![plain()]);
    metadata.packages[0].links = Some("native".to_owned());
    assert_eq!(
        findings(&metadata),
        ["links the native library `native`: remove `links` from its manifest"]
    );
}

#[test]
fn a_library_whose_source_is_elsewhere_is_refused() {
    for source in [
        "../GeppUI/shared/lib.rs",
        "../GeppUI/src/geppui/../shared/lib.rs",
        // Inside the folder too: the library's root is one file.
        "../GeppUI/src/geppui/src/main_lib.rs",
        "C:/elsewhere/lib.rs",
    ] {
        assert_eq!(
            said(vec![target(&["lib"], source)]),
            [format!(
                "is built from `{source}`, not from `{LIBRARY}/src/lib.rs`: remove `path` from \
                 `[lib]`"
            )]
        );
    }
    for source in [
        "../GeppUI/src/geppui/../shared/keys.rs",
        "../GeppUI/src/geppui-board/tests/keys.rs",
        "../GeppUI/src/geppui/tests/../../../shared/keys.rs",
    ] {
        assert_eq!(
            said(vec![plain(), target(&["test"], source)]),
            [format!(
                "has the test `sample` in `{source}`: move that file into `{LIBRARY}`"
            )]
        );
    }
    assert_eq!(
        said(Vec::new()),
        ["must have exactly one library target, `../GeppUI/src/geppui/src/lib.rs`"]
    );
}

#[test]
fn a_library_that_is_a_macro_crate_is_refused() {
    let macros = target(&["proc-macro"], "../GeppUI/src/geppui/src/lib.rs");
    assert_eq!(
        said(vec![macros]),
        ["is a macro crate, whose code runs in the compiler: remove `proc-macro` from `[lib]`"]
    );
}

#[test]
fn a_library_with_a_program_is_refused() {
    let program = target(&["bin"], "../GeppUI/src/geppui/src/main.rs");
    assert_eq!(
        said(vec![plain(), program]),
        ["has the program `sample`: move it to a crate of its own in GeppUI"]
    );
}

#[test]
fn an_unknown_target_kind_is_refused() {
    for kinds in [
        &["cdylib"][..],
        &["staticlib"],
        &["dylib"],
        &["rlib"],
        &["lib", "cdylib"],
        &["component"],
        &[],
    ] {
        assert_eq!(
            said(vec![target(kinds, "../GeppUI/src/geppui/src/lib.rs")]),
            [format!(
                "has a target of kind `{}`: a library's only kind is `lib`, without \
                 `crate-type`",
                kinds.join("`, `")
            )]
        );
    }
}

#[test]
fn a_path_attribute_in_a_library_is_refused() {
    let source = [
        "#[path = \"../../../shared.rs\"] mod a;",
        "#[cfg_attr(windows, path = \"b.rs\")]",
        "mod b;",
        "#[cfg_attr(all(windows, test), cfg_attr(test, path = \"c.rs\"))] mod c;",
        "#![path = \"d\"]",
        "# [ r#path = r\"e.rs\" ] mod e;",
        "macro_rules! m { ($p:literal) => { #[path = $p] mod f; } }",
    ]
    .join("\n");
    let expected: Vec<String> = [1, 2, 4, 5, 6, 7]
        .iter()
        .map(|line| {
            format!(
                "{line}: uses a `path` attribute: put the module's file where its `mod` looks \
                 for it"
            )
        })
        .collect();
    assert_eq!(found(&source), expected);
    // Every Rust file of the libraries, tests included; no other crate's.
    for path in [
        "../GeppUI/src/geppui-board/tests/keys.rs",
        "../GeppUI/src/geppui-text/src/lib.rs",
        "../GeppUI/src/loose.rs",
    ] {
        assert_eq!(check_source(path, &source).len(), expected.len(), "{path}");
    }
    assert!(check_source("src/geppio-plugin-api/tests/recorded/common.rs", &source).is_empty());
}

#[test]
fn an_include_in_a_library_is_refused() {
    let source = [
        "include!(\"parts/a.rs\");",
        "std :: include ! [ \"b.rs\" ];",
        "const C: u8 = r#include! { \"c.rs\" };",
    ]
    .join("\n");
    let expected: Vec<String> = (1..=3)
        .map(|line| format!("{line}: uses `include!`: make the file a module, with `mod`"))
        .collect();
    assert_eq!(found(&source), expected);
    // Its argument may be a macro's variable, delimiters and all.
    assert_eq!(
        found("macro_rules! part { ($file:tt) => { include! $file }; }"),
        ["1: uses `include!`: make the file a module, with `mod`"]
    );
    // Under another name the call would not show.
    let renamed = "use std::include as take;\nuse core::{fmt, include_str as text};\n";
    assert_eq!(
        found(renamed),
        [
            "1: gives `include!` another name: call it by its own",
            "2: gives `include_str!` another name: call it by its own",
        ]
    );
}

#[test]
fn an_included_file_outside_the_library_is_refused() {
    // The file lies two folders below the library's: `../../` is the library's folder.
    for (path, literal) in [
        (
            "../../../geppui-board/a.txt",
            "\"../../../geppui-board/a.txt\"",
        ),
        ("../../../geppui/a.txt", "\"../../../geppui/a.txt\""),
        ("a/../../../../a.txt", "\"a/../../../../a.txt\""),
        ("..\\..\\..\\a.txt", "\"..\\\\..\\\\..\\\\a.txt\""),
        ("../../../a.txt", "\"\\x2e./../../a.txt\""),
        ("../../../a.txt", "\"\\u{2_e}./\\u{2e_}./../a.txt\""),
        ("/a.txt", "\"/a.txt\""),
        ("C:/a.txt", "\"C:/a.txt\""),
        ("C:a.txt", "r\"C:a.txt\""),
    ] {
        for name in ["include_str", "include_bytes"] {
            assert_eq!(
                found(&format!("\nconst A: &[u8] = {name}!({literal});")),
                [format!(
                    "2: reads `{path}` with `{name}!`, outside `{LIBRARY}`: move that file into \
                     the library's folder"
                )]
            );
        }
    }
    // The path starts at the file: one folder up from the library's root leaves it.
    let root = "../GeppUI/src/geppui/src/lib.rs";
    let readme = |path: &str| format!("#![doc = include_str!(\"{path}\")]");
    assert!(check_source(root, &readme("../README.md")).is_empty());
    assert_eq!(check_source(root, &readme("../../README.md")).len(), 1);
}

#[test]
fn an_included_file_inside_the_library_is_allowed() {
    let source = [
        "const A: &str = include_str!(\"a.txt\");",
        "const B: &[u8] = include_bytes!(\"../../icons/b.svg\");",
        "const C: &[u8] = std::include_bytes![ \"./c/../c.bin\", ];",
        "const D: &str = include_str!(",
        "    // The text.",
        "    r#\"d.txt\"#,",
        ");",
        "macro_rules! text { () => { include_str!(\"e.txt\") } }",
        "const F: &str = include_str!(\"../../f.txt\");",
    ]
    .join("\n");
    assert_eq!(found(&source), Vec::<String>::new());
}

#[test]
fn an_include_that_is_not_a_literal_is_refused() {
    for argument in [
        "concat!(\"../\", \"a.txt\")",
        "concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/a.txt\")",
        "env!(\"A\")",
        "$path",
        "A",
        "b\"a.txt\"",
        "\"a.txt\" \"b.txt\"",
        "",
        // A raw string says nothing a plain one does not; with `..` it is refused as it is.
        "r\"../a.txt\"",
        "r#\"..\\..\\..\\a.txt\"#",
    ] {
        for name in ["include_str", "include_bytes"] {
            assert_eq!(
                found(&format!("const A: &[u8] = {name}!({argument});")),
                [format!(
                    "1: calls `{name}!` with a path these checks do not follow: give it one \
                     plain string literal, without `concat!`, `env!`, a macro's variable or a \
                     raw string with `..`"
                )],
                "{argument}"
            );
        }
    }
}

/// `include_str! $file` takes the delimiters from the macro's caller.
#[test]
fn an_include_whose_argument_is_a_variable_is_refused() {
    for name in ["include_str", "include_bytes"] {
        let source = format!("macro_rules! part {{ ($file:tt) => {{ {name}! $file }}; }}");
        let found = found(&source);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with(&format!("1: calls `{name}!` with a path")));
    }
}

/// The compiler starts the path at the file that uses the macro, so `..` could leave the
/// library from there although it does not from here.
#[test]
fn an_include_with_parent_folders_in_a_macro_is_refused() {
    let source = "macro_rules! text { ($n:ident) => {\n    const $n: &str = \
                  include_str!(\"../a.txt\");\n} }\nconst A: &str = include_str!(\"../a.txt\");\n";
    assert_eq!(
        found(source),
        [
            "2: calls `include_str!` with `..` in a macro's definition, where the path starts \
             at each file that uses the macro: call it outside the macro"
        ]
    );
}

#[test]
fn a_comment_or_a_string_that_names_them_passes() {
    let source = [
        "// #[path = \"../x.rs\"] include!(\"../x.rs\")",
        "/* include_str!(concat!(\"a\")) */",
        "/// Never `include!(\"../x.rs\")`.",
        "const A: &str = \"#[path = \\\"../x.rs\\\"] include!(x)\";",
        "const B: &str = r#\"include_bytes!(\"../../../x\")\"#;",
        // The same words as ordinary names.
        "let path = \"../x.rs\"; f(path = \"../x.rs\");",
        "fn include(&self, include: bool) -> bool { include != self.include(path) }",
        "#[doc(alias = \"path\")] mod path;",
        "macro_rules! include { () => {} }",
    ]
    .join("\n");
    assert_eq!(found(&source), Vec::<String>::new());
}

#[test]
fn a_skipped_folder_under_a_library_is_refused() {
    let own = [
        Entry::new("../GeppUI/src/geppui", Kind::Directory),
        Entry::new("../GeppUI/src/geppui/src/target.rs", Kind::File),
        Entry::new("../GeppUI/src/geppui/src/targets", Kind::Directory),
        Entry::new("../GeppUI/src/geppui/README.RST", Kind::File),
    ];
    assert!(check_tree(&own).is_empty());
    let skipped = [
        Entry::new("../GeppUI/src/geppui-board/.git", Kind::File),
        Entry::new("../GeppUI/src/geppui/.local", Kind::Directory),
        Entry::new("../GeppUI/src/geppui/src/target", Kind::Directory),
        Entry::new("../GeppUI/src/geppui/target", Kind::Link),
    ];
    let expected: Vec<String> = skipped
        .iter()
        .map(|entry| {
            format!(
                "{}: the checks skip every entry with this name: move it out of the libraries' \
                 folders; {RULE}",
                entry.path
            )
        })
        .collect();
    assert_eq!(messages(&check_tree(&skipped)), expected);
}

/// `mod view;` finds `view.RS` where letter case does not count, and the source rules, which
/// read the `.rs` files, would not.
#[test]
fn a_rust_file_with_another_letter_case_is_refused() {
    let entries = [
        Entry::new("../GeppUI/src/geppui/src/view.RS", Kind::File),
        Entry::new("../GeppUI/src/geppui/src/view.rs", Kind::File),
        Entry::new("../GeppUI/src/geppui/src/folder.Rs", Kind::Directory),
    ];
    assert_eq!(
        messages(&check_tree(&entries)),
        [format!(
            "../GeppUI/src/geppui/src/view.RS: a module's file on a system that ignores letter \
             case, but not one the checks read: write its extension `.rs`; {RULE}"
        )]
    );
}
