use super::super::manifests::*;
use super::messages;

const PIN: &str = "1.2.3";
const OTHER_PIN: &str = "1.2.4";

fn framework(name: &str, release: &str) -> String {
    format!("{name} = \"={release}\"\n")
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
    assert!(stays_inside("examples/consumer", "../../src/geppui"));
    assert!(!stays_inside("examples/consumer", "../../../outside"));
}

/// The root manifest may take the three libraries from GeppUI beside the repository, each by
/// its name from its own folder and by that relative path only.
#[test]
fn the_root_takes_only_the_libraries_from_geppui_beside_it() {
    let libraries = "geppui-board = { path = \"../GeppUI/src/geppui-board\" }\n\
                     geppui = { path = \"../GeppUI/src/geppui\" }\n\
                     geppui-board-view = { path = \"../GeppUI/src/geppui-board-view\" }\n";
    let text = root(libraries, "");
    assert_eq!(
        messages(&check_root("Cargo.toml", &text).0),
        Vec::<String>::new()
    );
    let elsewhere = root(
        "other = { path = \"../GeppUI/src/geppui\" }\n\
         geppui = { path = \"../GeppUI/src/geppui-board\" }\n\
         geppui-board = { path = \"../GeppUI/src/geppui-board/\" }\n\
         geppui-board-view = { path = \"../GeppUI/../GeppUI/src/geppui-board-view\" }\n\
         geppui-text = { path = \"../GeppUI/src/geppui-text\" }\n\
         sibling = { path = \"../Other/src/geppui\" }\n\
         drive = { path = \"C:/GeppUI/src/geppui\" }\n",
        "",
    );
    let found = messages(&check_root("Cargo.toml", &elsewhere).0);
    assert_eq!(found.len(), 7, "{found:#?}");
    assert!(
        found[0].contains(
            "`other` path `../GeppUI/src/geppui` leaves the repository; only GeppUI's \
             libraries may, each from its path: `geppui-board` from \
             `../GeppUI/src/geppui-board`, `geppui` from `../GeppUI/src/geppui`, \
             `geppui-board-view` from `../GeppUI/src/geppui-board-view`"
        ),
        "{found:#?}"
    );
    assert!(
        found
            .iter()
            .all(|message| message.contains("leaves the repository")),
        "{found:#?}"
    );
}

#[test]
fn nothing_comes_from_a_git_repository() {
    let text = root(
        "tool = { git = \"https://example.org/tool\", rev = \"0123456\" }\n\
         both = { git = \"https://example.org/both\", version = \"=1.0.0\" }\n",
        "",
    );
    assert_eq!(
        messages(&check_root("Cargo.toml", &text).0),
        [(13, "tool"), (14, "both")].map(|(line, name)| format!(
            "Cargo.toml: line {line}: `{name}` comes from a git repository: take a published \
             version from the registry"
        ))
    );
}

/// Another registry is another source, whatever name the manifest gives it, and no other key
/// passes unseen.
#[test]
fn a_dependency_is_named_by_its_version_or_its_path() {
    let text = root(
        "one = { version = \"=1.0.0\", registry = \"other\" }\n\
         two = { version = \"=1.0.0\", registry-index = \"https://example.org/index\" }\n\
         three = { path = \"src/three\", registry = \"other\", optional = true }\n",
        "",
    );
    let refused = |line: usize, name: &str, key: &str| {
        format!(
            "Cargo.toml: line {line}: `{name}` has `{key}`: a dependency is named by its version \
             or its path, with its features"
        )
    };
    assert_eq!(
        messages(&check_root("Cargo.toml", &text).0),
        [
            refused(13, "one", "registry"),
            refused(14, "two", "registry-index"),
            refused(15, "three", "registry"),
            refused(15, "three", "optional"),
        ]
    );
}

/// The two crates of the framework are at one release: three numbers, from the registry, under
/// their own names.
#[test]
fn the_framework_is_at_one_published_release() {
    let with = |gpui: &str| {
        let text = format!(
            "[workspace.dependencies]\n{gpui}\n{}",
            framework("gpui_platform", PIN)
        );
        let (violations, pin) = check_root("Cargo.toml", &text);
        (messages(&violations), pin)
    };
    for allowed in [
        "gpui = \"=1.2.3\"",
        "gpui = { version = \"=1.2.3\", default-features = false, features = [\"x\"] }",
    ] {
        assert_eq!(with(allowed), (Vec::new(), Some(PIN.to_owned())));
    }
    let unpinned = "Cargo.toml: line 2: `gpui` must be pinned at a published release from the \
                    registry (`=x.y.z`)";
    for refused in [
        "gpui = \"=1.2.3-pre.1\"",
        "gpui = \"=1.2\"",
        "gpui = \"=1.2.3.4\"",
        "gpui = \"=1.2.*\"",
        "gpui = \"1.2.3\"",
        "gpui = { version = \"1.2.3\" }",
        "gpui = { features = [\"x\"] }",
        "gpui = { git = \"https://example.org/gpui\", version = \"=1.2.3\" }",
        "gpui = { path = \"src/gpui\", version = \"=1.2.3\" }",
        "gpui = { package = \"gpui-fork\", version = \"=1.2.3\" }",
        "gpui = { registry = \"other\", version = \"=1.2.3\" }",
    ] {
        let (found, pin) = with(refused);
        assert_eq!(
            found.last().map(String::as_str),
            Some(unpinned),
            "{refused}"
        );
        assert_eq!(pin, None, "{refused}");
    }
    let (found, pin) = with("");
    assert_eq!(
        found,
        ["Cargo.toml: `gpui` must be pinned at a published release from the registry (`=x.y.z`)"]
    );
    assert_eq!(pin, None);
    let (found, pin) = with(&framework("gpui", OTHER_PIN));
    assert_eq!(
        found,
        ["Cargo.toml: `gpui` and `gpui_platform` must be pinned at one release"]
    );
    assert_eq!(pin, None);
}

