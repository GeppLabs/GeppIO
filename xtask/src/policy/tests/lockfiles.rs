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
