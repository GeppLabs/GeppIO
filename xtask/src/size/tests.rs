use std::collections::BTreeMap;

use super::*;

fn map(pairs: &[(&str, usize)]) -> BTreeMap<String, usize> {
    pairs
        .iter()
        .map(|(path, lines)| ((*path).to_owned(), *lines))
        .collect()
}

fn messages(violations: &[Violation]) -> Vec<String> {
    violations.iter().map(Violation::to_string).collect()
}

#[test]
fn code_lines_skip_blanks_and_comments_and_stop_at_the_tests() {
    let source = "//! Module.\nuse a;\n\n    // note\nfn f() {\n    #[cfg(test)]\n    let x = 1; // trailing\n}\n\
                  #[cfg(test)]\nmod tests {\n    fn g() {}\n}\n";
    assert_eq!(code_lines(source), 5);
    assert_eq!(code_lines("a\r\n\r\n#[cfg(test)]\r\nb\r\n"), 1);
    assert_eq!(
        code_lines("#[cfg(test)] mod tests;\nb\n"),
        2,
        "only the exact line stops"
    );
    assert_eq!(code_lines(""), 0);
}

#[test]
fn an_early_test_module_declaration_does_not_end_the_count() {
    assert_eq!(
        code_lines("use a;\n#[cfg(test)]\nmod tests;\nfn f() {}\n"),
        2
    );
    assert_eq!(
        code_lines(
            "#[cfg(test)]\npub(crate) mod fixtures;\n#[cfg(test)]\npub mod kit;\nfn f() {}\n"
        ),
        1
    );
    assert_eq!(
        code_lines("#[cfg(test)]\n#[path = \"x.rs\"]\n// note\n    /// doc\nmod x ;\nfn f() {}\n"),
        1,
        "attribute and comment lines between are not counted either"
    );
    assert_eq!(
        code_lines("a\r\n#[cfg(test)]\r\nmod tests;\r\nb\r\n#[cfg(test)]\r\nuse c;\r\nd\r\n"),
        2
    );
}

#[test]
fn a_test_gate_before_anything_but_a_declaration_ends_the_count() {
    assert_eq!(code_lines("a\n#[cfg(test)]\nuse b;\nfn f() {}\n"), 1);
    assert_eq!(
        code_lines("a\n#[cfg(test)]\nthread_local! {\n    static X: u8 = 0;\n}\nfn f() {}\n"),
        1
    );
    assert_eq!(
        code_lines("a\n#[cfg(test)]\n#[allow(dead_code)]\nmod tests {\n}\nb\n"),
        1
    );
    assert_eq!(
        code_lines("a\n#[cfg(test)]\n\nmod tests;\nb\n"),
        1,
        "a blank line"
    );
    for line in [
        "pubmod x;",
        "mod 1x;",
        "mod x::y;",
        "mod x; // note",
        "mod;",
    ] {
        assert_eq!(
            code_lines(&format!("a\n#[cfg(test)]\n{line}\nb\n")),
            1,
            "{line}"
        );
    }
    assert_eq!(code_lines("a\n#[cfg(test)]\n"), 1);
    assert_eq!(
        code_lines(
            "fn f() {\n    #[cfg(test)]\n    let x = 1;\n}\n#[cfg(all(test, windows))]\nuse b;\n"
        ),
        6,
        "an indented gate or another predicate does not end the count"
    );
}

#[test]
fn tests_files_and_folders_are_exempt() {
    assert!(is_measured("src/geppio/src/main.rs"));
    assert!(is_measured("xtask/src/size/mod.rs"));
    for name in [
        "latest.rs",
        "testing.rs",
        "contests.rs",
        "tests_.rs",
        "_tests.rs",
        "test.rs",
        "Tests.rs",
    ] {
        assert!(
            is_measured(&format!("../GeppUI/src/geppui/src/{name}")),
            "{name}"
        );
    }
    assert!(!is_measured("xtask/src/size/tests.rs"));
    assert!(!is_measured("../GeppUI/src/geppui/src/list/tests_work.rs"));
    assert!(!is_measured(
        "src/geppio-plugin-host/src/grant/update_tests.rs"
    ));
    assert!(!is_measured("src/geppio-core/tests/recorded/main.rs"));
    assert!(!is_measured("xtask/src/policy/tests/sources.rs"));
    assert!(!is_measured("docs/README.md"));
    let sources = vec![
        ("a.rs".to_owned(), "x\n".to_owned()),
        ("b/tests.rs".to_owned(), "x\n".to_owned()),
        ("b/tests_x.rs".to_owned(), "x\n".to_owned()),
        ("b/x_tests.rs".to_owned(), "x\n".to_owned()),
    ];
    assert_eq!(measure(&sources), map(&[("a.rs", 1)]));
}

