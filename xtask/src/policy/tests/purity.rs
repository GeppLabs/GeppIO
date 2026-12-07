use super::super::purity::*;
use super::messages;

const FILE: &str = "src/geppio-format/src/shape.rs";

/// What a violation at `line` doing `what` says.
fn said(line: usize, what: &str) -> String {
    format!(
        "{FILE}: line {line}: a pure crate {what}; it reaches no file, network, process, \
         environment, thread, clock or standard stream (docs/architecture/crates.md)"
    )
}

#[test]
fn a_pure_crate_reaches_no_file_network_process_environment_thread_or_clock() {
    let allowed = [
        "extern crate alloc;",
        "use core::cell::Cell;",
        "use std::{collections::BTreeMap, fmt};",
        "use std::time::Duration;",
        "let d = std::time::{Duration};",
        "// std::fs::read; println!(\"x\"); include_str!(\"y\")",
        r#"let s = "std::process::Command and .exists()";"#,
        "let stdfs = my::std_fs; let path = Pointer::root(); let exists = 1;",
        "let n = format!(\"{x}\"); assert!(matches!(a, b));",
        "#[derive(Debug)] #[serde(rename = \"pt-BR\")] struct A;",
        "macro_rules! env { () => {} }",
    ]
    .join("\n");
    assert!(
        check_pure(FILE, &allowed).is_empty(),
        "{:#?}",
        check_pure(FILE, &allowed)
    );
    let source = [
        "use std::fs;",
        "let t = std :: time::Instant::now();",
        "use std::{env, net::TcpStream};",
        "use std::time::{Duration, SystemTime};",
        "use std::time;",
        "std::thread::spawn(f);",
        "use std::{collections::{BTreeMap}, process::{Command}};",
        "use std::*;",
        "use std::time::*;",
        "use std::io::{stdout, Write};",
        "let p = std::path::Path::new(x);",
        "use std::os::windows::fs::MetadataExt;",
        "extern crate std;",
        "use std as s;",
        "use ::std as s;",
        "use std::{self as s};",
        "println!(\"a\"); eprint!(\"b\");",
        "dbg!(x);",
        "const T: &str = include_str!(\"../../secret\");",
        "include!(\"x.rs\"); let b = include_bytes!(\"x\");",
        "let v = env!(\"HOME\"); let o = option_env!(\"X\");",
        "#[path = \"../other.rs\"] mod other;",
        "#[cfg_attr(test, path = \"x.rs\")] mod x;",
        "if p.exists() || p . is_file() { p.canonicalize() }",
        "let m = path.metadata(); let d = path.read_dir();",
        "extern crate serde_json as json;",
    ]
    .join("\n");
    let expected: Vec<String> = [
        (1, "names `std::fs`"),
        (2, "names `std::time::Instant`"),
        (3, "names `std::env`"),
        (3, "names `std::net`"),
        (4, "names `std::time::SystemTime`"),
        (5, "names `std::time`"),
        (6, "names `std::thread`"),
        (7, "names `std::process`"),
        (8, "names `std::*`"),
        (9, "names `std::time::*`"),
        (10, "names `std::io`"),
        (11, "names `std::path`"),
        (12, "names `std::os`"),
        (13, "names `extern crate std`"),
        (14, "renames `std`"),
        (15, "renames `std`"),
        (16, "names `std::self`"),
        (17, "uses `println!`"),
        (17, "uses `eprint!`"),
        (18, "uses `dbg!`"),
        (19, "uses `include_str!`"),
        (20, "uses `include!`"),
        (20, "uses `include_bytes!`"),
        (21, "uses `env!`"),
        (21, "uses `option_env!`"),
        (22, "uses a `path` attribute"),
        (23, "uses a `path` attribute"),
        (24, "calls `.exists()`"),
        (24, "calls `.is_file()`"),
        (24, "calls `.canonicalize()`"),
        (25, "calls `.metadata()`"),
        (25, "calls `.read_dir()`"),
        (26, "names `extern crate serde_json`"),
    ]
    .iter()
    .map(|(line, what)| said(*line, what))
    .collect();
    assert_eq!(messages(&check_pure(FILE, &source)), expected);
    // The pure crates' sources, unit tests included; never their `tests/` folders or another
    // crate.
    assert_eq!(
        check_pure("src/geppio-plugin-api/src/id/tests.rs", &source).len(),
        expected.len()
    );
    assert!(check_pure("src/geppio-core/src/a.rs", &source).is_empty());
    assert!(check_pure("src/geppio-format/tests/a.rs", &source).is_empty());
    assert!(check_pure("src/geppio-plugin-api/tests/recorded/main.rs", &source).is_empty());
    assert!(PURE_SOURCES.iter().all(|folder| folder.ends_with("/src/")));
}

#[test]
fn a_pure_crate_has_no_build_script() {
    use crate::tree::{Entry, Kind};
    let rule = "a pure crate has no build script; it reaches no file, network, process, \
                environment, thread, clock or standard stream (docs/architecture/crates.md)";
    let manifest = |text: &str| -> (String, Option<String>) {
        ("src/geppio-plugin-api/Cargo.toml".into(), Some(text.into()))
    };
    let clean = manifest("[package]\nname = \"geppio-plugin-api\"\n\n[lints]\nworkspace = true\n");
    let files = [
        Entry::new("src/geppio-plugin-api/src/lib.rs", Kind::File),
        Entry::new("src/geppio-core/build.rs", Kind::File),
        Entry::new("src/geppio-format/src/build.rs", Kind::File),
    ];
    assert!(check_build_scripts(&files, &[clean]).is_empty());
    let scripts = [
        Entry::new("src/geppio-format/build.rs", Kind::File),
        Entry::new("src/geppio-plugin-api/build.rs", Kind::File),
    ];
    let keyed = manifest("[package]\nname = \"geppio-plugin-api\"\nbuild = \"gen.rs\"\n");
    let dotted = (
        "src/geppio-format/Cargo.toml".to_owned(),
        Some("package.build = false\n[lints]\nworkspace = true\n".to_owned()),
    );
    assert_eq!(
        messages(&check_build_scripts(&scripts, &[keyed, dotted])),
        [
            format!("src/geppio-format/build.rs: {rule}"),
            format!("src/geppio-format/Cargo.toml: line 1: {rule}"),
            format!("src/geppio-plugin-api/build.rs: {rule}"),
            format!("src/geppio-plugin-api/Cargo.toml: line 3: {rule}"),
        ]
    );
}

#[test]
fn every_pure_crate_is_no_std_outside_its_tests() {
    let root =
        |crate_name: &str, text: &str| (format!("src/{crate_name}/src/lib.rs"), text.to_owned());
    let good = format!("//! Docs.\n{NO_STD}\n#![forbid(unsafe_code)]\n");
    let sources = vec![
        root("geppio-format", &good),
        root("geppio-plugin-api", &good),
    ];
    assert!(check_roots(&sources).is_empty());
    let sources = vec![
        root(
            "geppio-format",
            "#![forbid(unsafe_code)]\n// #![cfg_attr(not(test), no_std)]\n",
        ),
        root("geppio-core", &good),
    ];
    assert_eq!(
        messages(&check_roots(&sources)),
        PURE_SOURCES
            .iter()
            .map(|folder| format!(
                "{folder}lib.rs: the root of a pure crate must hold `{NO_STD}`; it reaches no \
                 file, network, process, environment, thread, clock or standard stream \
                 (docs/architecture/crates.md)"
            ))
            .collect::<Vec<_>>()
    );
}
