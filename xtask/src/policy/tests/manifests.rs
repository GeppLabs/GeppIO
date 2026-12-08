use super::super::manifests::*;
use super::messages;

const PIN: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER_PIN: &str = "fedcba9876543210fedcba9876543210fedcba98";

fn framework(name: &str, rev: &str) -> String {
    format!("{name} = {{ git = \"{UI_FRAMEWORK_REPOSITORY}\", rev = \"{rev}\" }}\n")
}

/// A root manifest whose dependency table holds both framework crates and `dependencies`.
fn root(dependencies: &str, extra: &str) -> String {
    format!(
        "# Workspace.\n[workspace]\nmembers = [\n  \"src/a\",\n]\n\n[workspace.package]\n\
         version = \"0.1.0\"\n\n[workspace.dependencies]\n{}{}{dependencies}\n\
         [workspace.lints.rust]\nunsafe_code = \"deny\"\n\n[profile.dev]\ndebug = 0\n{extra}",
        framework("gpui", PIN),
        framework("gpui_platform", PIN),
    )
}

#[test]
fn a_clean_root_manifest_passes_and_gives_the_pin() {
    let text = root(
        "serde = { version = \"=1.0.0\", features = [\"derive\"] }\nregex = \"=1.2.3\"\n\
         a = { path = \"src/a\" }\n",
        "",
    );
    let (violations, pin) = check_root("Cargo.toml", &text);
    assert_eq!(messages(&violations), Vec::<String>::new());
    assert_eq!(pin.as_deref(), Some(PIN));
}

#[test]
fn tables_outside_the_root_allowlist_fail() {
    let text = format!(
        "top = 1\n{}",
        root(
            "",
            "[patch.crates-io]\nregex = { path = \"x\" }\n[target.'cfg(windows)'.dependencies]\n\
             [replace]\n[[workspace.metadata]]\n",
        )
    );
    let found = messages(&check_root("Cargo.toml", &text).0);
    assert_eq!(found.len(), 5, "{found:#?}");
    assert!(found[0].contains("`top` is outside any table"));
    assert!(found[1].contains("`[patch.crates-io]` is not allowed"));
    assert!(found[2].contains("`[target.'cfg(windows)'.dependencies]` is not allowed"));
    assert!(found[3].contains("`[replace]` is not allowed"));
    assert!(found[4].contains("`[[workspace.metadata]]` is not allowed"));
}

#[test]
fn registry_dependencies_need_an_exact_pin() {
    let text = root(
        "serde_json = \"1.0.154\"\nsimilar = { version = \"^3.2.1\" }\nnone = { features = [] }\n\
         odd = true\ndotted.version = \"=1.0.0\"\n",
        "",
    );
    let found = messages(&check_root("Cargo.toml", &text).0);
    assert_eq!(found.len(), 5, "{found:#?}");
    assert!(found[0].contains("`serde_json` version `1.0.154` is not an exact pin"));
    assert!(found[1].contains("`similar` version `^3.2.1` is not an exact pin"));
    assert!(found[2].contains("`none` has no exact version"));
    assert!(found[3].contains("`odd` is not a version string or an inline table"));
    assert!(found[4].contains("write `dotted.version` as one `name = ...` entry"));
}

#[test]
fn path_dependencies_stay_inside_the_repository() {
    let text = root(
        "up = { path = \"../outside\" }\nabsolute = { path = \"/outside\" }\n\
         drive = { path = \"C:/outside\" }\nback = { path = \"src/../../outside\" }\n",
        "",
    );
    let found = messages(&check_root("Cargo.toml", &text).0);
    assert_eq!(found.len(), 4, "{found:#?}");
    assert!(
        found
            .iter()
            .all(|message| message.contains("leaves the repository"))
    );
    assert!(inside_repository("examples/consumer", "../../src/geppui"));
    assert!(!inside_repository("examples/consumer", "../../../outside"));
}

#[test]
fn git_dependencies_are_only_the_pinned_framework() {
    let text = format!(
        "[workspace.dependencies]\n{}gpui_platform = {{ git = \"https://example.org/fork\", rev = \
         \"{PIN}\" }}\nother = {{ git = \"{UI_FRAMEWORK_REPOSITORY}\", rev = \"{PIN}\" }}\n",
        framework("gpui", "abc123"),
    );
    let (violations, pin) = check_root("Cargo.toml", &text);
    let found = messages(&violations);
    assert_eq!(pin, None);
    assert_eq!(found.len(), 4, "{found:#?}");
    assert!(found[0].contains("`gpui`: `rev` must be a full 40-character commit"));
    assert!(found[1].contains("git source `https://example.org/fork` is not"));
    assert!(found[2].contains("`other`: only the UI framework crates may come from git"));
    assert!(found[3].contains("`gpui` must come from"));
}

