//! The checks around a timed run: whether the build may be timed, the machine's facts, the
//! result's privacy and writing, and what a scenario reads from the state.
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use serde_json::json;

use super::*;

fn at(seconds: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
}

/// Writes `content` at `path` (and its folder) with the modification time `time`.
fn touch(path: &Path, content: &[u8], time: SystemTime) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

#[test]
fn the_dependency_list_names_the_files_after_the_target() {
    let text = "C:\\repo\\target\\perf\\geppio.exe: C:\\repo\\src\\a.rs \
                C:\\repo\\src\\with\\ space.rs  C:\\repo\\src\\b.rs\n\nother: rule\n";
    assert_eq!(
        fresh::dependency_list(text),
        [
            PathBuf::from("C:\\repo\\src\\a.rs"),
            PathBuf::from("C:\\repo\\src\\with space.rs"),
            PathBuf::from("C:\\repo\\src\\b.rs"),
        ]
    );
    assert!(fresh::dependency_list("no rule").is_empty());
    assert!(fresh::dependency_list("").is_empty());
}

#[test]
fn the_members_come_from_the_workspace_table() {
    let manifest = "[package]\nmembers = [\"no\"]\n\n[workspace]\nresolver = \"3\"\nmembers = [\n    \"src/a\",\n    \"b\", # a comment\n    \"uitest\",\n]\nexclude = [\"x\"]\n";
    assert_eq!(fresh::workspace_members(manifest), ["src/a", "b", "uitest"]);
    assert_eq!(
        fresh::workspace_members("[workspace]\nmembers = [\"one\", \"two\"]\n"),
        ["one", "two"]
    );
    assert!(fresh::workspace_members("[package]\nname = \"x\"\n").is_empty());
}

#[test]
fn the_workspace_version_is_taken_only_when_it_is_plain() {
    let manifest = |version: &str| {
        format!(
            "[package]\nversion = \"9.9.9\"\n\n[workspace.package]\nversions = 1\nversion = \"{version}\"\nedition = \"2024\"\n"
        )
    };
    assert_eq!(
        fresh::workspace_version(&manifest("0.2.0-beta.51")).as_deref(),
        Some("0.2.0-beta.51")
    );
    assert_eq!(
        fresh::workspace_version(&manifest("1.0.0+build.7")).as_deref(),
        Some("1.0.0+build.7")
    );
    for refused in [
        "../../x",
        ".hidden",
        "a/b",
        "a b",
        "",
        "1.0\\x",
        &"9".repeat(65),
    ] {
        assert_eq!(
            fresh::workspace_version(&manifest(refused)),
            None,
            "{refused}"
        );
    }
    assert_eq!(
        fresh::workspace_version("[package]\nversion = \"1\"\n"),
        None
    );
}

#[test]
fn a_build_older_than_a_file_names_the_newest_one() {
    let sources = vec![
        (PathBuf::from("src/a.rs"), at(10)),
        (PathBuf::from("src/b.rs"), at(30)),
        (PathBuf::from("assets/icon.svg"), at(20)),
    ];
    assert_eq!(fresh::newer_source(at(40), &sources), None);
    assert_eq!(fresh::newer_source(at(30), &sources), None);
    assert_eq!(
        fresh::newer_source(at(15), &sources).map(|(p, _)| p.clone()),
        Some(PathBuf::from("src/b.rs"))
    );
}

#[test]
fn only_a_build_with_the_channel_may_be_timed() {
    assert!(fresh::holds_channel(b"..geppio-automation-v1.."));
    assert!(!fresh::holds_channel(b"..geppio-automation.."));
    assert!(!fresh::holds_channel(b""));
}

