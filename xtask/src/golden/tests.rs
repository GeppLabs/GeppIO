use super::*;

const CASES_TEXT: &str = "{\n  \"shared\": {\"scenes\": []},\n  \"reflow\": [{\"name\": \"push\", \"x\": 1}, {\"name\": \"pull\", \"x\": 2}],\n  \"scripts\": [{\"steps\": []}]\n}\n";
const GOLDEN_TEXT: &str = "{\n  \"reflow\": [{\"case\": \"push\", \"result\": 1}, {\"case\": \"pull\", \"result\": 2}],\n  \"scripts\": [{\"case\": 0, \"result\": []}]\n}\n";

fn run(files: &[(&str, &str)]) -> Vec<String> {
    let files: Vec<(String, String)> = files
        .iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect();
    check(&files).iter().map(Violation::to_string).collect()
}

fn pair(cases: &str, golden: &str) -> Vec<String> {
    run(&[
        ("src/geppio-core/tests/cases/layout.json", cases),
        ("src/geppio-core/tests/golden/layout.json", golden),
    ])
}

#[test]
fn paired_files_in_the_stable_layout_pass() {
    assert_eq!(pair(CASES_TEXT, GOLDEN_TEXT), Vec::<String>::new());
}

#[test]
fn only_the_recorded_folders_hold_recorded_files() {
    assert!(is_recorded("src/geppio-core/tests/cases/layout.json"));
    assert!(is_recorded("src/geppio-core/tests/golden/layout.json"));
    assert!(is_recorded("src/geppio-plugin-api/tests/cases/frames.json"));
    assert!(is_recorded(
        "src/geppio-plugin-api/tests/golden/frames.json"
    ));
    assert!(!is_recorded("src/geppio-core/tests/golden/a/layout.json"));
    assert!(!is_recorded("src/geppio-core/tests/golden/notes.md"));
    assert!(!is_recorded("src/geppio-core/tests/cases-old/layout.json"));
    assert!(!is_recorded("src/geppio-fs/tests/cases/layout.json"));
}

#[test]
fn each_crate_pairs_its_own_files() {
    // A case file of one crate is not paired with a golden file of the other.
    assert_eq!(
        run(&[
            ("src/geppio-core/tests/cases/layout.json", CASES_TEXT),
            (
                "src/geppio-plugin-api/tests/golden/layout.json",
                GOLDEN_TEXT
            ),
        ]),
        [
            "src/geppio-core/tests/cases/layout.json: no src/geppio-core/tests/golden/layout.json: \
             run `cargo run --locked -p xtask -- bless`",
            "src/geppio-plugin-api/tests/golden/layout.json: no \
             src/geppio-plugin-api/tests/cases/layout.json: a golden file belongs to a case file",
        ]
    );
    assert_eq!(
        run(&[
            ("src/geppio-plugin-api/tests/cases/layout.json", CASES_TEXT),
            (
                "src/geppio-plugin-api/tests/golden/layout.json",
                GOLDEN_TEXT
            ),
        ]),
        Vec::<String>::new()
    );
}

#[test]
fn a_file_out_of_layout_fails() {
    let compact = GOLDEN_TEXT.replace(['\n', ' '], "") + "\n";
    let found = pair(CASES_TEXT, &compact);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("src/geppio-core/tests/golden/layout.json: not in the stable layout"),
        "{found:?}"
    );
    // Golden keys are sorted; case files keep their order.
    let unsorted =
        GOLDEN_TEXT.replace("\"case\": 0, \"result\": []", "\"result\": [], \"case\": 0");
    assert_eq!(pair(CASES_TEXT, &unsorted).len(), 1);
    assert_eq!(
        pair(CASES_TEXT, &GOLDEN_TEXT.replace('\n', "\r\n")).len(),
        1
    );
    assert_eq!(pair(CASES_TEXT, GOLDEN_TEXT.trim_end()).len(), 1);
    assert_eq!(
        pair("[1,", GOLDEN_TEXT),
        [
            "src/geppio-core/tests/cases/layout.json: not JSON",
            "src/geppio-core/tests/golden/layout.json: no src/geppio-core/tests/cases/layout.json: \
             a golden file belongs to a case file",
        ]
    );
}

#[test]
fn each_case_file_has_a_golden_file_and_the_reverse() {
    assert_eq!(
        run(&[("src/geppio-core/tests/cases/layout.json", CASES_TEXT)]),
        [
            "src/geppio-core/tests/cases/layout.json: no src/geppio-core/tests/golden/layout.json: \
             run `cargo run --locked -p xtask -- bless`"
        ]
    );
    assert_eq!(
        run(&[("src/geppio-core/tests/golden/layout.json", GOLDEN_TEXT)]),
        [
            "src/geppio-core/tests/golden/layout.json: no src/geppio-core/tests/cases/layout.json: \
             a golden file belongs to a case file"
        ]
    );
}