#[test]
fn branch_pins_and_split_revisions_fail() {
    let text = format!(
        "[workspace.dependencies]\ngpui = {{ git = \"{UI_FRAMEWORK_REPOSITORY}\", branch = \"main\", \
         rev = \"{PIN}\" }}\n{}",
        framework("gpui_platform", OTHER_PIN),
    );
    let (violations, pin) = check_root("Cargo.toml", &text);
    let found = messages(&violations);
    assert_eq!(pin, None);
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found[0].contains("pin by `rev` only"));
    assert!(found[1].contains("must share one `rev`"));
    assert!(!is_full_commit(&PIN.to_uppercase()));
}

const MEMBER: &str = "[package]\nname = \"a\"\nversion.workspace = true\n\n[[bin]]\nname = \"a\"\n\
                      \n[dependencies]\nb.workspace = true\nc = { workspace = true, features = \
                      [\"x\"] }\n\n[lints]\nworkspace = true\n";

#[test]
fn a_clean_member_manifest_passes() {
    assert_eq!(
        messages(&check_member("src/a/Cargo.toml", MEMBER)),
        Vec::<String>::new()
    );
}

#[test]
fn a_member_may_take_build_dependencies_from_the_workspace() {
    let text = format!("{MEMBER}[build-dependencies]\nserde_json.workspace = true\n");
    assert_eq!(
        messages(&check_member("src/a/Cargo.toml", &text)),
        Vec::<String>::new()
    );
}

/// A normal dependency may be optional, turned on by a feature of the member.
#[test]
fn a_member_may_take_an_optional_dependency_from_the_workspace() {
    let text = MEMBER.replace(
        "b.workspace = true\n",
        "b = { workspace = true, optional = true }\nd = { workspace = true, features = [\"x\"], optional = true }\n",
    );
    assert_eq!(
        messages(&check_member("src/a/Cargo.toml", &text)),
        Vec::<String>::new()
    );
}

#[test]
fn member_dependencies_come_from_the_workspace_only() {
    let text = format!(
        "{MEMBER}[dev-dependencies]\nregex = \"=1.0.0\"\nd = {{ version = \"=1\" }}\n\
         h = {{ workspace = true, optional = true }}\n\
         [build-dependencies]\ne = {{ workspace = true, default-features = false }}\n\
         f.workspace = false\ng.features = [\"x\"]\n"
    );
    let found = messages(&check_member("src/a/Cargo.toml", &text));
    assert_eq!(found.len(), 6, "{found:#?}");
    for (message, name) in found
        .iter()
        .zip(["regex", "d", "h", "e", "f.workspace", "g.features"])
    {
        assert!(
            message.contains(&format!("`{name}` must be `name.workspace = true`")),
            "{message}"
        );
    }
}

#[test]
fn members_need_workspace_lints_and_allowed_tables() {
    let without_lints = MEMBER.replace("[lints]\nworkspace = true\n", "");
    let found = messages(&check_member("src/a/Cargo.toml", &without_lints));
    assert_eq!(
        found,
        vec!["src/a/Cargo.toml: line 1: `[lints]` must contain `workspace = true`"]
    );

    let off = MEMBER.replace(
        "[lints]\nworkspace = true\n",
        "[lints]\nworkspace = false\n",
    );
    assert_eq!(messages(&check_member("src/a/Cargo.toml", &off)).len(), 1);

    let extra = format!("{MEMBER}[bin]\n[target.'cfg(unix)'.dependencies]\n[patch.crates-io]\n");
    let found = messages(&check_member("src/a/Cargo.toml", &extra));
    assert_eq!(found.len(), 3, "{found:#?}");
    assert!(
        found
            .iter()
            .all(|message| message.contains("is not allowed"))
    );
}

fn consumer(gpui_rev: &str, extra: &str) -> String {
    format!(
        "[package]\nname = \"consumer\"\n\n[workspace]\n\n[dependencies]\n\
         geppui = {{ path = \"../../src/geppui\" }}\n{}{}\n[profile.dev]\ndebug = 0\n{extra}",
        framework("gpui", gpui_rev),
        framework("gpui_platform", PIN),
    )
}

