use crate::policy::libraries::{check, product_names};

#[test]
fn the_product_names_come_from_the_repository_url() {
    let manifest = "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"1.0.0\"\n\
                    repository = \"https://example.org/AcmeLabs/Widgetry.git\"\n";
    assert_eq!(product_names(manifest), ["AcmeLabs", "Widgetry"]);
    assert!(product_names("[workspace.package]\nversion = \"1.0.0\"\n").is_empty());
    assert!(product_names("[workspace.package]\nrepository = \"nowhere\"\n").is_empty());
}

#[test]
fn a_library_that_names_the_product_fails_in_any_case() {
    let names = vec!["AcmeLabs".to_owned(), "Widgetry".to_owned()];
    let files = vec![
        (
            "../GeppUI/src/geppui/src/a.rs".to_owned(),
            "fn a() {}\n// the widgetry app\n".to_owned(),
        ),
        (
            "../GeppUI/src/geppui-board/Cargo.toml".to_owned(),
            "description = \"for ACMELABS\"\n".to_owned(),
        ),
        (
            "../GeppUI/src/geppui-board-view/src/c.rs".to_owned(),
            "/// Draws the Widgetry board.\n".to_owned(),
        ),
        (
            "src/widgetry-core/src/b.rs".to_owned(),
            "// Widgetry may name itself\n".to_owned(),
        ),
        // Only the files beside the repository, in GeppUI, are the libraries'.
        (
            "src/geppui/src/d.rs".to_owned(),
            "// part of Widgetry\n".to_owned(),
        ),
    ];
    let found: Vec<(String, bool)> = check(&names, &files)
        .into_iter()
        .map(|v| (v.path, v.message.starts_with("line ")))
        .collect();
    assert_eq!(
        found,
        [
            ("../GeppUI/src/geppui/src/a.rs".to_owned(), true),
            ("../GeppUI/src/geppui-board/Cargo.toml".to_owned(), true),
            ("../GeppUI/src/geppui-board-view/src/c.rs".to_owned(), true),
        ]
    );
    assert!(
        check(&names, &files)[0]
            .message
            .starts_with("line 2: the library names the product (`Widgetry`)")
    );
}
