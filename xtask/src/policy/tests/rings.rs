use super::super::rings::*;
use super::messages;

const BY_HAND: &str = "`focus_visible` with a shadow draws a focus ring by hand; use \
                       `geppui::Ring` (docs/architecture/crates.md)";
const CHIP: &str = "src/geppio/src/chip.rs";

fn unknown(line: usize, width: &str) -> String {
    format!(
        "line {line}: `spread_radius({width})` is no shadow that the check knows; a focus ring is \
         `geppui::Ring` (docs/architecture/crates.md)"
    )
}

#[test]
fn a_shadow_that_stands_for_a_focus_ring_fails() {
    let source = "fn chip() {\n    div()\n        .focus_visible(move |s| {\n            \
                  s.shadow(vec![BoxShadow::new(px(0.0), px(0.0), ring)\n                \
                  .spread_radius(px(2.0))])\n        })\n}\n";
    for path in [
        CHIP,
        "src/geppio-app-core/src/ui.rs",
        "src/geppio/src/testkit/rings.rs",
    ] {
        assert_eq!(
            messages(&check_focus_rings(path, source)),
            [
                format!("{path}: {}", unknown(5, "px(2.0)")),
                format!("{path}: line 3: {BY_HAND}"),
            ]
        );
    }
}

#[test]
fn a_ring_by_another_shadow_or_on_what_is_focused_fails() {
    let source = "div().focus_visible(|s| s.shadow(vec![m.shadow(wide)]))\n";
    assert_eq!(
        messages(&check_focus_rings(CHIP, source)),
        [format!("{CHIP}: line 1: {BY_HAND}")]
    );
    let source = "el.when(focused, |el| el.shadow(vec![line.spread_radius(px(2.0))]))\n";
    assert_eq!(
        messages(&check_focus_rings(CHIP, source)),
        [format!("{CHIP}: {}", unknown(1, "px(2.0)"))]
    );
}

#[test]
fn another_look_for_the_keyboard_and_a_plain_shadow_are_fine() {
    let source = "div().focus_visible(|s| s.bg(accent)).shadow(vec![m.shadow(under)])\n";
    assert!(check_focus_rings(CHIP, source).is_empty());
}

#[test]
fn a_shadow_of_the_library_with_a_spread_fails() {
    let source = "let ring = Shadow {\n    blur: 0.0,\n    spread: 2.0,\n    color: t.ring,\n};\n";
    let wide = "`spread: 2.0` makes a shadow of another width; a focus ring is `geppui::Ring` \
                (docs/architecture/crates.md)";
    assert_eq!(
        messages(&check_focus_rings(CHIP, source)),
        [format!("{CHIP}: line 3: {wide}")]
    );
    let source = "let ring = Shadow { spread: width, ..under };\n";
    let wide = wide.replace("2.0", "width");
    assert_eq!(
        messages(&check_focus_rings(CHIP, source)),
        [format!("{CHIP}: line 1: {wide}")]
    );
}

#[test]
fn a_shadow_of_the_library_without_a_spread_is_fine() {
    let source = "let under = Shadow { y: 4.0, blur: 16.0, spread: 0.0, color };\n\
                  let spread = pulse.filter(chosen);\nel.when_some(spread, |el, spread| el)\n";
    assert!(check_focus_rings(CHIP, source).is_empty());
}

#[test]
fn a_known_shadow_is_fine_in_its_file_and_once() {
    let path = "src/geppio/src/widgets.rs";
    let one = "el.shadow(vec![line.spread_radius(refused)])\n";
    assert!(check_focus_rings(path, one).is_empty());
    assert_eq!(
        messages(&check_focus_rings(path, &one.repeat(2))),
        [format!("{path}: {}", unknown(2, "refused"))]
    );
    assert_eq!(
        messages(&check_focus_rings(CHIP, one)),
        [format!("{CHIP}: {}", unknown(1, "refused"))]
    );
}

#[test]
fn another_shadow_in_the_place_of_a_known_one_fails() {
    let path = "src/geppio/src/widgets.rs";
    let gone =
        "no `spread_radius(refused)`: the line around a widget that cannot stay where it was put";
    assert_eq!(
        messages(&check_focus_rings(path, "fn frame() {}\n")),
        [format!("{path}: line 1: {gone}")]
    );
    let ring = "el.when(focused, |el| el.shadow(vec![line.spread_radius(px(1.0))]))\n";
    assert_eq!(
        messages(&check_focus_rings(path, ring)),
        [
            format!("{path}: {}", unknown(1, "px(1.0)")),
            format!("{path}: line 1: {gone}"),
        ]
    );
}

#[test]
fn comments_and_the_library_may_say_it() {
    let said = "/// No focus_visible(shadow) and no spread_radius.\nlet s = \"spread_radius\";\n";
    assert!(check_focus_rings(CHIP, said).is_empty());
    let ring = "let line = BoxShadow::new(x, y, color).spread_radius(width);\n";
    assert!(check_focus_rings("../GeppUI/src/geppui/src/ring.rs", ring).is_empty());
}