#[test]
fn the_consumer_uses_the_workspace_pin() {
    let base = "examples/consumer";
    assert!(check_consumer("c/Cargo.toml", base, &consumer(PIN, ""), Some(PIN)).is_empty());

    let found = messages(&check_consumer(
        "c/Cargo.toml",
        base,
        &consumer(OTHER_PIN, ""),
        Some(PIN),
    ));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains(&format!(
        "`gpui` is at `rev` {OTHER_PIN}, the workspace pins {PIN}"
    )));

    let elsewhere = consumer(PIN, "").replace("../../src/geppui", "../../../geppui");
    let found = messages(&check_consumer("c/Cargo.toml", base, &elsewhere, Some(PIN)));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("leaves the repository"));

    let fork = consumer(PIN, "").replacen(UI_FRAMEWORK_REPOSITORY, "https://example.org/fork", 1);
    let found = messages(&check_consumer("c/Cargo.toml", base, &fork, Some(PIN)));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("git source `https://example.org/fork`"));
}

#[test]
fn the_consumer_keeps_both_framework_crates_and_its_tables() {
    let base = "examples/consumer";
    let without = consumer(PIN, "").replace(&framework("gpui_platform", PIN), "");
    let found = messages(&check_consumer("c/Cargo.toml", base, &without, Some(PIN)));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("`gpui_platform` must come from"));

    let patched = consumer(PIN, "[patch.crates-io]\n[profile.release]\n");
    let found = messages(&check_consumer("c/Cargo.toml", base, &patched, Some(PIN)));
    assert_eq!(found.len(), 2, "{found:#?}");
}

/// The compile guard of the `automation` feature takes debug assertions as the sign of a test
/// build: the profiles of the builds without the feature never set them, and never reach a
/// per-package or build-script setting through a dotted key.
#[test]
fn the_plain_profiles_set_no_debug_assertions_and_no_dotted_key() {
    let ok = root(
        "",
        "[profile.dev]\ndebug = 0\n\n[profile.release]\ndebug = \"line-tables-only\"\n\
         lto = \"fat\"\ncodegen-units = 1\n",
    );
    assert_eq!(
        messages(&check_root("Cargo.toml", &ok).0),
        Vec::<String>::new()
    );
    for (profile, entry) in [
        ("release", "debug-assertions = true"),
        ("release", "debug-assertions = false"),
        ("release", "package.geppio.debug-assertions = true"),
        ("release", "build-override.opt-level = 0"),
        ("dev", "debug-assertions = false"),
        ("dev", "package.geppio.opt-level = 3"),
    ] {
        let text = root("", &format!("[profile.{profile}]\n{entry}\n"));
        let found = messages(&check_root("Cargo.toml", &text).0);
        assert_eq!(found.len(), 1, "{entry}: {found:#?}");
        assert!(
            found[0].contains(&format!("is not allowed in `[profile.{profile}]`")),
            "{found:#?}"
        );
    }
}

#[test]
fn the_uitest_profile_must_inherit_dev() {
    let ok = root("", "[profile.uitest]\ninherits = \"dev\"\n");
    assert_eq!(
        messages(&check_root("Cargo.toml", &ok).0),
        Vec::<String>::new()
    );
    for body in [
        "inherits = \"release\"\n",
        "debug = 0\n",
        "",
        "inherits = \"dev\"\nopt-level = 3\n",
        "inherits = \"dev\"\ndebug-assertions = false\n",
    ] {
        let text = root("", &format!("[profile.uitest]\n{body}"));
        let found = messages(&check_root("Cargo.toml", &text).0);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(
            found[0].contains("must contain exactly `inherits = \"dev\"`"),
            "{found:#?}"
        );
    }
    let other = root("", "[profile.bench]\ninherits = \"dev\"\n");
    let found = messages(&check_root("Cargo.toml", &other).0);
    assert!(
        found[0].contains("`[profile.bench]` is not allowed"),
        "{found:#?}"
    );
}

