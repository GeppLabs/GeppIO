use super::super::host::*;
use super::messages;

const FILE: &str = "src/geppio-plugin-host/src/broker/dispatch.rs";
const FILES: &str = "src/geppio-plugin-host/src/grants_file/disk.rs";
const TEST: &str = "src/geppio-plugin-host/src/broker/tests/host.rs";

/// What a violation in `file` at `line` doing `what` says.
fn said(file: &str, line: usize, what: &str) -> String {
    format!(
        "{file}: line {line}: the plugin host {what}; it reads no clock and reaches no \
         environment, process, network, thread or standard stream, and only `grants_file/` and \
         `data_file/` reach the file system; of `geppio_fs` the rest names only `Disk`, \
         `FsError`, `limits`, `name` and `path::native` (docs/architecture/crates.md)"
    )
}

#[test]
fn the_plugin_host_reads_no_clock_and_reaches_no_environment_process_or_network() {
    let allowed = [
        "use std::collections::BTreeMap; use std::sync::Arc;",
        "use std::time::Duration;",
        "use geppio_fs::Disk;",
        "use geppio_fs::{Disk, FsError};",
        "assert_eq!(geppio_fs::limits::PLUGIN_BUNDLE, 1);",
        "use geppio_fs::name; use geppio_fs::path::native; use geppio_fs::path::native::lexical;",
        "fn around<D: geppio_fs::Disk>(d: D) {}",
        "// std::time::Instant::now(); println!(\"x\"); geppio_fs::RealDisk",
        r#"let s = "std::env::var and RealDisk and .exists()";"#,
        "let exists = 1; let real_disk = 2; let time = now;",
        "let n = format!(\"{x}\"); macro_rules! env { () => {} }",
    ]
    .join("\n");
    assert!(
        check_host(FILE, &allowed).is_empty(),
        "{:#?}",
        check_host(FILE, &allowed)
    );
    let source = [
        "let t = std::time::Instant::now();",
        "use std::time::{Duration, SystemTime, UNIX_EPOCH};",
        "use std::{env, process::Command, net::TcpStream};",
        "std::thread::spawn(f); use std::io::stdout; use std::os::windows::ffi::OsStrExt;",
        "use std::time; use std::*;",
        "use std as s;",
        "println!(\"a\"); dbg!(x);",
        "let v = env!(\"HOME\"); let o = option_env!(\"X\"); include_str!(\"x\");",
        "#[path = \"../other.rs\"] mod other;",
    ]
    .join("\n");
    let everywhere: Vec<(usize, &str)> = vec![
        (1, "names `std::time::Instant`"),
        (2, "names `std::time::SystemTime`"),
        (2, "names `std::time::UNIX_EPOCH`"),
        (3, "names `std::env`"),
        (3, "names `std::process`"),
        (3, "names `std::net`"),
        (4, "names `std::thread`"),
        (4, "names `std::io`"),
        (4, "names `std::os`"),
        (5, "names `std::time`"),
        (5, "names `std::*`"),
        (6, "renames `std`"),
        (7, "uses `println!`"),
        (7, "uses `dbg!`"),
        (8, "uses `env!`"),
        (8, "uses `option_env!`"),
        (8, "uses `include_str!`"),
        (9, "uses a `path` attribute"),
    ];
    for file in [FILE, FILES, TEST] {
        let expected: Vec<String> = everywhere
            .iter()
            .map(|(line, what)| said(file, *line, what))
            .collect();
        assert_eq!(messages(&check_host(file, &source)), expected, "{file}");
    }
    assert!(check_host("src/geppio-core/src/a.rs", &source).is_empty());
    assert!(check_host("src/geppio-plugin-host/tests/a.rs", &source).is_empty());
}

#[test]
fn only_the_grants_file_reaches_the_file_system_or_names_the_real_disk() {
    let source = [
        "use std::fs; let b = std::fs::read(p);",
        "use geppio_fs::{Disk, RealDisk, Profile};",
        "let disk = RealDisk::new();",
        "use geppio_fs::Writer; use geppio_fs::atomic::write;",
        "use geppio_fs as fs; use geppio_fs;",
        "if p.exists() || p.is_file() { p.metadata() }",
        "use geppio_fs::disk::memory::MemoryDisk; use geppio_fs::disk::real::Real;",
        "let l = geppio_fs::profile::locate::test(d);",
        "use geppio_fs::path; use geppio_fs::path::*; use geppio_fs::path::{self, RelPath};",
    ]
    .join("\n");
    for files in [FILES, "src/geppio-plugin-host/src/data_file/store.rs"] {
        assert!(
            check_host(files, &source).is_empty(),
            "{:#?}",
            check_host(files, &source)
        );
    }
    let outside: Vec<(usize, &str)> = vec![
        (1, "names `std::fs`"),
        (1, "names `std::fs`"),
        (2, "names `geppio_fs::RealDisk`"),
        (2, "names `geppio_fs::Profile`"),
        (2, "names the real disk"),
        (3, "names the real disk"),
        (4, "names `geppio_fs::Writer`"),
        (4, "names `geppio_fs::atomic`"),
        (5, "names `geppio_fs::*`"),
        (5, "names `geppio_fs::*`"),
        (6, "calls `.exists()`"),
        (6, "calls `.is_file()`"),
        (6, "calls `.metadata()`"),
        (7, "names `geppio_fs::disk::memory`"),
        (7, "names `geppio_fs::disk::real`"),
        (8, "names `geppio_fs::profile`"),
        (9, "names `geppio_fs::path`"),
        (9, "names `geppio_fs::path::*`"),
        (9, "names `geppio_fs::path::self`"),
        (9, "names `geppio_fs::path::RelPath`"),
    ];
    let expected: Vec<String> = outside
        .iter()
        .map(|(line, what)| said(FILE, *line, what))
        .collect();
    assert_eq!(messages(&check_host(FILE, &source)), expected);
    // A test file also runs the data folder and the writer on the in-memory disk; never on
    // the real one.
    let in_tests: Vec<String> = outside
        .iter()
        .filter(|(_, what)| {
            ![
                "names `geppio_fs::Profile`",
                "names `geppio_fs::Writer`",
                "names `geppio_fs::disk::memory`",
                "names `geppio_fs::profile`",
            ]
            .contains(what)
        })
        .map(|(line, what)| said(TEST, *line, what))
        .collect();
    assert_eq!(messages(&check_host(TEST, &source)), in_tests);
    for test in [
        "src/geppio-plugin-host/src/grant/update_tests.rs",
        "src/geppio-plugin-host/src/authority/tests.rs",
    ] {
        assert_eq!(check_host(test, &source).len(), in_tests.len(), "{test}");
    }
    assert!(
        FILE_MODULES
            .iter()
            .all(|module| module.starts_with(HOST_SOURCES))
    );
}
