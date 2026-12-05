//! Keys as data: the defaults install, a rebound key sends its action, a component's keys
//! act only inside it, and the code editor's keys reach its commands.
use gpui::{
    AppContext, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Render,
    SharedString, Styled, TestAppContext, Window, div, px,
};

use super::*;
use crate::testing::ViewTest;
use crate::{CodeEditor, TextField, button, select};

#[gpui::test]
fn the_defaults_install_and_rebinding_keeps_the_contexts(cx: &mut TestAppContext) {
    let defaults = Keymap::defaults();
    assert_eq!(cx.update(|cx| defaults.install(cx)), Ok(()));
    let mut keymap = defaults.clone();
    let replaced = keymap.rebind(&text_field::SelectAll, "ctrl-q");
    assert_eq!(replaced, 2, "ctrl-a and ctrl-shift-a");
    let select_all: Vec<_> = keymap
        .bindings()
        .iter()
        .filter(|b| b.action().partial_eq(&text_field::SelectAll))
        .map(|b| (b.keystrokes().to_owned(), b.context().map(str::to_owned)))
        .collect();
    assert_eq!(
        select_all,
        [("ctrl-q".to_owned(), Some(text_field::CONTEXT.to_owned()))]
    );
    assert_eq!(keymap.unbind("ctrl-q", Some(text_field::CONTEXT)), 1);
    let mut broken = Keymap::new();
    broken.bind("a-b", text_field::SelectAll, None);
    assert_eq!(
        cx.update(|cx| broken.install(cx)),
        Err(KeymapError::Keystrokes {
            keystrokes: "a-b".into()
        })
    );
}

struct Field {
    field: Entity<TextField>,
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(200.0)).child(self.field.clone())
    }
}

fn field_text(view: &ViewTest<Field>) -> String {
    view.read(|v, cx| v.field.read(cx).text().to_owned())
}

#[gpui::test]
fn a_rebound_key_sends_the_action_and_the_old_key_no_longer_does(cx: &mut TestAppContext) {
    let mut keymap = Keymap::defaults();
    keymap.rebind(&text_field::SelectAll, "ctrl-q");
    let mut view = ViewTest::open_with_keymap(cx, &keymap, (320.0, 100.0), |_, cx| Field {
        field: cx.new(|cx| TextField::new("name", cx)),
    });
    view.click("name");
    view.type_text("abc");
    view.press("ctrl-a");
    view.type_text("x");
    assert_eq!(field_text(&view), "abcx", "Ctrl+A no longer selects all");
    view.press("ctrl-q");
    view.type_text("y");
    assert_eq!(field_text(&view), "y", "Ctrl+Q selects all");
}

struct Form {
    mode: SharedString,
    outside: FocusHandle,
    choice: FocusHandle,
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let options = ["a", "b", "c"]
            .map(|v| (SharedString::from(v), SharedString::from(v.to_uppercase())))
            .to_vec();
        div()
            .size_full()
            .child(button("outside").label("Outside").focus(&self.outside))
            .child(
                select("mode", options, self.mode.clone())
                    .focus(&self.choice)
                    .on_change(cx.listener(|form, value: &SharedString, _, cx| {
                        form.mode = value.clone();
                        cx.notify();
                    })),
            )
    }
}

#[gpui::test]
fn a_component_key_does_not_act_outside_its_component(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |_, cx| Form {
        mode: "a".into(),
        outside: cx.focus_handle(),
        choice: cx.focus_handle(),
    });
    view.update(|form, window, cx| window.focus(&form.outside, cx));
    view.press("down");
    assert_eq!(
        view.read(|form, _| form.mode.clone()),
        "a",
        "Down outside the select"
    );
    view.update(|form, window, cx| window.focus(&form.choice, cx));
    view.press("down");
    assert_eq!(
        view.read(|form, _| form.mode.clone()),
        "b",
        "Down on the select"
    );
}

struct Editor {
    editor: Entity<CodeEditor>,
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(600.0)).h(px(300.0)).child(self.editor.clone())
    }
}

fn editor(cx: &mut TestAppContext, text: &str) -> ViewTest<Editor> {
    let text = text.to_owned();
    let mut view = ViewTest::open(cx, (640.0, 320.0), move |_, cx| Editor {
        editor: cx.new(|cx| {
            let mut editor = CodeEditor::new("notes", cx);
            editor.set_text(&text, cx);
            editor
        }),
    });
    view.update(|v, window, cx| window.focus(&v.editor.focus_handle(cx), cx));
    view
}

fn read<R>(view: &ViewTest<Editor>, f: impl FnOnce(&CodeEditor) -> R) -> R {
    view.read(|v, cx| f(v.editor.read(cx)))
}

#[gpui::test]
fn the_editor_keys_reach_its_commands(cx: &mut TestAppContext) {
    let mut view = editor(cx, "one\ntwo");
    view.press("shift-down");
    assert!(
        !read(&view, |e| e.selection().is_empty()),
        "Shift+Down selects"
    );
    view.press("escape");
    assert!(
        read(&view, |e| e.selection().is_empty()),
        "Escape collapses"
    );
    // A chord's second key that is not one of its keys ends it and is swallowed.
    view.press("ctrl-k x");
    assert_eq!(read(&view, |e| e.text().to_owned()), "one\ntwo");
    view.press("x");
    assert_eq!(read(&view, |e| e.text().len()), "one\ntwo".len() + 1);
}

#[gpui::test]
fn a_read_only_editor_refuses_enter_with_its_notice(cx: &mut TestAppContext) {
    let mut view = editor(cx, "one");
    view.update(|v, _, cx| v.editor.update(cx, |e, cx| e.set_read_only(true, cx)));
    view.press("enter");
    assert_eq!(read(&view, |e| e.text().to_owned()), "one");
    assert!(read(&view, CodeEditor::is_read_only_message_shown));
}

#[gpui::test]
fn enter_in_the_find_input_finds_instead_of_submitting(cx: &mut TestAppContext) {
    let mut view = editor(cx, "one two two");
    view.press("ctrl-f");
    assert!(read(&view, CodeEditor::is_find_open));
    view.type_text("two");
    view.press("enter");
    let at = read(&view, |e| e.selection());
    assert_eq!((at.anchor.min(at.head), at.anchor.max(at.head)), (8, 11));
    view.press("escape");
    assert!(
        !read(&view, CodeEditor::is_find_open),
        "Escape closes the widget"
    );
}
