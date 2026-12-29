//! What a person does in an area, and what the plugin is told of it.

use std::time::Duration;

use geppio_plugin_api::protocol::UiHappened;
use geppio_plugin_api::view::kind::Kind;
use geppui::testing::ViewTest;
use gpui::{InputEvent, Modifiers, MouseButton, MouseUpEvent, Role, TestAppContext, point, px};

use super::places::rect;
use super::{
    Host, chose, happened, heard, name, open, pressed, resize, show, show_by, shown, turned,
};
use crate::act::Seen;
use crate::prepared::Run;
use crate::testkit::{
    RUN, button, column, field, list, prepared_by, row, scroll, segmented, switch, text,
};

#[gpui::test]
fn a_button_tells_what_was_pressed(cx: &mut TestAppContext) {
    let view = column(
        "",
        &[
            &button("go", ""),
            &button("icon", r#""icon":"add","iconOnly":true"#),
            &button("off", r#""disabled":true"#),
        ],
    );
    let mut host = open(cx, &view);
    host.click("area-go");
    host.click("area-icon");
    assert_eq!(heard(&mut host), [pressed("go"), pressed("icon")]);
    host.click("area-off");
    assert_eq!(heard(&mut host), []);
    assert_eq!(shown(&mut host, "area-off").states, ["disabled"]);
}

/// The keyboard goes through the area in the order of the tree, past what does nothing now.
#[gpui::test]
fn tab_follows_the_tree(cx: &mut TestAppContext) {
    let view = column(
        "",
        &[
            &row(
                "",
                &[&button("one", ""), &button("off", r#""disabled":true"#)],
            ),
            &button("two", ""),
        ],
    );
    let mut host = open(cx, &view);
    host.update(|_, window, cx| window.focus_next(cx));
    host.press("enter");
    host.update(|_, window, cx| window.focus_next(cx));
    host.press("space");
    assert_eq!(heard(&mut host), [pressed("one"), pressed("two")]);
}

/// What a person acts on is never without a name: one with nothing to see in it is announced by
/// what it is.
#[gpui::test]
fn a_control_without_a_name_to_see_is_named_by_its_kind(cx: &mut TestAppContext) {
    let unnamed = |kind: &str, label: &str, more: &str| {
        format!(r#"{{"kind":"{kind}","key":"{kind}","label":{label}{more}}}"#)
    };
    const BLANK: &str = r#"{"data":" "}"#;
    let options = r#","options":[]"#;
    let row = r#","children":[{"kind":"listItem","key":"r","name":{"data":" "},"children":[]}]"#;
    let tab = r#","value":"t","children":[{"kind":"tab","key":"t","label":{"data":" "}}]"#;
    let mut host = open(
        cx,
        &column(
            "",
            &[
                &unnamed("button", BLANK, ""),
                &unnamed("textField", r#"{"bind":"status.none"}"#, ""),
                &unnamed("toggle", BLANK, r#","value":true"#),
                &unnamed("checkbox", BLANK, r#","value":true"#),
                &unnamed("select", BLANK, options),
                &unnamed("segmented", BLANK, options),
                &unnamed("list", BLANK, row),
                &unnamed("tabs", BLANK, tab),
                &scroll("s", &[&text("t", "x", "")]),
                &button("named", ""),
            ],
        ),
    );
    // A list draws the rows that are in view.
    resize(&mut host, 200.0, 400.0);
    let named = [
        ("area-button", "a button"),
        ("area-textfield", "a textField"),
        ("area-toggle", "a toggle"),
        ("area-checkbox", "a checkbox"),
        ("area-select", "a select"),
        ("area-segmented", "a segmented"),
        ("area-list", "a list"),
        ("area-list-row-1", "a listItem"),
        ("area-tabs", "a tabs"),
        ("area-tabs-tab-1", "a tab"),
        ("area-s", "a scroll"),
        ("area-named", "Go"),
    ];
    for (id, said) in named {
        assert_eq!(name(&mut host, id).as_deref(), Some(said), "{id}");
    }
}

/// A press on the control or on its label turns it, and so does a key; what it says then is what
/// the person did, before the plugin answers anything.
#[gpui::test]
fn a_switch_turns_at_once(cx: &mut TestAppContext) {
    for (kind, role) in [("toggle", Role::Switch), ("checkbox", Role::CheckBox)] {
        let view = column(
            "",
            &[
                &switch(kind, "on", ""),
                &switch(kind, "off", r#""disabled":true"#),
            ],
        );
        let mut host = open(cx, &view);
        let own = shown(&mut host, "area-on");
        assert_eq!((own.role, &own.states[..]), (Some(role), &["off"][..]));
        host.click("area-on-label");
        assert_eq!(heard(&mut host), [turned("on", true)]);
        assert_eq!(shown(&mut host, "area-on").states, ["on"]);
        // The label gave the focus to its control.
        host.press("space");
        assert_eq!(heard(&mut host), [turned("on", false)]);
        host.click("area-on");
        assert_eq!(heard(&mut host), [turned("on", true)]);
        host.click("area-off");
        host.click("area-off-label");
        assert_eq!(heard(&mut host), []);
        assert_eq!(shown(&mut host, "area-off").states, ["off", "disabled"]);
    }
}

/// A tooltip leaves the area, so it says whose it is: that line is the widest of the two here.
#[gpui::test]
fn a_tooltip_names_the_plugin(cx: &mut TestAppContext) {
    let view = column(
        "",
        &[
            &button("icon", r#""icon":"add","iconOnly":true"#),
            &segmented("side", &["a"], ""),
        ],
    );
    let widths = ["area-icon", "area-side-a"].map(|id| {
        let mut host = open(cx, &view);
        host.hover(id);
        host.advance(Duration::from_millis(500));
        // The library gives this id to one with a line above its text.
        host.bounds(&format!("{id}-tooltip")).size.width
    });
    assert_eq!(widths[0], widths[1]);
}

/// A tooltip is one line, so the name of a button that shows only its icon is cut before the
/// library has it, like an option's.
#[gpui::test]
fn a_long_name_is_cut_for_its_tooltip(cx: &mut TestAppContext) {
    let long = "x".repeat(4_000);
    let mut host = open(
        cx,
        &format!(
            r#"{{"kind":"button","key":"k","label":{{"data":"{long}"}},"icon":"add","iconOnly":true}}"#
        ),
    );
    let said = name(&mut host, "area-k").unwrap();
    assert_eq!(said.chars().count(), 256);
}

/// Each act has a number of its own, and one that changes nothing takes none: the numbers say what
/// a plugin that starts hears of.
#[gpui::test]
fn each_act_has_its_number(cx: &mut TestAppContext) {
    let view = column(
        "",
        &[
            &button("go", ""),
            &switch("toggle", "on", ""),
            &segmented("side", &["a", "b"], r#""value":"a""#),
        ],
    );
    let mut host = open(cx, &view);
    for id in ["area-go", "area-on", "area-side-a", "area-side-b"] {
        host.click(id);
    }
    let told = happened(&mut host);
    let what: Vec<UiHappened> = told.iter().map(|own| own.what.clone()).collect();
    assert_eq!(
        what,
        [pressed("go"), turned("on", true), chose("side", "b")]
    );
    let acts: Vec<u64> = told.iter().map(|own| own.act).collect();
    assert_eq!(acts, [1, 2, 3], "`a` was chosen already");
}

/// A button half past the area's edge: the half that shows takes a press, the other is not there.
#[gpui::test]
fn a_surface_never_goes_outside_its_bounds(cx: &mut TestAppContext) {
    let mut host = open(cx, &column(r#""padding":86"#, &[&button("go", "")]));
    let own = host.bounds("area-go");
    assert_eq!((own.top(), own.bottom()), (px(89.0), px(117.0)));
    for (y, told) in [(105.0, 1), (107.0, 0)] {
        let at = point(own.center().x, px(y));
        host.cx().simulate_click(at, Modifiers::none());
        host.settle();
        assert_eq!(heard(&mut host).len(), told, "at {y}");
    }
    // The same at its side.
    let icon = button("go", r#""icon":"add","iconOnly":true"#);
    let mut host = open(cx, &row(r#""gap":190"#, &[&column("", &[]), &icon]));
    let own = host.bounds("area-go");
    assert_eq!((own.left(), own.right()), (px(193.0), px(221.0)));
    for (x, told) in [(205.0, 1), (207.0, 0)] {
        let at = point(px(x), own.center().y);
        host.cx().simulate_click(at, Modifiers::none());
        host.settle();
        assert_eq!(heard(&mut host).len(), told, "at {x}");
    }
}

/// How far a scroll went goes on in the next tree, wherever it is there; one that a tree leaves
/// out starts again.
#[gpui::test]
fn a_scroll_keeps_its_place(cx: &mut TestAppContext) {
    let lines: Vec<String> = (0..20).map(|n| text(&format!("n{n}"), "x", "")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let own = scroll("s", &lines);
    let mut host = open(cx, &own);
    let top = |host: &mut ViewTest<Host>| rect(host, "area-n0").1;
    assert_eq!(top(&mut host), 0.0);
    let own_scroll = |host: &mut ViewTest<Host>| {
        host.update(|host, _, cx| {
            host.surface.area.update(cx, |area, cx| {
                let shown = area.shown.clone().expect("it shows a tree");
                let same = shown.root().same().expect("a scroll is known");
                let scroll = area.kept.scroll(same);
                scroll.handle().set_offset(point(px(0.0), px(-50.0)));
                cx.notify();
            });
        });
    };
    own_scroll(&mut host);
    assert_eq!(top(&mut host), -50.0);
    show(&mut host, &column("", &[&text("head", "x", ""), &own]));
    assert_eq!(top(&mut host), -32.0, "one line lower, as the scroll is");
    show(&mut host, &text("head", "x", ""));
    show(&mut host, &own);
    assert_eq!(top(&mut host), 0.0);
}

/// What the person did says what they saw: a tree that came since may say something else under the
/// same key, and the application is to know.
#[gpui::test]
fn an_act_says_what_was_on_screen(cx: &mut TestAppContext) {
    let view = |revision: u64| {
        let more = format!(r#""revision":{revision}"#);
        column(
            "",
            &[
                &button("go", ""),
                &switch("toggle", "on", &more),
                &field("f", &more),
                &list("rows", &[("r", "", &[])], &more),
            ],
        )
    };
    let run = |number: u64| Run {
        number,
        hears_from: 0,
    };
    let mut host = open(cx, &text("t", "x", ""));
    resize(&mut host, 200.0, 200.0);
    show_by(&mut host, &view(3), run(7));
    let seen = |kind: Kind, revision: Option<u64>, run: u64| Seen {
        kind,
        revision,
        run,
    };
    let all = |host: &mut ViewTest<Host>| {
        let all = happened(host).into_iter();
        all.map(|own| own.seen).collect::<Vec<_>>()
    };
    for id in ["area-go", "area-on", "area-f"] {
        host.click(id);
    }
    host.type_text("a");
    host.click("area-rows-row-1");
    host.press("enter");
    let expected = [
        seen(Kind::Button, None, 7),
        seen(Kind::Toggle, Some(3), 7),
        seen(Kind::TextField, Some(3), 7),
        seen(Kind::List, Some(3), 7),
        seen(Kind::ListItem, Some(3), 7),
    ];
    assert_eq!(all(&mut host), expected);
    // A field is told of by what lives on from one tree to the next: it goes by its last draw.
    show_by(&mut host, &view(4), run(8));
    host.click("area-f");
    host.type_text("b");
    assert_eq!(all(&mut host), [seen(Kind::TextField, Some(4), 8)]);
}

/// Another tree that came and was not drawn yet changes nothing of what the person saw.
#[gpui::test]
fn an_act_before_the_next_draw_is_on_the_tree_that_was_drawn(cx: &mut TestAppContext) {
    let mut host = open(cx, &switch("toggle", "on", r#""revision":1"#));
    let at = host.bounds("area-on").center();
    let next = prepared_by(
        &switch("toggle", "on", r#""revision":2"#),
        Run {
            number: 2,
            hears_from: 0,
        },
    );
    host.cx().simulate_mouse_move(at, None, Modifiers::none());
    host.cx()
        .simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    host.cx().update(|window, cx| {
        let host = window
            .root::<Host>()
            .flatten()
            .expect("it is the test's window");
        let surface = host.read(cx).surface.clone();
        surface.show(Some(next), cx);
        let up = MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
        };
        window.dispatch_event(up.to_platform_input(), cx);
    });
    host.settle();
    let told = happened(&mut host);
    let seen: Vec<_> = told
        .iter()
        .map(|own| (own.seen.revision, own.seen.run))
        .collect();
    assert_eq!(seen, [(Some(1), RUN.number)]);
}
