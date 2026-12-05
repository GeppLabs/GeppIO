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
fn tests_files_and_folders_are_exempt() {
    assert!(is_measured("src/geppio/src/main.rs"));
    assert!(is_measured("xtask/src/size/mod.rs"));
    assert!(is_measured("src/geppui/src/latest.rs"));
    assert!(!is_measured("xtask/src/size/tests.rs"));
    assert!(!is_measured("src/geppio-core/tests/recorded/main.rs"));
    assert!(!is_measured("xtask/src/policy/tests/sources.rs"));
    assert!(!is_measured("docs/README.md"));
    let sources = vec![
        ("a.rs".to_owned(), "x\n".to_owned()),
        ("b/tests.rs".to_owned(), "x\n".to_owned()),
    ];
    assert_eq!(measure(&sources), map(&[("a.rs", 1)]));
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