fn sources(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect()
}

/// The paths `undeclared` reports for `pairs`, with one crate whose manifest is `c/Cargo.toml`.
fn undeclared_paths(pairs: &[(&str, &str)]) -> Vec<String> {
    undeclared(&sources(pairs), &["c/Cargo.toml"])
        .into_iter()
        .map(|violation| violation.path)
        .collect()
}

#[test]
fn test_files_declared_after_a_test_gate_pass() {
    let pairs = [
        ("c/src/lib.rs", "mod a;\n\n#[cfg(test)]\nmod tests;\n"),
        ("c/src/tests.rs", ""),
        (
            "c/src/a/mod.rs",
            "#[cfg(all(test, windows))]\n#[allow(dead_code)]\n// why\nmod tests_x;\n",
        ),
        ("c/src/a/tests_x.rs", ""),
        (
            "c/src/b.rs",
            "#[cfg(all(feature = \"x\", any(unix, windows), test))]\npub(crate) mod b_tests;\n",
        ),
        ("c/src/b/b_tests.rs", ""),
        ("c/src/main.rs", "#[cfg(test)]\nmod main_tests;\n"),
        ("c/src/main_tests.rs", ""),
        ("c/src/testing.rs", ""),
    ];
    assert!(
        undeclared_paths(&pairs).is_empty(),
        "{:?}",
        undeclared_paths(&pairs)
    );
}

#[test]
fn test_files_not_declared_only_for_tests_fail() {
    let pairs = [
        (
            "c/src/lib.rs",
            "mod tests;\n#[cfg(windows)]\nmod tests_a;\n#[cfg(not(test))]\nmod tests_b;\n\
             #[cfg(any(test, windows))]\nmod tests_c;\n#[cfg(test)]\n\nmod tests_d;\n\
             mod inner {\n    #[cfg(test)]\n    mod tests_e;\n}\n#[cfg(test)] mod tests_f;\n",
        ),
        ("c/src/tests.rs", ""),
        ("c/src/tests_a.rs", ""),
        ("c/src/tests_b.rs", ""),
        ("c/src/tests_c.rs", ""),
        ("c/src/tests_d.rs", ""),
        ("c/src/tests_e.rs", ""),
        ("c/src/tests_f.rs", ""),
        ("c/src/orphan_tests.rs", ""),
    ];
    assert_eq!(
        undeclared_paths(&pairs),
        [
            "c/src/orphan_tests.rs",
            "c/src/tests.rs",
            "c/src/tests_a.rs",
            "c/src/tests_b.rs",
            "c/src/tests_c.rs",
            "c/src/tests_d.rs",
            "c/src/tests_e.rs",
            "c/src/tests_f.rs",
        ]
    );
    let found = messages(&undeclared(&sources(&pairs), &[]));
    assert!(
        found[0].starts_with(
            "c/src/orphan_tests.rs: a test by its name, but no parent module declares it; \
             declare `mod orphan_tests;` right after `#[cfg(test)]`"
        ),
        "{found:#?}"
    );
    assert!(
        found[1].starts_with(
            "c/src/tests.rs: a test by its name, but `c/src/lib.rs` line 1 declares `mod tests;` \
             without a test-only `#[cfg(...)]` right before it; put `#[cfg(test)]` there"
        ),
        "{found:#?}"
    );
}

#[test]
fn every_declaration_of_a_test_module_is_gated() {
    let pairs = [
        ("c/src/lib.rs", "#[cfg(test)]\nmod tests;\n"),
        ("c/src/main.rs", "mod tests;\n"),
        ("c/src/tests.rs", ""),
    ];
    assert_eq!(undeclared_paths(&pairs), ["c/src/tests.rs"]);
}

