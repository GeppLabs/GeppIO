//! The changes a Git panel lists ([`super`]): the groups with their rows. It goes over the
//! listed rows alone, however many changes there are: the groups, their numbers and what each
//! lists come with the snapshot.
use geppio_core::git::labels::{self, Group, Layer};
use geppio_core::git::{GitChange, GitSnapshot};
use geppui::{Accessible, Metrics, titled};
use gpui::{
    Context, Div, InteractiveElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder,
};

use super::{Surface, file_label::file_label, plain_control};
use crate::git_text;
use crate::i18n::{joined, own_path};
use crate::workbench::Workbench;

/// The part of an id that names a layer.
fn layer_key(layer: Layer) -> &'static str {
    match layer {
        Layer::Index => "index",
        Layer::Working => "working",
    }
}

impl Workbench {
    /// The groups of `snapshot` that have a change, or the words for a project without one.
    pub(super) fn git_changes(
        &self,
        surface: Surface,
        snapshot: &GitSnapshot,
        live: bool,
        m: Metrics,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        // The whole project's answer, owed or on its way, will replace these rows. While some
        // files alone are asked about they keep their look, and a click does nothing.
        let git = &self.git;
        let waits = git.occupied() || git.owed.owes_everything();
        let disabled = waits || !live;
        let mut list = div().flex().flex_col();
        if snapshot.status().changes.is_empty() {
            list = list.child(div().child(crate::i18n::tr(cx).t(labels::CLEAN)));
        }
        for (group, rows) in snapshot.groups() {
            let mut shown = Self::git_heading(surface, group, m, cx);
            let place = (surface, group.layer);
            for change in rows {
                let flags = (disabled, waits);
                shown = shown.child(self.git_row(place, change, flags, m, window, cx));
            }
            list = list.child(shown);
        }
        list
    }

    /// One `.git-group`, without its rows: the heading, with all the changes it counts.
    fn git_heading(surface: Surface, group: &Group, m: Metrics, cx: &Context<Self>) -> Div {
        let id = format!(
            "git-{}-group-{}-{}",
            surface.key(),
            layer_key(group.layer),
            git_text::group_key(group.title)
        );
        div().flex().flex_col().child(
            div()
                .id(SharedString::from(id))
                .mt(m.px(10.0))
                .mb(m.px(4.0))
                .accessible_role(gpui::Role::Heading)
                .child(git_text::group_heading(crate::i18n::tr(cx), group)),
        )
    }

    /// The row of `change` in a group of `layer`: its name, its label and its action, whose
    /// tooltip says so while it `waits` for Git.
    fn git_row(
        &self,
        (surface, layer): (Surface, Layer),
        change: &GitChange,
        (disabled, waits): (bool, bool),
        m: Metrics,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let tr = crate::i18n::tr(cx);
        let (key, layer_key) = (surface.key(), layer_key(layer));
        let file_id = SharedString::from(format!("git-{key}-file-{layer_key}-{}", change.id));
        let action_id = SharedString::from(format!("git-{key}-action-{layer_key}-{}", change.id));
        let allowed = match layer {
            Layer::Index => change.unstage,
            Layer::Working => change.stage,
        };
        let label = tr.t(labels::action_label(layer));
        let tip = tr.t(labels::action_tip(change, layer, waits));
        let (id, trigger) = (change.id, file_id.clone());
        let from_window = surface == Surface::Window;
        let file = plain_control(file_id.clone(), disabled, self.controls, window, cx)
            .accessible_name(own_path(&change.name))
            .flex()
            .flex_1()
            .min_w_0()
            .gap(m.px(6.0))
            .justify_between()
            .py(m.px(6.0))
            .px(m.px(2.0))
            .when(!disabled, |el| {
                el.on_click(cx.listener(move |this, _, _, cx| {
                    this.git_compare(id, trigger.clone(), from_window, cx)
                }))
            })
            .child(file_label(&file_id, &change.name))
            .child(
                div()
                    .flex_none()
                    .text_size(m.px(10.0))
                    .line_height(m.px(13.0))
                    .opacity(0.75)
                    .child(git_text::status(tr, labels::row_label(change, layer))),
            );
        let action_disabled = disabled || !allowed;
        let stage = layer == Layer::Working;
        let action = plain_control(
            action_id.clone(),
            action_disabled,
            self.controls,
            window,
            cx,
        )
        .accessible_name(tr.f(labels::action_named(layer), &[&change.name]))
        .flex_none()
        .p(m.px(4.0))
        .text_size(m.px(10.0))
        .line_height(m.px(13.0))
        .when(!action_disabled, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| this.git_mutate(stage, id, cx)))
        })
        .child(label);
        let names = change.previous.iter().chain([&change.name]);
        let names: Vec<&str> = names.map(String::as_str).collect();
        let title = joined(&names, " → ");
        div()
            .flex()
            .items_center()
            .min_w_0()
            .gap(m.px(4.0))
            .child(titled(file, file_id, Some(title)))
            .child(titled(action, action_id, Some(tip)))
    }
}
