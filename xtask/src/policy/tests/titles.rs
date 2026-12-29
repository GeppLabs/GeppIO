use super::super::titles::*;
use super::messages;

#[test]
fn only_the_three_places_read_a_title_without_whose_it_is() {
    let source = "fn f(own: &Surface) {\n    // bare_title\n    label(own.bare_title());\n    \
                  let title = Surface::bare_title;\n}\n";
    for path in [
        "src/geppio/src/widgets.rs",
        "src/geppio/src/whose_else.rs",
        "src/geppio/src/testkit/tests_whose.rs",
    ] {
        let refused = |line: usize| {
            format!(
                "{path}: line {line}: `bare_title` leaves out whose the widget is; use \
                 `Surface::called` or `Surface::title`: only `src/geppio/src/whose.rs` reads the \
                 title alone (docs/architecture/plugins.md)"
            )
        };
        let found = messages(&check_titles(path, source));
        assert_eq!(found, [refused(3), refused(4)]);
    }
    for path in [
        "src/geppio-app-core/src/surfaces.rs",
        "src/geppio-app-core/src/surfaces/tests.rs",
        "src/geppio/src/whose.rs",
    ] {
        assert!(check_titles(path, source).is_empty(), "{path}");
    }
    let other = "let title = own.title(); let bare_titles = \"bare_title\";\n";
    assert!(check_titles("src/geppio/src/widgets.rs", other).is_empty());
}
