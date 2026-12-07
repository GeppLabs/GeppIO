use super::super::engine::*;
use super::messages;

const ROOT: &str = "[workspace]\nresolver = \"3\"\nmembers = [\"guest\", \"precompile\"]\n\n\
                    [workspace.package]\nversion = \"0.0.0\"\n\n[workspace.dependencies]\n\
                    rquickjs = { version = \"=0.15.0\", default-features = false }\n\
                    geppio-platform = { path = \"../../geppio-platform\", features = [\"engine\"] }\n\n\
                    [workspace.lints.rust]\nunsafe_code = \"deny\"\n\n[profile.release]\nlto = \"fat\"\n\n\
                    [profile.tool]\ninherits = \"release\"\n";

const GUEST: &str = "[package]\nname = \"g\"\nversion.workspace = true\n\n[dependencies]\n\
                     rquickjs.workspace = true\n\n[lints]\nworkspace = true\n";

#[test]
fn the_module_workspace_as_written_passes() {
    assert_eq!(messages(&check_root(ROOT)), Vec::<String>::new());
    let (path, allowed) = ENGINE_MODULE_MEMBERS[0];
    assert_eq!(
        messages(&check_engine_member(path, allowed, GUEST)),
        Vec::<String>::new()
    );
}

/// Exact pins, paths inside the repository, no git source, no other table.
#[test]
fn the_module_workspace_pins_every_dependency() {
    let loose = ROOT.replace("=0.15.0", "0.15");
    assert_eq!(check_root(&loose).len(), 1);
    let outside = ROOT.replace("../../geppio-platform", "../../../../elsewhere");
    assert_eq!(check_root(&outside).len(), 1);
    let git = format!("{ROOT}[workspace.dependencies.x]\n");
    assert_eq!(check_root(&git).len(), 1, "a table outside the allowed set");
    let git = ROOT.replace(
        "rquickjs = { version = \"=0.15.0\", default-features = false }",
        "rquickjs = { git = \"https://example.invalid/x\", rev = \"abc\" }",
    );
    assert!(!check_root(&git).is_empty());
    let patched = format!("{ROOT}[patch.crates-io]\nrquickjs = {{ path = \"x\" }}\n");
    assert_eq!(check_root(&patched).len(), 1);
}

/// A member of the application's workspace takes the runtime with the root's features only.
#[test]
fn the_runtime_is_taken_with_the_root_features_only() {
    let plain = "[dependencies]\nwasmtime = { workspace = true, optional = true }\n\
                 [dev-dependencies]\nwasmtime.workspace = true\n";
    assert!(check_runtime_features("src/a/Cargo.toml", plain).is_empty());
    let widened = "[dependencies]\nwasmtime.workspace = true\n\
                   [dev-dependencies]\nwasmtime = { workspace = true, features = [\"wat\"] }\n";
    assert_eq!(
        messages(&check_runtime_features("src/a/Cargo.toml", widened)),
        vec![
            "src/a/Cargo.toml: line 4: `wasmtime` is taken with the root manifest's features \
             only, so its tests run what the application will"
        ]
    );
}

/// No feature of a member turns on one of the runtime's; `dep:` (the optional dependency
/// itself) is allowed.
#[test]
fn no_feature_turns_on_one_of_the_runtime() {
    let own = "[dependencies]\nwasmtime = { workspace = true, optional = true }\n\
               [features]\nengine = [\"dep:wasmtime\"]\n";
    assert!(check_runtime_features("src/a/Cargo.toml", own).is_empty());
    let widened = "[features]\nengine = [\"dep:wasmtime\", \"wasmtime/cranelift\"]\n\
                   debug = [\"wasmtime?/coredump\"]\n";
    assert_eq!(
        messages(&check_runtime_features("src/a/Cargo.toml", widened)),
        vec![
            "src/a/Cargo.toml: line 2: feature `engine` turns on `wasmtime/cranelift`: \
             `wasmtime` has the root manifest's features only",
            "src/a/Cargo.toml: line 3: feature `debug` turns on `wasmtime?/coredump`: \
             `wasmtime` has the root manifest's features only",
        ]
    );
}

/// A member names only its approved dependencies, from the module's workspace.
#[test]
fn a_member_names_only_its_approved_dependencies() {
    let (path, allowed) = ENGINE_MODULE_MEMBERS[0];
    let more = GUEST.replace(
        "rquickjs.workspace = true\n",
        "rquickjs.workspace = true\nserde.workspace = true\n\n[build-dependencies]\ncc.workspace = true\n",
    );
    let found = messages(&check_engine_member(path, allowed, &more));
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found[0].contains("`serde` is not among its approved dependencies (rquickjs)"));
    assert!(found[1].contains("`cc` is not among its approved dependencies"));
    let direct = GUEST.replace("rquickjs.workspace = true", "rquickjs = \"=0.15.0\"");
    assert_eq!(check_engine_member(path, allowed, &direct).len(), 1);
}