#[test]
fn a_module_tests_folder_is_declared_and_an_integration_one_is_not() {
    let declared = [
        ("c/src/a/mod.rs", "#[cfg(test)]\nmod tests;\n"),
        ("c/src/a/tests/mod.rs", "mod one;\n"),
        ("c/src/a/tests/one.rs", ""),
        ("c/src/a/tests/deeper/tests/two.rs", ""),
        ("c/tests/main.rs", ""),
        ("c/tests/recorded/x_tests.rs", ""),
    ];
    assert!(undeclared_paths(&declared).is_empty());
    let missing = [
        ("c/src/a/mod.rs", "mod tests;\n"),
        ("c/src/a/tests/mod.rs", ""),
        ("c/src/a/tests/one.rs", ""),
        ("c/src/b.rs", ""),
        ("c/src/b/tests/two.rs", ""),
        ("tests/three.rs", ""),
    ];
    assert_eq!(
        undeclared_paths(&missing),
        ["c/src/a/tests", "c/src/b/tests", "tests"]
    );
}

#[test]
fn allowances_read_sorted_unique_path_and_count_lines() {
    let (allowances, violations) = parse_allowances("a.rs 900\nb.rs 1200\n");
    assert!(violations.is_empty());
    assert_eq!(allowances, map(&[("a.rs", 900), ("b.rs", 1200)]));
    assert_eq!(format_allowances(&allowances), "a.rs 900\nb.rs 1200\n");
    let (empty, violations) = parse_allowances("");
    assert!(empty.is_empty() && violations.is_empty());
}

#[test]
fn malformed_unsorted_and_repeated_allowances_fail() {
    let text = "b.rs 900\na.rs 900\nb.rs 950\nc.rs\nd.rs many\n e.rs 900\nf.rs 900 x\n";
    let (allowances, violations) = parse_allowances(text);
    assert_eq!(allowances, map(&[("b.rs", 900)]));
    let lines: Vec<String> = messages(&violations)
        .iter()
        .map(|message| message.split(':').nth(1).unwrap_or_default().to_owned())
        .collect();
    assert_eq!(
        lines,
        vec![
            " line 2", " line 3", " line 4", " line 5", " line 6", " line 7"
        ]
    );
}

#[test]
fn files_within_their_limits_pass() {
    let counts = map(&[("big.rs", 1000), ("small.rs", 800)]);
    assert!(check(&counts, &map(&[("big.rs", 1000)])).is_empty());
}

#[test]
fn growth_new_large_files_and_stale_allowances_fail() {
    let counts = map(&[
        ("grew.rs", 1001),
        ("new.rs", 801),
        ("shrank.rs", 950),
        ("small.rs", 800),
    ]);
    let allowances = map(&[
        ("gone.rs", 900),
        ("grew.rs", 1000),
        ("shrank.rs", 990),
        ("small.rs", 900),
    ]);
    let found = messages(&check(&counts, &allowances));
    assert_eq!(found.len(), 5, "{found:#?}");
    assert!(
        found[0]
            .starts_with("gone.rs: listed in xtask/size-allowances.txt but not a measured file")
    );
    assert!(found[1].starts_with(
        "grew.rs: 1001 lines of code, above its allowance of 1000; it may only shrink"
    ));
    assert!(
        found[2].starts_with(
            "shrank.rs: 950 lines of code, below its allowance of 990; run `cargo run"
        )
    );
    assert!(
        found[3]
            .starts_with("small.rs: 800 lines of code, within the limit of 800; run `cargo run")
    );
    assert!(found[4].starts_with("new.rs: 801 lines of code, above the limit of 800"));
}

#[test]
fn update_lowers_and_removes_but_never_raises_or_adds() {
    let counts = map(&[
        ("grew.rs", 1001),
        ("new.rs", 801),
        ("shrank.rs", 950),
        ("small.rs", 700),
    ]);
    let allowances = map(&[
        ("gone.rs", 900),
        ("grew.rs", 1000),
        ("shrank.rs", 990),
        ("small.rs", 900),
    ]);
    let (lowered, violations) = update(&counts, &allowances);
    assert_eq!(lowered, map(&[("grew.rs", 1000), ("shrank.rs", 950)]));
    let found = messages(&violations);
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found[0].starts_with(
        "grew.rs: 1001 lines of code, above its allowance of 1000; an allowance is never raised"
    ));
    assert!(
        found[1].starts_with(
            "new.rs: 801 lines of code, above the limit of 800; a file is never added"
        )
    );
    assert!(
        check(&counts, &lowered).len() == 2,
        "the grown and the new file still fail"
    );
}

#[test]
fn the_initial_list_holds_every_file_above_the_limit() {
    let counts = map(&[("a.rs", 801), ("b.rs", 800), ("c.rs", 2000)]);
    assert_eq!(initial(&counts), map(&[("a.rs", 801), ("c.rs", 2000)]));
    assert!(check(&counts, &initial(&counts)).is_empty());
}