/// A dependency under another name would pass every rule that goes by the names.
#[test]
fn a_dependency_has_its_own_name() {
    let text = root(
        "regex = { package = \"other\", version = \"=1.0.0\" }\n\
         a = { package = \"b\", path = \"src/b\" }\n",
        "",
    );
    let found = messages(&check_root("Cargo.toml", &text).0);
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(
        found[0].starts_with("Cargo.toml: line 13: `regex` stands for another package (`package`)"),
        "{found:#?}"
    );
    assert!(
        found[1].starts_with("Cargo.toml: line 14: `a` stands for another package"),
        "{found:#?}"
    );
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

/// A crate takes its workspace from the folders above it, never from one it names: GeppUI's
/// libraries, built from beside the repository, are checked by the same rule.
#[test]
fn a_package_never_names_its_workspace() {
    for entry in [
        "workspace = \"../../Shadow\"",
        "workspace = '../Shadow'",
        "workspace.path = \"x\"",
    ] {
        let text = MEMBER.replace(
            "version.workspace = true\n",
            &format!("version.workspace = true\n{entry}\n"),
        );
        let found = messages(&check_member("../GeppUI/src/geppui/Cargo.toml", &text));
        assert_eq!(
            found,
            vec![
                "../GeppUI/src/geppui/Cargo.toml: line 4: `[package] workspace` is not \
                 allowed: a crate takes its workspace, and what it inherits, from the root \
                 manifest above it"
            ],
            "{entry}"
        );
    }
}

/// A feature turned on in `[workspace.dependencies]` reaches every crate that takes the
/// dependency, so a test-only one would reach the shipped build.
#[test]
fn the_workspace_turns_on_no_test_only_feature() {
    let text = root(
        "tool = { version = \"=1.0.0\", features = [\"derive\", \"automation\"] }\n\
         lib = { path = \"src/lib\", features = [\"other/test-support\"] }\n\
         fine = { version = \"=1.0.0\", features = [\"derive\"] }\n",
        "",
    );
    let found = messages(&check_root("Cargo.toml", &text).0);
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(
        found[0].starts_with(
            "Cargo.toml: line 13: `tool` turns on `automation` for every crate that takes it \
             from the workspace, shipped builds included"
        ),
        "{found:#?}"
    );
    assert!(
        found[1].starts_with("Cargo.toml: line 14: `lib` turns on `other/test-support`"),
        "{found:#?}"
    );
    let framework = root("", "").replace(
        &framework("gpui", PIN),
        &format!("gpui = {{ version = \"={PIN}\", features = [\"test-support\"] }}\n"),
    );
    let found = messages(&check_root("Cargo.toml", &framework).0);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("`gpui` turns on `test-support`"),
        "{found:#?}"
    );
}

/// cargo reads each of these as a path outside the repository or a test-only feature.
#[test]
fn an_inline_table_hides_no_path_and_no_feature() {
    for fields in [
        "\"path\" = \"../outside\"",
        "'path' = \"../outside\"",
        "path = \"..\\u002Foutside\"",
        "\"features\" = [\"test-support\"]",
        "features = [\"test\\u002Dsupport\"]",
    ] {
        let text = root(
            &format!("tool = {{ version = \"=1.0.0\", {fields} }}\n"),
            "",
        );
        let found = messages(&check_root("Cargo.toml", &text).0);
        assert_eq!(found.len(), 1, "{fields}: {found:#?}");
        assert!(
            found[0].starts_with("Cargo.toml: line 13: not a table header"),
            "{fields}: {found:#?}"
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

/// A run of the whole workspace hides both: another member's tests turn the feature on.
#[test]
fn a_crate_that_uses_the_shared_one_has_its_test_support_in_its_tests_alone() {
    let shared = "geppio-app-core.workspace = true\n";
    let member = |tests: &str| {
        MEMBER.replace(
            "b.workspace = true\n",
            &format!("b.workspace = true\n{shared}"),
        ) + tests
    };
    let supported = "[dev-dependencies]\ngeppio-app-core = { workspace = true, features = \
                     [\"test-support\"] }\n";
    assert_eq!(
        messages(&check_member("src/a/Cargo.toml", &member(supported))),
        Vec::<String>::new()
    );
    for without in ["", "[dev-dependencies]\ngeppio-app-core.workspace = true\n"] {
        let found = messages(&check_member("src/a/Cargo.toml", &member(without)));
        assert_eq!(found.len(), 1, "{without:?}: {found:#?}");
        assert!(found[0].contains("has it in `[dev-dependencies]` too"));
    }
    for key in ["automation", "samples", "test-support"] {
        for reached in [
            "geppio-app-core/test-support",
            "geppio-app-core?/test-support",
        ] {
            let features = format!("{supported}[features]\n{key} = [\"{reached}\"]\n");
            let found = messages(&check_member("src/a/Cargo.toml", &member(&features)));
            assert_eq!(found.len(), 1, "{key}, {reached}: {found:#?}");
            assert!(found[0].contains("which only `[dev-dependencies]` may"));
        }
    }
    // One of its own features would do it under another name.
    let own = MEMBER.replace(
        "name = \"a\"\nversion",
        "name = \"geppio-app-core\"\nversion",
    );
    assert_ne!(own, MEMBER);
    let by_itself =
        format!("{own}[features]\ntest-support = []\nautomation = [\"test-support\"]\n");
    let found = messages(&check_member("src/geppio-app-core/Cargo.toml", &by_itself));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("feature `automation` turns on the test support"));
}