#[test]
fn the_build_must_be_newer_than_every_file_it_was_built_from() {
    let root = crate::profile::Disposable::create("-fresh").unwrap();
    let root = root.path();
    let old = at(1_900_000_000);
    let executable = root.join("target").join("perf").join("geppio.exe");
    let source = root.join("src").join("main.rs");
    let member = root.join("m").join("Cargo.toml");
    assert!(fresh::current(root, &executable).is_err(), "missing");
    touch(&executable, b"..geppio-automation-v1..", at(2_000_000_000));
    assert!(fresh::current(root, &executable).is_err(), "no list");
    touch(&source, b"fn main() {}", old);
    let rule = format!(
        "{}: {}\n",
        executable.display(),
        source.display().to_string().replace(' ', "\\ ")
    );
    std::fs::write(executable.with_extension("d"), rule).unwrap();
    touch(
        &root.join("Cargo.toml"),
        b"[workspace]\nmembers = [\"m\"]\n",
        old,
    );
    touch(&member, b"[package]\nname = \"m\"\n", old);
    touch(&root.join("Cargo.lock"), b"version = 4\n", old);
    let gone = fresh::current(root, &executable).unwrap_err();
    assert!(gone.0.contains("rust-toolchain.toml"), "{gone}");
    touch(&root.join("rust-toolchain.toml"), b"[toolchain]\n", old);
    assert_eq!(fresh::current(root, &executable), Ok(()));
    // A newer member manifest, then a newer source, make the build stale.
    touch(&member, b"[package]\nname = \"m\"\n", at(2_100_000_000));
    let stale = fresh::current(root, &executable).unwrap_err();
    assert!(stale.0.contains("is older than"), "{stale}");
    assert!(stale.0.contains("Cargo.toml"), "{stale}");
    touch(&member, b"[package]\nname = \"m\"\n", old);
    touch(&source, b"fn main() {}", at(2_100_000_000));
    assert!(fresh::current(root, &executable).is_err(), "newer source");
    touch(&source, b"fn main() {}", old);
    // A build without the channel is never timed.
    touch(&executable, b"a released build", at(2_000_000_000));
    let plain = fresh::current(root, &executable).unwrap_err();
    assert!(plain.0.contains("holds no automation channel"), "{plain}");
    touch(&executable, b"..geppio-automation-v1..", at(2_000_000_000));
    std::fs::remove_file(&source).unwrap();
    let gone = fresh::current(root, &executable).unwrap_err();
    assert!(gone.0.contains("which is gone"), "{gone}");
}

#[test]
fn the_machine_facts_are_mapped_from_the_answer() {
    let answer = json!({
        "power": "Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced)",
        "processor": "A processor",
        "cores": 8,
        "logical": 16,
        "load": 7,
        "memory": 34_271_678_464_u64,
        "refresh": 143,
        "dpi": 120,
        "unknown": {"memory_bytes": "the memory query failed"},
    });
    let facts = machine::facts(Ok(&answer));
    assert_eq!(facts["processor"], "A processor");
    assert_eq!(facts["cores"], 8);
    assert_eq!(facts["logical_processors"], 16);
    assert_eq!(facts["load_percent"], 7);
    assert_eq!(facts["refresh_hz"], json!([143]));
    assert_eq!(facts["display_dpi"], 120);
    assert_eq!(facts["display_scale_percent"], 125);
    assert_eq!(facts["power_plan"]["name"], "Balanced");
    assert_eq!(facts["unknown"]["memory_bytes"], "the memory query failed");
    let unread = machine::facts(Ok(&json!({"power": "nothing to read", "refresh": null})));
    assert_eq!(unread["refresh_hz"], json!([]));
    assert!(unread["unknown"]["power_plan"].is_string());
    // No answer: every fact is unknown, with the same fixed reason.
    let none = machine::facts(Err("PowerShell exited with exit code: 1"));
    for key in [
        "processor",
        "cores",
        "logical_processors",
        "memory_bytes",
        "load_percent",
        "power_plan",
        "refresh_hz",
        "display_scale_percent",
    ] {
        assert_eq!(
            none["unknown"][key], "PowerShell exited with exit code: 1",
            "{key}"
        );
        assert!(none.get(key).is_none(), "{key}");
    }
}

#[test]
fn the_power_plan_is_read_from_its_line() {
    let line = "Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced)";
    assert_eq!(
        machine::power_plan(line),
        Some((
            "381b4222-f694-41f0-9685-ff5bb260df2e".to_owned(),
            "Balanced".to_owned()
        ))
    );
    assert_eq!(machine::power_plan("no plan here"), None);
    assert_eq!(machine::power_plan("GUID: 381b4222-f694 (x)"), None);
}

