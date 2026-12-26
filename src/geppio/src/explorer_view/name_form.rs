//! The name form of the Explorer's writes: "Criar arquivo", "Criar pasta" and "Renomear arquivo".
//!
//! What is wrong with a name shows as it is typed. It is said once the typing stopped, and not
//! again while it stays the same; at once when the person submits such a name.
use geppio_core::explorer::write::{self, Mutation};
use geppio_core::explorer::{NodeId, NodeKind};
use geppui::{
    Announce, AutomationId, DialogButtonKind, Metrics, Theme, css_weight, dialog, dialog_button,
};
use gpui::{
    AnyElement, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Styled,
    Window, div, prelude::FluentBuilder,
};

use super::After;
use crate::explorer_fs::Op;
use crate::i18n::{Msg, TextArg};
use crate::said::Saying;
use crate::workbench::Workbench;

/// The name form: what it writes, where, and the focus to give back
/// when it closes (a modal dialog returns focus to the control that opened it).
pub struct NameForm {
    pub operation: Mutation,
    pub root: NodeId,
    pub node: NodeId,
    /// The folder that lists the node (a rename's folder).
    pub parent: Option<NodeId>,
    /// The node's name (a rename starts from it and may not only change its case).
    pub original: String,
    /// The root-relative path the location line shows (the root's label for the root).
    pub path: TextArg,
    /// The write is running: the form stays, inert, until it ends.
    pub submitting: bool,
    return_focus: Option<FocusHandle>,
    /// What is wrong with the name is on its way to be said, and what was said of it last.
    saying: Saying,
    said: Option<Msg>,
}

impl Workbench {
    /// `prompt`: opens the name form for the row `id` (the focused row when `None`). A
    /// rename needs a file (and an idle Explorer), a creation a folder.
    pub(crate) fn explorer_prompt(
        &mut self,
        operation: Mutation,
        id: Option<NodeId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let disabled = self.explorer_disabled();
        let session = &self.explorer.session;
        let Some(root) = session.root().cloned() else {
            return;
        };
        let id = id.or_else(|| self.explorer.tree.focused(session));
        let Some(node) = id.and_then(|id| session.node(id)) else {
            return;
        };
        let allowed = if operation.renames() {
            write::rename_reason(disabled, Some(node.kind)).is_none()
        } else {
            !disabled && node.kind == NodeKind::Directory
        };
        if !allowed || self.explorer.form.is_some() {
            return;
        }
        let form = NameForm {
            operation,
            root: root.id,
            node: node.id,
            parent: session.parent(node.id),
            original: node.name.to_string(),
            path: match session.path(node.id) {
                Some(path) if !path.is_empty() => path.into(),
                _ => root.label(),
            },
            submitting: false,
            return_focus: window.focused(cx),
            saying: Saying::Over,
            said: None,
        };
        let initial = if operation.renames() {
            form.original.clone()
        } else {
            String::new()
        };
        self.explorer
            .form_field
            .update(cx, |field, cx| field.set_text(&initial, cx));
        self.explorer.form = Some(form);
        self.pending_text_focus = Some(self.explorer.form_field.clone());
        cx.notify();
    }

    /// Whether the form's name may be submitted (`validName`).
    fn explorer_form_valid(&self, cx: &gpui::App) -> bool {
        self.explorer.form.as_ref().is_some_and(|form| {
            let name = self.explorer.form_field.read(cx).text();
            write::form_valid(form.operation, &form.original, name)
        })
    }

    /// What is wrong with the form's name now.
    fn explorer_form_wrong(&self, cx: &gpui::App) -> Option<Msg> {
        let form = self.explorer.form.as_ref()?;
        let name = self.explorer.form_field.read(cx).text();
        write::form_message(form.operation, &form.original, name)
    }

    /// The person changed the name.
    pub(super) fn explorer_form_typed(&mut self, cx: &mut Context<Self>) {
        let wrong = self.explorer_form_wrong(cx);
        if let Some(form) = self.explorer.form.as_mut() {
            // A name that was right in between is wrong anew.
            form.said = form.said.filter(|said| Some(*said) == wrong);
            form.saying = if form.said == wrong {
                Saying::Over
            } else {
                Saying::typing(cx, |this, cx| {
                    this.explorer_form_say(Announce::Status, cx);
                })
            };
        }
        cx.notify();
    }

    /// Says what is wrong with the name, if anything is.
    fn explorer_form_say(&mut self, how: Announce, cx: &mut Context<Self>) {
        let wrong = self.explorer_form_wrong(cx);
        if let (Some(form), Some(wrong)) = (self.explorer.form.as_mut(), wrong) {
            (form.saying, form.said) = (Saying::Over, Some(wrong));
            self.say(how, &wrong.into(), cx);
        }
    }

