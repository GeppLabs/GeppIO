use super::super::readable::*;
use super::{messages, metadata};
use crate::metadata::Target;

const FILE: &str = "../GeppUI/src/geppui/src/a.rs";
const RULE: &str =
    "these checks and the compiler would read the file in two ways (docs/architecture/crates.md)";

#[test]
fn a_first_line_the_compiler_drops_is_refused() {
    for source in [
        "#!/*\ninclude!(\"../../../a.rs\");\n",
        "#!/ \"\ninclude!(\"../../../a.rs\");\n",
        "#! [allow(dead_code)]\n",
        "---\n/*\n---\ninclude!(\"../../../a.rs\");\n",
        "\n  ---\n\"\n---\n",
    ] {
        assert_eq!(
            messages(&check_readable(FILE, source)),
            [format!(
                "{FILE}: line 1: starts with a line that is not Rust: remove it (an attribute \
                 starts with `#![`, without a space); {RULE}"
            )],
            "{source}"
        );
    }
    for source in [
        "",
        "#![allow(dead_code)]\n",
        "// ---\nfn a() { b - - -1 }\n",
    ] {
        assert!(check_readable(FILE, source).is_empty(), "{source}");
    }
}

/// The first two are spaces for the compiler alone, the third is dropped at the start of a
/// file, the fourth goes on with a name for the compiler alone and the last for both.
#[test]
fn a_character_outside_ascii_in_the_code_is_refused() {
    for (character, written) in [
        ('\u{200e}', "200e"),
        ('\u{200f}', "200f"),
        ('\u{feff}', "feff"),
        ('\u{301}', "301"),
        ('\u{e9}', "e9"),
    ] {
        let source = format!("fn a() {{}}\ninclude{character}!(\"../../../a.rs\");\n");
        assert_eq!(
            messages(&check_readable(FILE, &source)),
            [format!(
                "{FILE}: line 2: `\\u{{{written}}}` in the code: write it in ASCII; {RULE}"
            )]
        );
    }
    let text =
        "// \u{200e}\n/* \u{e9} */ const A: &str = \"\u{200f}\";\nconst B: char = '\u{e9}';\n";
    assert!(check_readable(FILE, text).is_empty());
}

/// Before edition 2021 `cr"\""` is a name and a string: the scan would lose the string's end.
#[test]
fn a_crate_of_another_edition_is_refused() {
    let mut metadata = metadata(&[("a", &[]), ("outside", &[])], &["a"], &[]);
    let target = |edition: &str| Target {
        name: "a".to_owned(),
        kind: vec!["lib".to_owned()],
        src_path: format!("src/a/{edition}.rs"),
        edition: edition.to_owned(),
    };
    metadata.packages[0].targets = vec![target("2024"), target("2018"), target("2027")];
    // What a registry's crate is compiled as is its own matter.
    metadata.packages[1].targets = vec![target("2015")];
    let refused = |edition: &str| {
        format!(
            "src/a/Cargo.toml: `src/a/{edition}.rs` is compiled as edition {edition}: every \
             crate is of edition 2024; {RULE}"
        )
    };
    assert_eq!(
        messages(&check_editions(&metadata)),
        [refused("2018"), refused("2027")]
    );
}

#[test]
fn the_engine_module_is_of_the_same_edition() {
    let root = "[workspace.package]\nedition = \"2024\"\n";
    let member = "[package]\nname = \"g\"\nedition.workspace = true\n";
    for text in [root, member] {
        assert!(
            check_manifest_edition("Cargo.toml", text).is_empty(),
            "{text}"
        );
    }
    let rule = format!(
        "the module's edition is 2024, named once in the root's `[workspace.package]` and taken \
         by each member with `edition.workspace = true`; {RULE}"
    );
    for (text, place) in [
        ("[package]\nname = \"g\"\n", ""),
        ("[workspace.package]\nedition = \"2021\"\n", "line 2: "),
        ("[package]\nedition = \"2024\"\n", "line 2: "),
        (
            "[package]\nedition.workspace = true\n[lib]\nedition = \"2018\"\n",
            "line 4: ",
        ),
    ] {
        assert_eq!(
            messages(&check_manifest_edition("Cargo.toml", text)),
            [format!("Cargo.toml: {place}{rule}")],
            "{text}"
        );
    }
}