#[test]
fn the_changed_files_come_from_the_porcelain_lines() {
    let porcelain =
        " M uitest/src/session.rs\nM  Cargo.toml\nR  old.rs -> new.rs\nA  \"with space.rs\"\n";
    assert_eq!(
        machine::changed_paths(porcelain),
        [
            "uitest/src/session.rs",
            "Cargo.toml",
            "new.rs",
            "with space.rs"
        ]
    );
    assert!(machine::changed_paths("").is_empty());
}

#[test]
fn a_result_and_the_console_show_no_folder_of_the_machine() {
    let private = vec![
        (r"C:\Users\someone".to_owned(), "<home>"),
        (r"C:\Users\someone\AppData\Local\Temp".to_owned(), "<temp>"),
    ];
    let failure = r"C:\Users\someone\AppData\Local\Temp\geppio-test-ui-1: denied";
    let escaped = serde_json::to_string(&json!({ "failure": failure })).unwrap();
    assert_eq!(
        report::redact(&escaped, &private),
        r#"{"failure":"<temp>\\geppio-test-ui-1: denied"}"#
    );
    assert_eq!(
        report::redact(r"C:\Users\someone\notes and C:\Users\other", &private),
        r"<home>\notes and C:\Users\other"
    );
    assert_eq!(
        report::redact(
            "C:/Users/someone/AppData/Local/Temp/x and C:/Users/someone/y",
            &private
        ),
        "<temp>/x and <home>/y"
    );
    if cfg!(windows) {
        assert_eq!(
            report::redact(r"c:\users\SOMEONE\appdata\local\temp\x é", &private),
            r"<temp>\x é"
        );
    }
}

#[test]
fn a_second_result_gets_its_own_file() {
    let scratch = crate::profile::Disposable::create("-perf").unwrap();
    let folder = scratch.path().join("perf");
    let context = report::Context {
        started: at(1_767_268_800),
        took: Duration::from_secs(1),
        machine: json!({"unknown": {}}),
        build: json!({"version": "0.2.0-beta.51", "note": scratch.path().display().to_string()}),
        load_after: None,
        desktop: "a desktop",
    };
    let private = vec![(scratch.path().display().to_string(), "<scratch>")];
    let first = report::write(&folder, &context, &[], &private).unwrap();
    let second = report::write(&folder, &context, &[], &private).unwrap();
    assert_eq!(first, folder.join("2026-01-01-0.2.0-beta.51.json"));
    assert_eq!(second, folder.join("2026-01-01-0.2.0-beta.51-2.json"));
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&second).unwrap()).unwrap();
    assert_eq!(written["kind"], "geppio-perf-result");
    assert_eq!(written["build"]["note"], "<scratch>");
    // Something at the folder's place that is not a folder is refused.
    let file = scratch.path().join("file");
    std::fs::write(&file, "x").unwrap();
    assert!(report::write(&file.join("perf"), &context, &[], &private).is_err());
    assert!(report::write(&file, &context, &[], &private).is_err());
}

#[test]
fn the_state_tells_what_is_still_in_flight() {
    let state = json!({
        "explorer": {"busy": false},
        "documents": {"busy": true},
        "git": {"busy": false},
        "writes": {"busy": true},
        "projectSearch": {"status": "running"},
    });
    assert_eq!(drive::busy(&state), ["documents", "writes", "search"]);
    assert!(drive::busy(&json!({"projectSearch": {"status": "complete"}})).is_empty());
}

#[test]
fn a_launch_is_recorded_with_its_conditions() {
    let launch = crate::launch::Launch {
        hooks: &[("GEPPIO_TEST_SAMPLES", "1")],
        reduced_motion: false,
        ..crate::launch::Launch::PLAIN
    };
    assert_eq!(
        drive::conditions(&launch),
        json!({
            "size": "1280x800",
            "zoom": 1.0,
            "theme": "light",
            "language": "pt-BR",
            "reduced_motion": false,
            "hooks": ["GEPPIO_TEST_SAMPLES"],
        })
    );
}
