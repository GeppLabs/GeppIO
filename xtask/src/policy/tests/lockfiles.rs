use super::super::lockfiles::*;
use super::messages;

const PIN: &str = "1.2.3";

fn package(name: &str, source: &str) -> String {
    format!("[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\nsource = \"{source}\"\n\n")
}

/// A crate of the UI framework at `release`, from the registry.
fn framework(name: &str, release: &str) -> String {
    package(name, REGISTRY_SOURCE).replace("1.0.0", release)
}

#[test]
fn packages_of_the_registry_and_of_the_repository_pass() {
    let text = format!(
        "version = 4\n\n[[package]]\nname = \"member\"\nversion = \"0.1.0\"\n\n{}{}{}",
        package("serde", REGISTRY_SOURCE),
        framework("gpui", PIN),
        framework("gpui_platform", PIN),
    );
    assert!(check_lockfile("Cargo.lock", &text, Some(PIN)).is_empty());
}

#[test]
fn other_registries_and_repositories_fail() {
    let text = format!(
        "{}{}{}{}",
        package("a", "sparse+https://index.crates.io/"),
        package("b", "registry+https://example.org/index"),
        package("c", "git+https://example.org/fork?rev=0123456#0123456"),
        "[[package]]\nname = \"d\"\nsource = unquoted\n",
    );
    let refused = |line: usize, source: &str| {
        format!(
            "Cargo.lock: line {line}: source `{source}` is not allowed: every package comes \
             from the crates.io registry"
        )
    };
    // With no release to compare, the sources are checked as before.
    for pin in [Some(PIN), None] {
        assert_eq!(
            messages(&check_lockfile("Cargo.lock", &text, pin)),
            [
                refused(4, "sparse+https://index.crates.io/"),
                refused(9, "registry+https://example.org/index"),
                refused(14, "git+https://example.org/fork?rev=0123456#0123456"),
                "Cargo.lock: line 18: unreadable `source`".to_owned(),
            ]
        );
    }
}

/// Cargo reads more spellings than it writes. In one of those a source would pass unseen, so a
/// line of any other form fails.
#[test]
fn a_line_cargo_does_not_write_fails() {
    let clean = format!(
        "# A comment.\nversion = 4\n\n{}[[package]]\nname = \"b\"\nversion = \"1.0.0\"\n\
         checksum = \"0123\"\ndependencies = [\n \"a\",\n \"c 1.0.0\",\n]\n",
        package("a", REGISTRY_SOURCE),
    );
    assert!(check_lockfile("Cargo.lock", &clean, Some(PIN)).is_empty());
    let lines = clean.lines().count();
    for refused in [
        "source=\"git+https://example.org/fork#0123456\"",
        " source = \"git+https://example.org/fork#0123456\"",
        "source  = \"git+https://example.org/fork#0123456\"",
        "\"source\" = \"git+https://example.org/fork#0123456\"",
        "'source' = 'git+https://example.org/fork#0123456'",
        "package = [{ name = \"a\", version = \"1.0.0\" }]",
        "package.source = \"git+https://example.org/fork#0123456\"",
        "[[ package ]]",
        "[package]",
        "[[patch.unused]]",
        "[metadata]",
        "replace = \"a 1.0.0\"",
        "dependencies = [\"a\"]",
        " \"a\", source = \"git+https://example.org/fork#0123456\",",
        "name = 'a'",
        "name = \"a\" # comment",
        "version = 3",
    ] {
        let text = format!("{clean}{refused}\n");
        assert_eq!(
            messages(&check_lockfile("Cargo.lock", &text, Some(PIN))),
            [format!(
                "Cargo.lock: line {}: `{refused}` is not a line cargo writes in a lockfile: the \
                 rules read only its own layout",
                lines + 1
            )]
        );
    }
}

/// A second release of the framework in a lockfile is a second copy of it in the program.
#[test]
fn a_lockfile_has_one_copy_of_the_framework() {
    let text = format!(
        "{}{}{}",
        framework("gpui", PIN),
        framework("gpui", "1.2.4"),
        framework("gpui_platform", "1.1.0"),
    );
    let second = |line: usize, name: &str, release: &str| {
        format!(
            "Cargo.lock: line {line}: `{name}` is at {release}, the root manifest pins 1.2.3: a \
             program has one copy of the UI framework"
        )
    };
    assert_eq!(
        messages(&check_lockfile("Cargo.lock", &text, Some(PIN))),
        [
            second(6, "gpui", "1.2.4"),
            second(11, "gpui_platform", "1.1.0")
        ]
    );
}

/// The application's lockfile holds no crate that compiles WebAssembly to machine code; the
/// runtime's data-structure crates are fine.
#[test]
fn the_application_lockfile_holds_no_compiler() {
    let runtime = format!(
        "{}{}{}",
        package("wasmtime", REGISTRY_SOURCE),
        package("cranelift-entity", REGISTRY_SOURCE),
        package("wasmtime-environ", REGISTRY_SOURCE),
    );
    assert!(check_no_compiler_crates("Cargo.lock", &runtime).is_empty());
    let compiler = format!(
        "{runtime}{}{}",
        package("cranelift-codegen", REGISTRY_SOURCE),
        package("wasmtime-internal-cranelift", REGISTRY_SOURCE),
    );
    let found = messages(&check_no_compiler_crates("Cargo.lock", &compiler));
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found[0].starts_with("Cargo.lock: line 17: `cranelift-codegen` compiles"));
    assert!(found[1].contains("`wasmtime-internal-cranelift` compiles"));
}

/// A lockfile outside the workspace records the workspace crates at the workspace's version;
/// its own packages and registry packages are not compared.
#[test]
fn a_lockfile_outside_the_workspace_follows_the_workspace_version() {
    let text = format!(
        "version = 4\n\n[[package]]\nname = \"geppio-platform\"\nversion = \"0.2.0\"\n\
         dependencies = [\n \"wasmtime\",\n]\n\n[[package]]\nname = \"engine-guest\"\n\
         version = \"0.0.0\"\n\n{}",
        package("geppio-platform", REGISTRY_SOURCE),
    );
    let members = ["geppio-platform", "geppio-core"];
    let path = "src/m/Cargo.lock";
    assert!(check_member_versions(path, &text, &members, "0.2.0").is_empty());
    assert_eq!(
        messages(&check_member_versions(path, &text, &members, "0.3.0")),
        vec![
            "src/m/Cargo.lock: line 3: `geppio-platform` is recorded at `0.2.0`, the workspace \
             is at `0.3.0`: refresh it with `cargo metadata --format-version 1 --offline \
             --manifest-path src/m/Cargo.toml`"
        ]
    );
}
