use super::super::layers::*;
use super::messages;

const RULE: &str = "draws outside the order of the window's layers; use \
                    `geppui::layers::layer` (docs/architecture/crates.md)";

#[test]
fn a_paint_priority_outside_the_layer_stack_fails() {
    let source = "fn f() {\n    gpui::deferred(cover).with_priority(5);\n    \
                  window.defer_draw(label, at, 0, None);\n}\n";
    for path in [
        "src/geppio/src/bars.rs",
        "src/geppio/src/testkit/tests_layers.rs",
        "src/geppio-plugin-ui/src/area.rs",
        "../GeppUI/src/geppui/src/popover.rs",
        "../GeppUI/src/geppui/src/layers.rs",
        "../GeppUI/src/geppui-board-view/src/lib.rs",
    ] {
        assert_eq!(
            messages(&check_paint_priorities(path, source)),
            [
                format!("{path}: line 2: `deferred` {RULE}"),
                format!("{path}: line 2: `with_priority` {RULE}"),
                format!("{path}: line 3: `defer_draw` {RULE}"),
            ]
        );
    }
}

#[test]
fn the_layer_stack_may_set_paint_priorities() {
    let source = "fn later() { window.defer_draw(turn, offset, priority, None); }\n";
    for path in [
        "../GeppUI/src/geppui/src/layers/element.rs",
        "../GeppUI/src/geppui/src/layers/stack/tests.rs",
    ] {
        assert!(check_paint_priorities(path, source).is_empty(), "{path}");
    }
}

#[test]
fn a_comment_may_say_deferred() {
    let source = "/// A deferred switch, with_priority and defer_draw.\nlet s = \"deferred\";\n\
                  let is_deferred = deferred_page();\n";
    assert!(check_paint_priorities("src/geppio/src/app_host.rs", source).is_empty());
}
