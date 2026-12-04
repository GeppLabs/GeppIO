//! Automation ids: well-formed names, and the per-window record of what each frame drew.
use gpui::{
    Context, IntoElement, ParentElement, Render, Role, Styled, TestAppContext, Toggled, Window,
    div, prelude::FluentBuilder, px,
};

use super::{Accessible, AutomationId, id_part, role_name, well_formed};
use crate::testing::ViewTest;

#[test]
fn ids_are_lowercase_words_joined_by_single_hyphens() {
    for good in [
        "edit-undo",
        "rail-home",
        "catalog-tile-clock-2",
        "x",
        "a1-b2",
    ] {
        assert!(well_formed(good), "{good}");
    }
    for bad in [
        "",
        "Edit-undo",
        "edit_undo",
        "edit--undo",
        "-edit",
        "edit-",
        "edit::close",
        "édit",
        "edit undo",
        "bars.rail.home",
    ] {
        assert!(!well_formed(bad), "{bad}");
    }
}

#[test]
fn model_ids_become_well_formed_id_parts() {
    for (raw, part) in [
        ("host:notes:view:main", "host-notes-view-main"),
        (
            "plugin:geppio.essentials:Clock_2",
            "plugin-geppio-essentials-clock-2",
        ),
        ("::a--b::", "a-b"),
        ("Organização", "organiza-o"),
        ("", "x"),
        (":::", "x"),
    ] {
        assert_eq!(id_part(raw), part, "{raw}");
        assert!(well_formed(&id_part(raw)), "{raw}");
    }
}

#[test]
fn roles_read_as_kebab_case_names() {
    assert_eq!(role_name(Role::Button), "button");
    assert_eq!(role_name(Role::CheckBox), "check-box");
    assert_eq!(role_name(Role::ListBoxOption), "list-box-option");
}

struct Panel {
    shown: bool,
    on: bool,
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .p(px(10.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .automation_id("panel-toggle")
                    .accessible_role(Role::Switch)
                    .accessible_name("Sync")
                    .accessible_toggled(if self.on {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .when(!self.on, |el| el.accessible_disabled())
                    .w(px(80.0))
                    .h(px(20.0)),
            )
            .when(self.shown, |el| {
                el.child(div().automation_id("panel-extra").w(px(40.0)).h(px(10.0)))
            })
    }
}

#[gpui::test]
fn each_frame_records_the_ids_it_drew_with_their_bounds_and_description(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (200.0, 100.0), |_, _| Panel {
        shown: true,
        on: false,
    });
    let shown = view.elements();
    let ids: Vec<&str> = shown.iter().map(|e| e.id.as_ref()).collect();
    assert_eq!(ids, ["panel-toggle", "panel-extra"]);
    let toggle = &shown[0];
    assert_eq!(toggle.bounds, view.bounds("panel-toggle"));
    assert_eq!(toggle.bounds.size.width, px(80.0));
    assert_eq!(toggle.role, Some(Role::Switch));
    assert_eq!(toggle.name.as_ref().map(|n| n.as_ref()), Some("Sync"));
    assert_eq!(toggle.states, ["off", "disabled"]);
    // A state the element stops setting and an element the next frame does not draw are
    // both forgotten.
    view.update(|panel, _, cx| {
        panel.shown = false;
        panel.on = true;
        cx.notify();
    });
    let shown = view.elements();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].states, ["on"]);
}

struct Twins;

impl Render for Twins {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(div().automation_id("twin").h(px(10.0)))
            .child(div().automation_id("twin").h(px(10.0)))
    }
}

#[gpui::test]
fn a_duplicate_id_is_listed_twice(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (100.0, 100.0), |_, _| Twins);
    let twins = view.elements().iter().filter(|e| e.id == "twin").count();
    assert_eq!(twins, 2);
}

struct Probed;

impl Render for Probed {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().flex_col().child(
            div()
                .automation_id("outer")
                .p(px(6.0))
                .flex()
                .gap(px(3.0))
                .child(div().automation_id("first").w(px(20.0)).h(px(8.0)))
                .child(div().automation_id("second").w(px(30.0)).h(px(8.0))),
        )
    }
}

#[gpui::test]
fn the_bounds_probe_is_out_of_the_flow(cx: &mut TestAppContext) {
    // The probes take no space and no gap: the padded row is as tall as its children and
    // its children sit where the padding and the gap put them.
    let mut view = ViewTest::open(cx, (200.0, 100.0), |_, _| Probed);
    let outer = view.bounds("outer");
    let first = view.bounds("first");
    let second = view.bounds("second");
    assert_eq!(outer.size.height, px(20.0));
    assert_eq!(first.origin, outer.origin + gpui::point(px(6.0), px(6.0)));
    assert_eq!(second.origin.x, first.origin.x + px(23.0));
}
