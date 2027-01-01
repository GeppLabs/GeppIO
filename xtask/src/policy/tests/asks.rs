use super::super::asks::*;
use super::messages;

const VIEW: &str = "src/geppio/src/plugins_ui.rs";

fn refused(line: usize) -> String {
    format!(
        "{VIEW}: line {line}: a question that allows something is asked by \
         `src/geppio-app-core/src/protected.rs` alone, in GeppIO's own words; give it a function \
         there (docs/architecture/plugins.md)"
    )
}

#[test]
fn a_question_is_drawn_by_its_one_module() {
    let source =
        "use gpui::Window;\n\nfn f() {\n    geppui::question(\"id\", \"?\", no, yes);\n}\n";
    assert_eq!(messages(&check_questions(VIEW, source)), [refused(4)]);
    for path in [
        "src/geppio-app-core/src/protected.rs",
        "src/geppio-app-core/src/protected/tests.rs",
        "../GeppUI/examples/geppui-consumer/src/sharing.rs",
    ] {
        assert!(check_questions(path, source).is_empty(), "{path}");
    }
    assert_eq!(
        check_questions("src/geppio-app-core/src/protected_too.rs", source).len(),
        1
    );
}

#[test]
fn every_way_to_take_it_from_the_library_is_found() {
    for source in [
        "use geppui::question;",
        "use geppui::question::{Question, answer};",
        "pub use geppui::Question as Asks;",
        "use geppui::{\n    Metrics, answer,\n    question as asks,\n};",
        "use geppui::{layers::{Band, layer}, question};",
        "use geppui::*;",
        "use geppui::{self, *};",
        "use geppui as library;",
        "use geppui::{self as library, Metrics};",
        "use geppui::r#question::answer;",
        "use geppui::{Metrics, r#question as asks};",
        // A raw name is refused whatever it is.
        "use geppui::r#other::draw;",
        "macro_rules! asks { ($name:ident) => { geppui::$name(1) }; }",
        "macro_rules! takes { ($($name:ident),*) => { use geppui::{$($name),*}; }; }",
    ] {
        assert_eq!(
            messages(&check_questions(VIEW, source)),
            [refused(1)],
            "{source}"
        );
    }
}

#[test]
fn the_rest_of_the_library_and_other_questions_pass() {
    for source in [
        "use geppui::{Metrics, button, editor::*};\nlet question = tr.text(&asks);\n",
        "use geppui::layers::{self, layer};\nlet asks = question(1);\n",
        "// geppui::question draws it\nlet s = \"geppui::question\";\n",
        "let id = geppui::own_order(name); let question = id;\n",
        "use geppio_app_core::protected; use other::{question};\n",
    ] {
        assert!(check_questions(VIEW, source).is_empty(), "{source}");
    }
}