/// The optimised test build is the release profile with debug assertions and nothing else,
/// and no third profile is admitted beside it and `uitest`.
#[test]
fn the_perf_profile_must_be_release_with_debug_assertions_only() {
    let ok = root(
        "",
        "[profile.release]\nlto = \"fat\"\n\n[profile.uitest]\ninherits = \"dev\"\n\n\
         # The optimised test build.\n[profile.perf]\ninherits = \"release\"\n\
         debug-assertions = true # the compile guard\n",
    );
    assert_eq!(
        messages(&check_root("Cargo.toml", &ok).0),
        Vec::<String>::new()
    );
    for body in [
        "",
        "inherits = \"release\"\n",
        "debug-assertions = true\n",
        "inherits = \"dev\"\ndebug-assertions = true\n",
        "inherits = \"uitest\"\ndebug-assertions = true\n",
        "inherits = \"release\"\ndebug-assertions = false\n",
        "inherits = \"release\"\ndebug-assertions = \"true\"\n",
        "inherits = \"release\"\ndebug-assertions = true\nlto = \"off\"\n",
        "inherits = \"release\"\ndebug-assertions = true\nopt-level = 0\n",
        "inherits = \"release\"\ndebug-assertions = true\ndebug-assertions = true\n",
    ] {
        let text = root("", &format!("[profile.perf]\n{body}"));
        let found = messages(&check_root("Cargo.toml", &text).0);
        assert_eq!(found.len(), 1, "{body:?}: {found:#?}");
        assert!(
            found[0].contains(
                "`[profile.perf]` must contain exactly `inherits = \"release\"` and \
                 `debug-assertions = true`"
            ),
            "{found:#?}"
        );
    }
    // A table under the profile, another optimised profile or the same settings under another
    // name are not this profile.
    for other in [
        "[profile.perf]\ninherits = \"release\"\ndebug-assertions = true\n\
         [profile.perf.package.geppio]\nopt-level = 0\n",
        "[profile.perf]\ninherits = \"release\"\ndebug-assertions = true\n\
         [profile.perf.build-override]\nopt-level = 0\n",
        "[profile.timed]\ninherits = \"release\"\ndebug-assertions = true\n",
        "[profile.bench]\ndebug-assertions = true\n",
    ] {
        let found = messages(&check_root("Cargo.toml", &root("", other)).0);
        assert_eq!(found.len(), 1, "{other:?}: {found:#?}");
        assert!(found[0].contains("is not allowed"), "{found:#?}");
    }
    // The example outside the workspace has neither extra profile.
    let consumer = consumer(PIN, "[profile.perf]\ninherits = \"release\"\n");
    let found = messages(&check_consumer(
        "c/Cargo.toml",
        "examples/consumer",
        &consumer,
        Some(PIN),
    ));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("`[profile.perf]` is not allowed"));
}

#[test]
fn only_test_only_features_enable_test_support() {
    let ok = format!(
        "{MEMBER}[dev-dependencies]\ngpui = {{ workspace = true, features = [\"test-support\"] }}\n\
         [features]\ntest-support = [\"gpui/test-support\"]\n\
         automation = [\"geppui/automation\", \"gpui/test-support\", \"m/samples\"]\n\
         samples = []\nquiet = []\n"
    );
    assert_eq!(
        messages(&check_member("src/a/Cargo.toml", &ok)),
        Vec::<String>::new()
    );
    let bad = format!(
        "{MEMBER}[features]\nfast = [\"gpui/test-support\"]\ndefault = [\"automation\"]\n\
         odd = \"automation\"\nextra = [\"m/samples\"]\n"
    );
    let found = messages(&check_member("src/a/Cargo.toml", &bad));
    assert_eq!(found.len(), 4, "{found:#?}");
    assert!(found[0].contains("feature `fast` enables test support"));
    assert!(found[1].contains("feature `default` enables test support"));
    assert!(found[2].contains("feature `odd` must be a list of strings"));
    assert!(found[3].contains("feature `extra` enables test support"));
    let shipped = MEMBER.replace(
        "c = { workspace = true, features = [\"x\"] }",
        "c = { workspace = true, features = [\"test-support\"] }",
    );
    let found = messages(&check_member("src/a/Cargo.toml", &shipped));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("`c` enables test support in `[dependencies]`"));
    // The model's sample widgets are test support too.
    let samples = MEMBER.replace(
        "c = { workspace = true, features = [\"x\"] }",
        "c = { workspace = true, features = [\"samples\"] }",
    );
    let found = messages(&check_member("src/a/Cargo.toml", &samples));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("`c` enables test support in `[dependencies]`"));
}
