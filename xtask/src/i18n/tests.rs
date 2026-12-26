use super::*;

const EN_TEXT: &str = "{\n \"common.close\": \"Close\",\n \"edit.saved\": \"Saved {0}.\"\n}\n";
const PT_TEXT: &str = "{\n \"common.close\": \"Fechar\",\n \"edit.saved\": \"{0} salvo.\"\n}\n";
/// Uses both ids by their variants.
const USES: &str = "fn f(tr: Tr) { tr.t(Msg::CommonClose); toast(tr.t(Msg::EditSaved)); }\n";

fn sources(files: &[(&str, &str)]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect()
}

fn run(en: Option<&str>, pt_br: Option<&str>, files: &[(&str, &str)]) -> Vec<String> {
    run_with(en, pt_br, files, None)
}

fn run_with(
    en: Option<&str>,
    pt_br: Option<&str>,
    files: &[(&str, &str)],
    allowlist: Option<&str>,
) -> Vec<String> {
    run_contract(en, pt_br, files, allowlist, &[])
}

fn run_contract(
    en: Option<&str>,
    pt_br: Option<&str>,
    files: &[(&str, &str)],
    allowlist: Option<&str>,
    contract: &[&str],
) -> Vec<String> {
    let sources = sources(files);
    check(&Inputs {
        en,
        pt_br,
        rust_sources: &sources,
        allowlist,
        contract,
    })
    .iter()
    .map(Violation::to_string)
    .collect()
}

#[test]
fn used_canonical_catalogs_pass() {
    assert_eq!(
        run(Some(EN_TEXT), Some(PT_TEXT), &[("src/a/src/lib.rs", USES)]),
        Vec::<String>::new()
    );
}

#[test]
fn an_id_the_plugin_contract_names_is_used_and_must_exist() {
    // The contract names `edit.saved` by its id; no source names its variant.
    let one_use = "fn f(tr: Tr) { tr.t(Msg::CommonClose); }\n";
    let files = [("src/a/src/lib.rs", one_use)];
    assert_eq!(
        run_contract(Some(EN_TEXT), Some(PT_TEXT), &files, None, &["edit.saved"]),
        Vec::<String>::new()
    );
    assert_eq!(
        run_contract(
            Some(EN_TEXT),
            Some(PT_TEXT),
            &files,
            None,
            &["edit.saved", "plugins.x"]
        ),
        vec![
            "src/geppio-i18n/locales/en.json: id `plugins.x` is missing: the plugin contract \
             names it (src/geppio-plugin-api/src/messages.rs)",
            "src/geppio-i18n/locales/pt-BR.json: id `plugins.x` is missing: the plugin contract \
             names it (src/geppio-plugin-api/src/messages.rs)",
        ]
    );
}

#[test]
fn an_unused_id_fails() {
    // A pt-BR sentence in the source no longer counts as a use of its id.
    let unused_text = USES.replace("toast(tr.t(Msg::EditSaved))", "toast(\"Saved\")");
    let found = run(
        Some(EN_TEXT),
        Some(PT_TEXT),
        &[("src/a/src/lib.rs", &unused_text)],
    );
    assert_eq!(
        found,
        vec![
            "src/geppio-i18n/locales/en.json: id `edit.saved` is not used: `Msg::EditSaved` \
             appears in no non-test source under src/ (docs/development/text.md)"
        ]
    );
}

#[test]
fn uses_in_tests_comments_and_other_folders_do_not_count() {
    let in_test = format!("fn g() {{}}\n#[cfg(test)]\n{USES}");
    let commented = "// Msg::CommonClose Msg::EditSaved\nfn g() {}\n";
    for files in [
        vec![("src/a/src/tests.rs", USES)],
        vec![("src/a/tests/case.rs", USES)],
        vec![("src/a/src/lib.rs", in_test.as_str())],
        vec![("src/a/src/lib.rs", commented)],
    ] {
        assert_eq!(
            run(Some(EN_TEXT), Some(PT_TEXT), &files).len(),
            2,
            "{files:?}"
        );
    }
}

#[test]
fn ids_missing_from_one_catalog_fail() {
    let fewer = "{\n \"common.close\": \"Close\"\n}\n";
    let found = run(Some(fewer), Some(PT_TEXT), &[("src/a/src/lib.rs", USES)]);
    assert_eq!(
        found,
        vec![
            "src/geppio-i18n/locales/en.json: id `edit.saved` is missing (it is in \
             src/geppio-i18n/locales/pt-BR.json)"
        ]
    );
    let extra = EN_TEXT.replace("\n}\n", ",\n \"edit.unsaved\": \"Unsaved\"\n}\n");
    let found = run(Some(&extra), Some(PT_TEXT), &[("src/a/src/lib.rs", USES)]);
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found[0].contains("pt-BR.json: id `edit.unsaved` is missing"));
    assert!(found[1].contains("id `edit.unsaved` is not used"));
}

