use super::super::sources::*;
use super::messages;
use crate::tree::{Entry, Kind};

#[test]
fn unsafe_outside_the_platform_crate_fails_with_its_line() {
    let source = "fn f() {}\nfn g() {\n    unsafe { h() }\n}\n";
    assert_eq!(
        messages(&check_unsafe("../GeppUI/src/geppui/src/a.rs", source)),
        vec![
            "../GeppUI/src/geppui/src/a.rs: line 3: `unsafe` is allowed only in \
             src/geppio-platform/src/"
        ]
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

/// The engine module's sources are the one exception (WebAssembly only, inside the sandbox);
/// the engine's crate that runs it, its build-time tool and its build script are not.
#[test]
fn the_engine_module_is_the_one_exception() {
    let source = "#![allow(unsafe_code)]\n#[unsafe(no_mangle)]\npub extern \"C\" fn f() {}\n";
    assert!(check_unsafe("src/geppio-plugin-engine/module/guest/src/lib.rs", source).is_empty());
    for path in [
        "src/geppio-plugin-engine/src/lib.rs",
        "src/geppio-plugin-engine/build.rs",
        "src/geppio-plugin-engine/module/guest/build.rs",
        "src/geppio-plugin-engine/module/precompile/src/main.rs",
    ] {
        assert!(!check_unsafe(path, source).is_empty(), "{path}");
    }
}

/// The engine module's root refuses every target but WebAssembly.
#[test]
fn the_engine_module_compiles_for_webassembly_only() {
    let guarded = format!(
        "//! The module.\n#![allow(unsafe_code)]\n\n{}\n{}\n",
        ENGINE_MODULE_GUARD[0], ENGINE_MODULE_GUARD[1]
    );
    let sources = vec![(ENGINE_MODULE_ROOT.to_owned(), guarded)];
    assert!(check_engine_module_guard(&sources).is_empty());
    let unguarded = vec![(
        ENGINE_MODULE_ROOT.to_owned(),
        "#![allow(unsafe_code)]\n".to_owned(),
    )];
    assert_eq!(check_engine_module_guard(&unguarded).len(), 1);
    assert_eq!(check_engine_module_guard(&[]).len(), 1, "a missing root");
}

/// In `main` the guard comes before the framework, whose time library could look first.
#[test]
fn main_settles_the_time_zone_places_before_the_framework_starts() {
    let main = |body: &str| {
        let text = format!("fn main() {{\n{body}}}\n");
        check_time_zone_guard(&[("src/geppio/src/main.rs".to_owned(), text)])
    };
    let guard = "    geppio_platform::environment::guard_time_zone_places();\n";
    let start = "    gpui_platform::application().run(open);\n";
    assert!(main(&format!("{guard}{start}")).is_empty());
    for refused in [
        start.to_owned(),
        format!("{start}{guard}"),
        format!("    // {}{start}", guard.trim_start()),
        guard.to_owned(),
    ] {
        assert_eq!(main(&refused).len(), 1, "{refused}");
    }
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
    assert!(check_unsafe("../GeppUI/src/geppui/src/lib.rs", raised).is_empty());
}

#[test]
fn ffi_markers_outside_the_platform_module_fail() {
    let source = "extern \"C\" fn a() {}\nextern\n  \"system\" { fn b(); }\n\
                  #[link(name = \"user32\")]\n# [ link_name = \"c\" ]\n#![link_args]\n\
                  #[no_mangle]\n#[unsafe(export_name = \"d\")]\n\
                  core::arch::global_asm!(\".include \\\"e.s\\\"\");\n";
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
            "export_name",
            "global_asm"
        ]
    );
    assert!(found[1].contains("line 2:"));
    assert!(found[7].contains("line 8:"));
    assert!(found[8].contains("line 9:"));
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
fn a_message_of_the_interface_goes_through_the_library() {
    let by_hand = "fn f() {\n    div().accessible_role(gpui::Role::Status);\n    \
                   div().accessible(Role::Alert, name);\n    \
                   div().accessible_live(Live::Polite);\n}\n";
    let found = messages(&check_messages("src/geppio/src/view.rs", by_hand));
    for other in [
        "src/geppio-app-core/src/ui.rs",
        "src/geppio-plugin-ui/src/draw/mod.rs",
    ] {
        assert_eq!(check_messages(other, by_hand).len(), found.len(), "{other}");
    }
    let said = "a message goes through `geppui::Announce`";
    assert_eq!(
        found,
        [
            format!("src/geppio/src/view.rs: line 2: `Role::Status` alone is never said; {said}"),
            format!("src/geppio/src/view.rs: line 3: `Role::Alert` alone is never said; {said}"),
            format!(
                "src/geppio/src/view.rs: line 4: `accessible_live` alone is never said; {said}"
            ),
        ]
    );
    let others =
        "// Role::Status\nfn f() { div().accessible(Role::Button, \"accessible_live\"); }\n";
    assert!(check_messages("src/geppio/src/view.rs", others).is_empty());
    for test in [
        "src/geppio/src/testkit/tests_said.rs",
        "src/geppio/src/view/tests.rs",
        "src/geppio/src/view/tests_names.rs",
        "src/geppio/src/view/names_tests.rs",
    ] {
        assert!(check_messages(test, by_hand).is_empty(), "{test}");
    }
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
fn a_cargo_configuration_directory_anywhere_fails() {
    let entries = vec![
        Entry::new(".cargo", Kind::Directory),
        Entry::new(".cargo/config.toml", Kind::File),
        Entry::new("uitest/.cargo", Kind::Directory),
        Entry::new("src/geppio/cargo", Kind::Directory),
        Entry::new("docs/.cargo-notes.md", Kind::File),
    ];
    let found = messages(&check_cargo_configuration(&entries));
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found[0].starts_with(".cargo: "));
    assert!(found[1].starts_with("uitest/.cargo: "));
}
