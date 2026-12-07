use super::super::lockfiles::*;
use super::super::manifests::UI_FRAMEWORK_REPOSITORY;
use super::messages;

const PIN: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER_PIN: &str = "fedcba9876543210fedcba9876543210fedcba98";

fn package(name: &str, source: &str) -> String {
    format!("[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\nsource = \"{source}\"\n\n")
}

fn framework_source(rev: &str) -> String {
    format!("git+{UI_FRAMEWORK_REPOSITORY}?rev={rev}#{rev}")
}

#[test]
fn registry_and_allowed_git_sources_pass() {
    let text = format!(
        "version = 4\n\n[[package]]\nname = \"member\"\nversion = \"0.1.0\"\n\n{}{}{}",
        package("serde", REGISTRY_SOURCE),
        package("gpui", &framework_source(PIN)),
        package("other", &format!("git+{}?rev=1#1", GIT_SOURCES[1])),
    );
    assert!(check_lockfile("Cargo.lock", &text, Some(PIN)).is_empty());
}

#[test]
fn other_registries_and_repositories_fail() {
    let text = format!(
        "{}{}{}{}",
        package("a", "sparse+https://index.crates.io/"),
        package("b", "registry+https://example.org/index"),
        package(
            "c",
            &format!("git+https://example.org/fork?rev={PIN}#{PIN}")
        ),
        "[[package]]\nname = \"d\"\nsource = unquoted\n",
    );
    let found = messages(&check_lockfile("Cargo.lock", &text, Some(PIN)));
    assert_eq!(
        found,
        vec![
            "Cargo.lock: line 4: source `sparse+https://index.crates.io/` is not allowed",
            "Cargo.lock: line 9: source `registry+https://example.org/index` is not allowed",
            "Cargo.lock: line 14: git source `https://example.org/fork` is not in the allowed list",
            "Cargo.lock: line 18: unreadable `source`",
        ]
    );
}

#[test]
fn the_framework_source_carries_exactly_the_pinned_commit() {
    let moved = package("gpui", &framework_source(OTHER_PIN));
    let found = messages(&check_lockfile("Cargo.lock", &moved, Some(PIN)));
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("is not at the pinned commit"));

    let mixed = package(
        "gpui",
        &format!("git+{UI_FRAMEWORK_REPOSITORY}?rev={PIN}#{OTHER_PIN}"),
    );
    assert_eq!(check_lockfile("Cargo.lock", &mixed, Some(PIN)).len(), 1);

    let branch = package(
        "gpui",
        &format!("git+{UI_FRAMEWORK_REPOSITORY}?branch=main#{PIN}"),
    );
    assert_eq!(check_lockfile("Cargo.lock", &branch, Some(PIN)).len(), 1);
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