#[test]
fn catalogs_out_of_canonical_form_fail() {
    for broken in [
        "{\n  \"common.close\": \"Fechar\",\n  \"edit.saved\": \"{0} salvo.\"\n}\n",
        "{\n \"edit.saved\": \"{0} salvo.\",\n \"common.close\": \"Fechar\"\n}\n",
        "{\n \"common.close\": \"Fechar\",\n \"edit.saved\": \"{0} salvo.\"\n}",
        "{\r\n \"common.close\": \"Fechar\",\r\n \"edit.saved\": \"{0} salvo.\"\r\n}\r\n",
        "{\n \"common.close\": \"Fechar\",\n \"edit.saved\": \"{0} salvo.\"\n}\n\n",
        "{\n \"common.close\": \"Fechar\",\n \"edit.saved\": \"{0} salvo.\\u00e9\"\n}\n",
    ] {
        let found = run(Some(EN_TEXT), Some(broken), &[("src/a/src/lib.rs", USES)]);
        assert!(
            found
                .iter()
                .any(|v| v.contains("pt-BR.json: not in canonical form")),
            "{broken:?}: {found:#?}"
        );
    }
}

#[test]
fn an_id_defined_twice_fails() {
    let twice = "{\n \"common.close\": \"Fechar\",\n \"common.close\": \"Fechar\",\n \
                 \"edit.saved\": \"{0} salvo.\"\n}\n";
    let found = run(Some(EN_TEXT), Some(twice), &[("src/a/src/lib.rs", USES)]);
    assert!(
        found.contains(
            &"src/geppio-i18n/locales/pt-BR.json: line 3: id `common.close` is defined twice"
                .to_owned()
        ),
        "{found:#?}"
    );
}

#[test]
fn missing_or_malformed_catalogs_fail() {
    assert_eq!(
        run(None, Some(PT_TEXT), &[]),
        vec!["src/geppio-i18n/locales/en.json: file not found"]
    );
    for broken in ["[]\n", "{\n \"common.close\": 1\n}\n", "not json"] {
        assert_eq!(
            run(Some(EN_TEXT), Some(broken), &[]),
            vec!["src/geppio-i18n/locales/pt-BR.json: not a JSON object whose values are texts"]
        );
    }
}

#[test]
fn variants_follow_the_generated_names() {
    assert_eq!(variant("bars.archive_title"), "BarsArchiveTitle");
    assert_eq!(variant("demo.summary_line_1"), "DemoSummaryLine1");
    assert_eq!(variant("common.ok"), "CommonOk");
}

#[test]
fn sentence_literals_outside_the_allowlist_fail() {
    let code = "fn f() {\n    toast(\"Arquivo salvo.\");\n    toast(\"Ação\");\n    \
                font(\"Segoe UI\");\n    arrow(\"a → b\");\n}\n";
    let file = ("src/a/src/lib.rs", code);
    let found = run_with(
        Some(EN_TEXT),
        Some(PT_TEXT),
        &[file, ("src/a/src/b.rs", USES)],
        None,
    );
    assert_eq!(found.len(), 1, "{found:#?}");
    // The report writes non-ASCII characters as escapes.
    assert!(
        found[0].starts_with("src/a/src/lib.rs: line 3: string literal \"A\\u{e7}\\u{e3}o\" holds"),
        "{found:#?}"
    );
    let allow = "# comment\nsrc/a/src/lib.rs\t\"Ação\"\ta sample word of the test\n";
    let found = run_with(
        Some(EN_TEXT),
        Some(PT_TEXT),
        &[file, ("src/a/src/b.rs", USES)],
        Some(allow),
    );
    assert_eq!(found, Vec::<String>::new());
    // Tests, comments and other folders are not checked.
    for other in [
        ("src/a/src/tests.rs", "fn t() { f(\"Ação\"); }\n"),
        ("src/a/src/tests_held.rs", "fn t() { f(\"Ação\"); }\n"),
        ("src/a/src/held_tests.rs", "fn t() { f(\"Ação\"); }\n"),
        (
            "../GeppUI/src/a/src/tests_held.rs",
            "fn t() { f(\"Ação\"); }\n",
        ),
        (
            "src/a/src/c.rs",
            "// \"Ação\"\nfn g() {}\n#[cfg(test)]\nfn t() { f(\"Ação\"); }\n",
        ),
        ("uitest/src/x.rs", "fn t() { f(\"Ação\"); }\n"),
    ] {
        let found = run(
            Some(EN_TEXT),
            Some(PT_TEXT),
            &[other, ("src/a/src/b.rs", USES)],
        );
        assert_eq!(found, Vec::<String>::new(), "{other:?}");
    }
}

