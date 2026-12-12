use serde_json::json;

use super::*;

fn sample() -> String {
    json!({
        "workspace_root": "C:\\repo",
        "workspace_members": ["path+file:///repo/a#0.1.0", "path+file:///repo/b#0.1.0"],
        "packages": [
            {
                "id": "path+file:///repo/a#0.1.0",
                "name": "a",
                "manifest_path": "C:\\repo\\src\\a\\Cargo.toml",
                "dependencies": [{ "name": "b", "kind": null }, { "name": "x", "kind": "dev" }]
            },
            {
                "id": "path+file:///repo/b#0.1.0",
                "name": "b",
                "manifest_path": "C:\\repo\\src\\b\\Cargo.toml",
                "dependencies": [{ "name": "y", "kind": "build" }]
            },
            {
                "id": "x 1", "name": "x", "source": "registry+https://example.org/index",
                "manifest_path": "C:\\cache\\x\\Cargo.toml", "dependencies": []
            },
            {
                "id": "y 1", "name": "y", "source": "registry+https://example.org/index",
                "manifest_path": "C:\\cache\\y\\Cargo.toml", "dependencies": []
            },
            {
                "id": "path+file:///ui/src/c#1.0.0", "name": "c", "source": null,
                "manifest_path": "C:\\ui\\src\\c\\Cargo.toml", "dependencies": []
            }
        ],
        "resolve": { "nodes": [
            { "id": "path+file:///repo/a#0.1.0", "dependencies": ["path+file:///repo/b#0.1.0", "x 1"], "features": [] },
            { "id": "path+file:///repo/b#0.1.0", "dependencies": ["y 1"], "features": [] },
            { "id": "x 1", "dependencies": [], "features": ["default", "std"] },
            { "id": "y 1", "dependencies": [], "features": [] },
            { "id": "path+file:///ui/src/c#1.0.0", "dependencies": [], "features": [] }
        ] }
    })
    .to_string()
}

#[test]
fn members_dependencies_and_manifests_are_read() {
    let metadata = Metadata::parse(&sample()).unwrap();
    let members = metadata.member_packages();
    assert_eq!(members.len(), 2);
    assert_eq!(members[0].name, "a");
    assert_eq!(members[0].manifest, "src/a/Cargo.toml");
    assert_eq!(members[0].dependencies, vec!["b", "x"]);
    assert_eq!(members[0].runtime, vec!["b"]);
    assert_eq!(members[1].dependencies, vec!["y"]);
    assert!(members[1].runtime.is_empty());
    let outside = metadata.packages.iter().find(|p| p.name == "x").unwrap();
    assert_eq!(outside.manifest, "C:/cache/x/Cargo.toml");
    assert!(!outside.local);
}

/// The packages built from a path are the members and the libraries beside the repository,
/// whose manifests are named from the repository's root.
#[test]
fn path_packages_include_the_libraries_beside_the_repository() {
    let metadata = Metadata::parse(&sample()).unwrap();
    let local: Vec<(&str, &str, bool)> = metadata
        .path_packages()
        .into_iter()
        .map(|p| (p.name.as_str(), p.manifest.as_str(), metadata.is_member(p)))
        .collect();
    assert_eq!(
        local,
        vec![
            ("a", "src/a/Cargo.toml", true),
            ("b", "src/b/Cargo.toml", true),
            ("c", "../ui/src/c/Cargo.toml", false),
        ]
    );
    assert_eq!(metadata.member_packages().len(), 2);
}

#[test]
fn reachability_follows_every_resolved_edge() {
    let metadata = Metadata::parse(&sample()).unwrap();
    let reached: Vec<String> = metadata
        .reachable_names("path+file:///repo/a#0.1.0")
        .into_iter()
        .collect();
    assert_eq!(reached, vec!["b", "x", "y"]);
    assert!(metadata.reachable_names("y 1").is_empty());
}

#[test]
fn resolved_features_are_read() {
    let metadata = Metadata::parse(&sample()).unwrap();
    assert_eq!(metadata.features["x 1"], vec!["default", "std"]);
    assert!(metadata.features["y 1"].is_empty());
}

#[test]
fn a_document_without_the_expected_fields_is_an_error() {
    assert!(matches!(
        Metadata::parse("not json"),
        Err(Error::Metadata(_))
    ));
    assert!(matches!(
        Metadata::parse(r#"{"workspace_root": "x", "packages": []}"#),
        Err(Error::Metadata("workspace_members"))
    ));
    let without_resolve = json!({
        "workspace_root": "x", "workspace_members": [], "packages": []
    });
    assert!(matches!(
        Metadata::parse(&without_resolve.to_string()),
        Err(Error::Metadata("resolve.nodes"))
    ));
}
