use super::super::sources::*;
use super::messages;
use crate::tree::{Entry, Kind};

#[test]
fn unsafe_outside_the_platform_crate_fails_with_its_line() {
    let source = "fn f() {}\nfn g() {\n    unsafe { h() }\n}\n";
    assert_eq!(
        messages(&check_unsafe("src/geppui/src/a.rs", source)),
        vec!["src/geppui/src/a.rs: line 3: `unsafe` is allowed only in src/geppio-platform/src/"]
    );
    // Anywhere else in the application too, including where native code used to live.
    for path in [
        "src/geppio/src/platform.rs",
        "src/geppio/src/channel/serve.rs",
        "src/geppio-platform/build.rs",
        "src/geppio-platform-extra/src/lib.rs",
    ] {
        assert_eq!(check_unsafe(path, source).len(), 1, "{path}");
    }
    for path in [
        "src/geppio-platform/src/lib.rs",
        "src/geppio-platform/src/pty/windows.rs",
    ] {
        assert!(check_unsafe(path, source).is_empty(), "{path}");
    }
    assert!(PLATFORM_SOURCES.ends_with('/'));
}

#[test]
fn lowering_the_unsafe_lint_outside_the_platform_crate_fails() {
    let source = "#![allow(unsafe_code)]\n#[allow(dead_code, unsafe_code)]\nfn a() {}\n\
                  #[cfg_attr(test, warn(unsafe_code))]\nfn b() {}\n#[expect( unsafe_code )]\nfn c() {}\n";
    assert_eq!(
        messages(&check_unsafe("src/geppio/src/main.rs", source)),
        vec![
            "src/geppio/src/main.rs: line 1: `allow(unsafe_code)` is allowed only in \
             src/geppio-platform/src/",
            "src/geppio/src/main.rs: line 2: `allow(unsafe_code)` is allowed only in \
             src/geppio-platform/src/",
            "src/geppio/src/main.rs: line 4: `warn(unsafe_code)` is allowed only in \
             src/geppio-platform/src/",
            "src/geppio/src/main.rs: line 6: `expect(unsafe_code)` is allowed only in \
             src/geppio-platform/src/",
        ]
    );
    assert!(check_unsafe("src/geppio-platform/src/lib.rs", source).is_empty());
    // Raising the lint, and naming it in text, passes.
    let raised = "#![forbid(unsafe_code)]\n#[deny(unsafe_code)]\nfn a() {}\n\
                  // allow(unsafe_code)\nlet s = \"#![allow(unsafe_code)]\";\nlet unsafe_code = 1;\n";
    assert!(check_unsafe("src/geppui/src/lib.rs", raised).is_empty());
}

#[test]
fn ffi_markers_outside_the_platform_module_fail() {
    let source = "extern \"C\" fn a() {}\nextern\n  \"system\" { fn b(); }\n\
                  #[link(name = \"user32\")]\n# [ link_name = \"c\" ]\n#![link_args]\n\
                  #[no_mangle]\n#[unsafe(export_name = \"d\")]\n";
    let found = messages(&check_unsafe("xtask/src/a.rs", source));
    let tokens: Vec<&str> = found
        .iter()
        .map(|message| message.split('`').nth(1).unwrap_or_default())
        .collect();
    assert_eq!(
        tokens,
        vec![
            "extern \"",
            "extern \"",
            "#[link",
            "#[link",
            "#[link",
            "no_mangle",
            "unsafe",
            "export_name"
        ]
    );
    assert!(found[1].contains("line 2:"));
    assert!(found[7].contains("line 8:"));
}

#[test]
fn markers_in_comments_strings_and_longer_identifiers_pass() {
    let source = "// unsafe { }\n/* extern \"C\" */\nlet text = \"unsafe #[link] no_mangle\";\n\
                  let raw = r#\"extern \"C\" fn\"#;\nlet unsafe_count = 0;\nextern crate alloc;\n\
                  #[linkage_note_free]\nfn not_unsafe() {}\n";
    let found = messages(&check_unsafe("examples/a/src/main.rs", source));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("line 7: `#[link`"),
        "attributes starting with link are FFI"
    );
}

#[test]
fn the_terminal_process_modules_are_never_named() {
    let source = "use alacritty_terminal::tty;\nlet x = alacritty_terminal :: event_loop::EventLoop::new();\n\
                  use alacritty_terminal::{term::Term, tty::Pty};\n";
    let found = messages(&check_terminal_modules("src/geppio/src/t.rs", source));
    assert_eq!(
        found,
        vec![
            "src/geppio/src/t.rs: line 1: `alacritty_terminal::tty` must not be used",
            "src/geppio/src/t.rs: line 2: `alacritty_terminal::event_loop` must not be used",
            "src/geppio/src/t.rs: line 3: `alacritty_terminal::tty` must not be used",
        ]
    );
}

#[test]
fn other_terminal_modules_and_text_mentions_pass() {
    let source = "use alacritty_terminal::term::Term;\nuse alacritty_terminal::{grid::Dimensions, \
                  vte::{tty}};\n// alacritty_terminal::tty\nlet s = \"alacritty_terminal::event_loop\";\n\
                  let tty = my::alacritty_terminal_tty;\n";
    assert!(check_terminal_modules("src/geppio/src/t.rs", source).is_empty());
}

