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
                "manifest_path": "C:\\repo\\src\\a\\Cargo.toml", "links": null,
                "dependencies": [{ "name": "b", "kind": null }, { "name": "x", "kind": "dev" }],
                "targets": [{
                    "name": "build-script-build", "kind": ["custom-build"],
                    "src_path": "C:\\repo\\src\\a\\build.rs", "edition": "2024"
                }]
            },
            {
                "id": "path+file:///repo/b#0.1.0",
                "name": "b",
                "manifest_path": "C:\\repo\\src\\b\\Cargo.toml", "links": null,
                "dependencies": [{ "name": "y", "kind": "build" }], "targets": []
            },
            {
                "id": "x 1", "name": "x", "source": "registry+https://example.org/index",
                "manifest_path": "C:\\cache\\x\\Cargo.toml", "links": null,
                "dependencies": [], "targets": []
            },
            {
                "id": "y 1", "name": "y", "source": "registry+https://example.org/index",
                "manifest_path": "C:\\cache\\y\\Cargo.toml", "links": "native-y",
                "dependencies": [], "targets": []
            },
            {
                "id": "path+file:///ui/src/c#1.0.0", "name": "c", "source": null,
                "manifest_path": "C:\\ui\\src\\c\\Cargo.toml", "links": null,
                "dependencies": [],
                "targets": [
                    {
                        "name": "c", "kind": ["lib", "cdylib"], "src_path": "C:\\ui\\src\\c\\src/lib.rs", "edition": "2024"
                    },
                    {
                        "name": "shared", "kind": ["test"], "src_path": "C:\\ui\\src\\c\\../shared/t.rs", "edition": "2018"
                    }
                ]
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

/// Each target's root is named as the manifest is, from the repository's root, with the `..`
/// the manifest wrote.
#[test]
fn targets_and_links_are_read() {
    let metadata = Metadata::parse(&sample()).unwrap();
    let package = |name: &str| metadata.packages.iter().find(|p| p.name == name).unwrap();
    let targets = |name: &str| -> Vec<(String, String)> {
        package(name)
            .targets
            .iter()
            .map(|t| (t.kind.join(" "), t.src_path.clone()))
            .collect()
    };
    let target = |kind: &str, src_path: &str| (kind.to_owned(), src_path.to_owned());
    assert_eq!(targets("a"), vec![target("custom-build", "src/a/build.rs")]);
    assert_eq!(
        targets("c"),
        vec![
            target("lib cdylib", "../ui/src/c/src/lib.rs"),
            target("test", "../ui/src/c/../shared/t.rs"),
        ]
    );
    assert_eq!(package("a").targets[0].name, "build-script-build");
    assert_eq!(package("a").targets[0].edition, "2024");
    assert_eq!(package("c").targets[1].edition, "2018");
    assert_eq!(package("c").links, None);
    assert_eq!(package("y").links.as_deref(), Some("native-y"));
}

/// A package without its targets or its `links` is an error, never a package that has none.
#[test]
fn a_package_without_its_targets_or_links_is_an_error() {
    let parsed = |replaced: &str, by: &str| Metadata::parse(&sample().replace(replaced, by));
    assert!(matches!(
        parsed("\"targets\":", "\"other\":"),
        Err(Error::Metadata("packages.targets"))
    ));
    assert!(matches!(
        parsed("\"links\":", "\"other\":"),
        Err(Error::Metadata("packages.links"))
    ));
    assert!(matches!(
        parsed("\"links\":null", "\"links\":1"),
        Err(Error::Metadata("packages.links"))
    ));
    assert!(matches!(
        parsed("\"edition\":", "\"other\":"),
        Err(Error::Metadata("edition"))
    ));
    assert!(matches!(
        parsed("\"kind\":[", "\"other\":["),
        Err(Error::Metadata("packages.targets.kind"))
    ));
    assert!(matches!(
        parsed("\"src_path\":", "\"other\":"),
        Err(Error::Metadata("src_path"))
    ));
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