#[test]
fn allowlist_entries_need_a_reason_and_a_literal() {
    let files = [("src/a/src/b.rs", USES)];
    for (allow, message) in [
        ("src/a/src/b.rs\t\"Ação\"\t \n", "line 1: expected a path"),
        ("src/a/src/b.rs\tAção\twhy\n", "line 1: expected a path"),
        (
            "\n\nsrc/a/src/b.rs\t\"Ação\"\twhy\n",
            "line 3: no such literal",
        ),
    ] {
        let found = run_with(Some(EN_TEXT), Some(PT_TEXT), &files, Some(allow));
        assert_eq!(found.len(), 1, "{allow:?}: {found:#?}");
        assert!(
            found[0].starts_with(&format!("xtask/i18n-allowlist.txt: {message}")),
            "{found:#?}"
        );
    }
}

#[test]
fn the_transitional_lookup_fails() {
    for code in [
        "fn f(tr: Tr) { tr.legacy(name); }\n",
        "fn f() { i18n::legacy_f(name, &[]); }\n",
        "pub fn legacy(sentence: &str) {}\n",
        "fn f() { geppio_i18n::from_pt_br(s); }\n",
    ] {
        let found = run(
            Some(EN_TEXT),
            Some(PT_TEXT),
            &[("src/a/src/lib.rs", code), ("src/a/src/b.rs", USES)],
        );
        assert_eq!(found.len(), 1, "{code:?}: {found:#?}");
        assert!(
            found[0].contains("is the transitional lookup"),
            "{found:#?}"
        );
    }
    // Other things called `legacy` are fine.
    let other =
        "fn f(prefs: P) { if let Some(legacy) = prefs.legacy_chrome() { use_it(legacy); } }\n";
    let found = run(
        Some(EN_TEXT),
        Some(PT_TEXT),
        &[("src/a/src/lib.rs", other), ("src/a/src/b.rs", USES)],
    );
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn a_library_holding_a_pt_br_text_fails() {
    let library =
        "/// The close button (\"Fechar\").\nfn a() {}\n// Fecharia, Close and fechar pass.\n";
    assert_eq!(
        run(
            Some(EN_TEXT),
            Some(PT_TEXT),
            &[
                ("src/a/src/lib.rs", USES),
                ("../GeppUI/src/geppui/src/dialog.rs", library),
                ("../GeppUI/src/geppui-board-view/src/render.rs", library)
            ]
        ),
        vec![
            "../GeppUI/src/geppui/src/dialog.rs: line 1: holds the \
             src/geppio-i18n/locales/pt-BR.json text \"Fechar\": libraries take their texts \
             from the caller, with English defaults (docs/development/text.md)",
            "../GeppUI/src/geppui-board-view/src/render.rs: line 1: holds the \
             src/geppio-i18n/locales/pt-BR.json text \"Fechar\": libraries take their texts \
             from the caller, with English defaults (docs/development/text.md)"
        ]
    );
}

/// GeppUI's library files, beside the repository, follow the literal rule; a `Msg` variant
/// they name does not make an id used.
#[test]
fn a_library_literal_with_a_non_ascii_letter_fails() {
    let library = "fn a() { label(\"Ação\"); }\n";
    let found = run(
        Some(EN_TEXT),
        Some(PT_TEXT),
        &[
            ("src/a/src/lib.rs", USES),
            ("../GeppUI/src/geppui/src/a.rs", library),
        ],
    );
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].starts_with(
            "../GeppUI/src/geppui/src/a.rs: line 1: string literal \"A\\u{e7}\\u{e3}o\" holds"
        ),
        "{found:#?}"
    );
    let found = run(
        Some(EN_TEXT),
        Some(PT_TEXT),
        &[
            (
                "src/a/src/lib.rs",
                "fn f(tr: Tr) { tr.t(Msg::CommonClose); }\n",
            ),
            (
                "../GeppUI/src/geppui/src/b.rs",
                "fn b() { Msg::EditSaved; }\n",
            ),
        ],
    );
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("id `edit.saved` is not used"),
        "{found:#?}"
    );
}

#[test]
fn a_library_takes_no_allowlist_exception() {
    let library = "const A: &str = \"Ação\";\n";
    let allowlist = "../GeppUI/src/geppui/src/a.rs\t\"Ação\"\ta sample\n";
    assert_eq!(
        run_with(
            Some(EN_TEXT),
            Some(PT_TEXT),
            &[
                ("src/a/src/lib.rs", USES),
                ("../GeppUI/src/geppui/src/a.rs", library)
            ],
            Some(allowlist)
        ),
        vec![
            "xtask/i18n-allowlist.txt: line 1: ../GeppUI/src/geppui/src/a.rs is a library: its \
             literals take no exception"
        ]
    );
}