#[test]
fn the_model_names_only_the_pure_rules_of_the_path_authority() {
    let allowed = [
        "pub const LIMIT: usize = geppio_fs::limits::WORKSPACE_SESSION;",
        "use geppio_fs::{limits, ProfileFile};",
        "const F: &str = geppio_fs :: ProfileFile::DraftRecovery.name();",
        "use geppio_fs::name::{self as names, ListedName};",
        "use geppio_fs::path::native as paths;",
        "let n = geppio_fs::path::MAX_UNITS + geppio_fs::name::MAX_UNITS;",
        "use geppio_fs::{FileName, NameError, path::{native, RelPath}};",
        "// geppio_fs::RealDisk",
        r#"let s = "geppio_fs::Profile";"#,
    ]
    .join("\n");
    assert!(check_model_disk("src/geppio-core/src/a.rs", &allowed).is_empty());
    let source = [
        "use geppio_fs::RealDisk;",
        "use geppio_fs::{limits, disk::memory::MemoryDisk};",
        "use geppio_fs;",
        "let p = geppio_fs::Profile::new(d, l);",
        "use geppio_fs::path;",
        "use geppio_fs::path::AbsPath;",
        "use geppio_fs::{name, path::{native, AbsPath}, Root, writer::Writer};",
        // Groups inside groups name their items too.
        "use geppio_fs::{limits, {RealDisk, Profile}};",
        "use geppio_fs::{{Writer}};",
        "use geppio_fs::path::{native, {AbsPath}};",
    ]
    .join("\n");
    let source = source.as_str();
    let named = [
        (1, "RealDisk"),
        (2, "disk"),
        (3, "*"),
        (4, "Profile"),
        (5, "path"),
        (6, "path::AbsPath"),
        (7, "path::AbsPath"),
        (7, "Root"),
        (7, "writer"),
        (8, "RealDisk"),
        (8, "Profile"),
        (9, "Writer"),
        (10, "path::AbsPath"),
    ];
    assert_eq!(
        messages(&check_model_disk("src/geppio-core/src/a.rs", source)),
        named
            .iter()
            .map(|(line, name)| format!(
                "src/geppio-core/src/a.rs: line {line}: the model names `geppio_fs::{name}`; it \
                 may name only its rules and types for names, paths and limits, never a disk, the \
                 data folder, a root or the writer (docs/architecture/crates.md)"
            ))
            .collect::<Vec<_>>()
    );
    // The model's tests too; elsewhere the rule does not apply.
    assert_eq!(
        check_model_disk("src/geppio-core/tests/recorded/a.rs", source).len(),
        named.len()
    );
    assert!(check_model_disk("src/geppio/src/a.rs", source).is_empty());
}

#[test]
fn a_pure_crate_names_no_file_network_process_environment_thread_or_clock() {
    let allowed = [
        "use std::cell::Cell;",
        "use std::{collections::BTreeMap, fmt};",
        "use std::time::Duration;",
        "let d = std::time::{Duration};",
        "// std::fs::read",
        r#"let s = "std::process::Command";"#,
        "let stdfs = my::std_fs;",
    ]
    .join("\n");
    assert!(check_pure("src/geppio-format/src/lib.rs", &allowed).is_empty());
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
    ]
    .join("\n");
    let named = [
        (1, "fs"),
        (2, "time::Instant"),
        (3, "env"),
        (3, "net"),
        (4, "time::SystemTime"),
        (5, "time"),
        (6, "thread"),
        (7, "process"),
        (8, "*"),
        (9, "time::*"),
    ];
    assert_eq!(
        messages(&check_pure("src/geppio-format/src/shape.rs", &source)),
        named
            .iter()
            .map(|(line, name)| format!(
                "src/geppio-format/src/shape.rs: line {line}: a pure crate names `std::{name}`; \
                 it reaches no file, network, process, environment, thread or clock \
                 (docs/architecture/crates.md)"
            ))
            .collect::<Vec<_>>()
    );
    // Only the pure crates' own sources: elsewhere the rule does not apply.
    assert!(check_pure("src/geppio-core/src/a.rs", &source).is_empty());
    assert!(check_pure("src/geppio-format/tests/a.rs", &source).is_empty());
    assert!(PURE_SOURCES.iter().all(|folder| folder.ends_with("/src/")));
}

#[test]
fn a_cargo_configuration_directory_anywhere_fails() {
    let entries = vec![
        Entry::new(".cargo", Kind::Directory),
        Entry::new(".cargo/config.toml", Kind::File),
        Entry::new("examples/geppui-consumer/.cargo", Kind::Directory),
        Entry::new("src/geppio/cargo", Kind::Directory),
        Entry::new("docs/.cargo-notes.md", Kind::File),
    ];
    let found = messages(&check_cargo_configuration(&entries));
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found[0].starts_with(".cargo: "));
    assert!(found[1].starts_with("examples/geppui-consumer/.cargo: "));
}