    /// Submit (button or Enter): a valid name runs the write; the form stays, inert, until
    /// the write ends.
    pub(crate) fn explorer_form_submit(&mut self, cx: &mut Context<Self>) {
        if !self.explorer_form_valid(cx) {
            return self.explorer_form_say(Announce::Alert, cx);
        }
        // Without the grant at hand (the startup read) nothing starts: never leave the form
        // stuck in its running state.
        if self.explorer_disabled() || self.explorer.held.is_none() {
            return;
        }
        let name = self.explorer.form_field.read(cx).text().to_owned();
        let bound = self.document_bound_paths();
        let Some(form) = self.explorer.form.as_mut() else {
            return;
        };
        if form.submitting {
            return;
        }
        form.submitting = true;
        let op = Op::Mutate {
            operation: form.operation,
            node: form.node,
            parent: form.parent,
            name,
            bound,
        };
        // The editors stay read-only until the write ends.
        self.document_sync_editing(cx);
        self.explorer_start(op, After::Form, cx);
    }

    /// Cancel, the close button, Escape or a press outside: the form closes unless a write
    /// is running.
    pub(crate) fn explorer_form_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.explorer.form.as_ref().is_some_and(|f| f.submitting) {
            return;
        }
        if let Some(form) = self.explorer.form.take()
            && let Some(focus) = form.return_focus
        {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// The write ended: the form closes and gives the focus back.
    pub(super) fn explorer_form_end(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.explorer.form.take() else {
            return;
        };
        if let (Some(focus), Some(window)) = (form.return_focus, self.explorer.window) {
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| window.focus(&focus, cx));
            });
        }
    }

    /// The name form (`Dialog` with `.explorer-name-form`): the title, the location, the
    /// labelled field with its initial focus, the validation line, Cancelar and the submit.
    pub(crate) fn explorer_form_dialog(
        &self,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let form = self.explorer.form.as_ref()?;
        if self.explorer.session.root().map(|root| root.id) != Some(form.root) {
            return None;
        }
        let operation = form.operation;
        let tr = crate::i18n::tr(cx);
        let field = self.explorer.form_field.read(cx);
        let name = field.text().to_owned();
        let focused = field.is_focused(window);
        let message = write::form_message(operation, &form.original, &name);
        let valid = write::form_valid(operation, &form.original, &name);
        let submitting = form.submitting;
        let location = tr.f(operation.location(), &[&tr.arg(&form.path)]);
        let view = cx.entity().downgrade();
        let dismiss = move |window: &mut Window, cx: &mut gpui::App| {
            let _ = view.update(cx, |this, cx| this.explorer_form_close(window, cx));
        };
        let ring = t.ring;
        // `.explorer-name-form`: a grid with `gap: .7rem`; the label is a grid with
        // `gap: .3rem`. Its text, the label and the field are regular weight.
        let body = div()
            .id("explorer-name-form")
            .flex()
            .flex_col()
            .gap(m.px(11.2))
            .text_size(m.px(13.0))
            .line_height(m.px(18.0))
            .font_weight(css_weight(400.0))
            .child(
                div()
                    .whitespace_normal()
                    .child(geppui::wrapped_text(location)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(m.px(4.8))
                    .child(tr.t(operation.field()))
                    .child(
                        // A borderless input: the focus ring is a 2px outline,
                        // 2px outside the field.
                        div()
                            .relative()
                            .h(m.px(18.0))
                            .when(focused, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .top(m.px(-4.0))
                                        .left(m.px(-4.0))
                                        .right(m.px(-4.0))
                                        .bottom(m.px(-4.0))
                                        .border(m.px(2.0))
                                        .border_color(ring),
                                )
                            })
                            .child(self.explorer.form_field.clone()),
                    ),
            )
            .when_some(message, |el, message| {
                let words = div().automation_id("explorer-name-status");
                el.child(Announce::Quiet.show(words.whitespace_normal(), tr.t(message)))
            });
        // The footer is the form's last grid item: its 22px margin adds to the 11.2px gap.
        let footer = div()
            .mt(m.px(22.0 + 11.2))
            .flex()
            .justify_end()
            .items_center()
            .gap(m.px(9.0))
            .child(
                dialog_button(
                    "explorer-name-cancel",
                    tr.t(Msg::CommonCancel),
                    DialogButtonKind::Secondary,
                )
                .disabled(submitting)
                .on_click(cx.listener(|this, _, window, cx| this.explorer_form_close(window, cx))),
            )
            .child(
                dialog_button(
                    "explorer-name-submit",
                    tr.t(operation.submit()),
                    DialogButtonKind::Primary,
                )
                .disabled(self.explorer_disabled() || !valid)
                .on_click(cx.listener(|this, _, _, cx| this.explorer_form_submit(cx))),
            );
        let focus = gpui::Focusable::focus_handle(self.explorer.form_field.read(cx), cx);
        Some(
            dialog("explorer-name-dialog", tr.t(operation.title()))
                .initial_focus(&focus)
                .on_dismiss(dismiss)
                .child(body)
                .child(footer)
                .into_any_element(),
        )
    }
}