#[test]
fn every_case_has_its_entry_in_order() {
    let missing = GOLDEN_TEXT.replace(", {\"case\": \"pull\", \"result\": 2}", "");
    assert_eq!(
        pair(CASES_TEXT, &missing),
        [
            "src/geppio-core/tests/golden/layout.json: `reflow` has no entry for case \"pull\" \
             (position 1)"
        ]
    );
    let swapped = CASES_TEXT.replace(
        "{\"name\": \"push\", \"x\": 1}, {\"name\": \"pull\", \"x\": 2}",
        "{\"name\": \"pull\", \"x\": 2}, {\"name\": \"push\", \"x\": 1}",
    );
    assert_eq!(
        pair(&swapped, GOLDEN_TEXT),
        [
            "src/geppio-core/tests/golden/layout.json: `reflow` entry 0 is case \"push\", the case \
             there is \"pull\"",
            "src/geppio-core/tests/golden/layout.json: `reflow` entry 1 is case \"pull\", the case \
             there is \"push\"",
        ]
    );
    let extra = GOLDEN_TEXT.replace(
        "[{\"case\": 0, \"result\": []}]",
        "[{\"case\": 0, \"result\": []}, {\"case\": 1, \"result\": []}]",
    );
    assert_eq!(
        pair(CASES_TEXT, &extra),
        ["src/geppio-core/tests/golden/layout.json: `scripts` entry 1 (case 1) has no case"]
    );
    let shapeless = GOLDEN_TEXT.replace("{\"case\": 0, \"result\": []}", "{\"case\": 0}");
    assert_eq!(
        pair(CASES_TEXT, &shapeless),
        [
            "src/geppio-core/tests/golden/layout.json: `scripts` entry 0 is not {\"case\", \"result\"}"
        ]
    );
}

#[test]
fn sections_match_between_the_two_files() {
    let without_scripts =
        GOLDEN_TEXT.replace(",\n  \"scripts\": [{\"case\": 0, \"result\": []}]", "");
    assert_eq!(
        pair(CASES_TEXT, &without_scripts),
        [
            "src/geppio-core/tests/golden/layout.json: no section `scripts`: run \
             `cargo run --locked -p xtask -- bless`"
        ]
    );
    let stale = GOLDEN_TEXT.replace("\n}\n", ",\n  \"zz\": []\n}\n");
    assert_eq!(
        pair(CASES_TEXT, &stale),
        ["src/geppio-core/tests/golden/layout.json: section `zz` has no cases"]
    );
    let not_a_list = CASES_TEXT.replace("[{\"steps\": []}]", "{\"steps\": []}");
    assert_eq!(
        pair(&not_a_list, GOLDEN_TEXT),
        ["src/geppio-core/tests/cases/layout.json: section `scripts` is not a list of cases"]
    );
}

#[test]
fn the_layout_splits_only_what_does_not_fit() {
    // `"c": {"long": "…"}` at indent 4 fills exactly the width; one more character splits it.
    let long = |n: usize| "x".repeat(n);
    let fits = layout::WIDTH - 4 - r#""c": "#.len() - r#"{"long": ""}"#.len();
    for (n, split) in [(fits, false), (fits + 1, true)] {
        let value = value::parse(&format!(
            r#"{{"b":[1,2],"a":{{"c":{{"long":"{}"}}}}}}"#,
            long(n)
        ))
        .unwrap();
        let c = if split {
            format!("{{\n      \"long\": \"{}\"\n    }}", long(n))
        } else {
            format!("{{\"long\": \"{}\"}}", long(n))
        };
        let expected = format!("{{\n  \"a\": {{\n    \"c\": {c}\n  }},\n  \"b\": [1, 2]\n}}\n");
        assert_eq!(layout::document(&value, true), expected, "{n}");
    }
    // Whole numbers without a fraction, other numbers and strings as `serde_json` writes
    // them; case files keep their order.
    let value = value::parse(r#"{"b":[1e-7,1e21,0.5,-0.0,2.0],"a":"é\n\u0001"}"#).unwrap();
    assert_eq!(
        layout::document(&value, false),
        "{\n  \"b\": [1e-7, 1e+21, 0.5, 0, 2],\n  \"a\": \"é\\n\\u0001\"\n}\n"
    );
}

#[test]
fn bless_runs_the_recorded_results_once() {
    assert_eq!(
        BLESS_ARGS.join(" "),
        "test --locked -p geppio-core -p geppio-plugin-api --test recorded"
    );
    assert_eq!(BLESS_VARIABLE, "GEPPIO_BLESS");
    for (cases, golden) in RECORDED {
        assert!(BLESSED.contains(&golden), "{cases}");
    }
}
