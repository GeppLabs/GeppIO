//! The dialogs of a portable composition (`compositions_view`): the import preview of a
//! picked recipe and "Escolher apresentações", the local presentation of each widget of a
//! portable record with ambiguous bindings.
use geppio_core::layout::Region;
use geppio_core::workbench::portable_compositions::portable_dependencies;
use geppui::{Announce, DialogButtonKind, Metrics, Theme, css_weight, dialog, dialog_button};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div,
    prelude::FluentBuilder,
};

use crate::compositions_controls::message_line;
use crate::compositions_view::{Mapping, text_input, thumbnail};
use crate::i18n::{Msg, Text, Tr};
use crate::identity::kebab;
use crate::workbench::Workbench;

impl Workbench {
    pub(crate) fn import_dialog(
        &mut self,
        m: Metrics,
        t: Theme,
        tr: Tr,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let preview = self.compositions.import.clone().expect("import open");
        let name_empty = self
            .compositions
            .import_name
            .read(cx)
            .text()
            .trim()
            .is_empty();
        let stale = self.portable_stamp(&preview.record) != preview.stamp;
        let full = self.session.draft().organization.compositions.len()
            >= geppio_core::workbench::model::limits::COMPOSITIONS;
        let deps = portable_dependencies(
            self.session.draft(),
            self.session.registry(),
            &preview.record,
        );
        let record = &preview.record;
        // What the toast says shows here too; the dialog says what nothing else shows.
        let (how, status): (Announce, SharedString) = if stale {
            (Announce::Status, tr.t(Msg::CompositionsDependenciesChanged))
        } else if full {
            (Announce::Status, tr.t(Msg::CompositionsLimitReached))
        } else {
            let message = match self.toasts.latest() {
                Some((Some(message), at)) if at >= preview.opened_at => tr.text(message),
                _ => SharedString::default(),
            };
            (Announce::Quiet, message)
        };
        let working = self.compositions.working;
        let thumb = div()
            .w(m.px(128.0))
            .p(m.px(6.0))
            .rounded(m.px(9.0))
            .border(m.border(1.0))
            .border_color(t.border)
            .child(thumbnail(record, 114.0, 57.0, m, t));
        // The scopes keep the names the save form's checkboxes give them.
        let sizes = record.scopes.iter().map(|r| {
            let size = record.reference.get(*r);
            let name = tr.t(if *r == Region::Main {
                Msg::CommonMainArea
            } else {
                Msg::CommonBottomPanel
            });
            let (width, height) = (size.width.to_string(), size.height.to_string());
            div().child(tr.f(Msg::CompositionsImportRegionSize, &[&name, &width, &height]))
        });
        let sidebar = record.chrome.and_then(|c| c.sidebar).and_then(|e| e.size);
        let counts = Text::new(Msg::CompositionsImportCounts)
            .arg(record.format.len())
            .arg(preview.recipe.groups.len());
        let needed = deps.iter().map(|d| {
            let reason = match d.reason {
                Some(reason) => Text::new(reason),
                None => Text::count(
                    d.candidates.len(),
                    Msg::CompositionsLocalPresentationsOne,
                    Msg::CompositionsLocalPresentationsOther,
                ),
            };
            let line = Text::new(Msg::CompositionsDependencyReason)
                .arg(d.label.clone())
                .arg(reason);
            div().child(geppui::wrapped_text(tr.text(&line)).id(SharedString::from(d.key.clone())))
        });
        let cancel = geppui::button("composition-import-cancel")
            .label(tr.t(Msg::CommonCancel))
            .height(36.0, 7.0)
            .disabled(working)
            .on_click(cx.listener(|this, _, _, cx| {
                this.compositions.import = None;
                cx.notify();
            }));
        let submit = geppui::button("composition-import-submit")
            .label(tr.t(Msg::CompositionsImportAsNew))
            .accent()
            .height(32.0, 7.0)
            .text(13.0, 650.0)
            .disabled(working || stale || full || name_empty)
            .on_click(cx.listener(|this, _, _, cx| this.import_preview_submit(false, cx)));
        dialog("composition-import", tr.t(Msg::CompositionsImportTitle))
            .on_dismiss({
                let view = cx.entity().downgrade();
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if !this.compositions.working {
                            this.compositions.import = None;
                        }
                        cx.notify();
                    });
                }
            })
            .child(
                div()
                    .mt(m.px(18.0))
                    .flex()
                    .flex_col()
                    .gap(m.px(18.0))
                    .child(div().flex().justify_center().child(thumb))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(m.px(9.0))
                            // `label.custom-bar-field`: weight 500.
                            .child(
                                div()
                                    .font_weight(css_weight(500.0))
                                    .child(tr.t(Msg::CompositionsImportNameLabel)),
                            )
                            .child(text_input(&self.compositions.import_name)),
                    )
                    // A bare `<ul>` under the base reset: no markers, indent or gap.
                    .child(div().flex().flex_col().children(sizes).when_some(
                        sidebar,
                        |el, size| {
                            let width =
                                tr.f(Msg::CompositionsImportSidebarWidth, &[&size.to_string()]);
                            el.child(div().child(width))
                        },
                    ))
                    .child(div().child(tr.text(&counts)))
                    .when(!preview.recipe.views.is_empty(), |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .font_weight(css_weight(700.0))
                                        .child(tr.t(Msg::CompositionsRequiredWidgets)),
                                )
                                .children(needed),
                        )
                    })
                    .child(
                        div()
                            .text_size(m.px(12.0))
                            .line_height(m.px(18.0))
                            .text_color(t.text_muted)
                            .child(tr.t(Msg::CompositionsImportCopyHint)),
                    )
                    .when(stale, |el| {
                        el.child(
                            geppui::button("composition-import-refresh")
                                .label(tr.t(Msg::CompositionsRefreshPreview))
                                .on_click(cx.listener(|this, _, _, cx| this.refresh_import(cx))),
                        )
                    })
                    .child(message_line("composition-import-status", how, status))
                    // `.custom-bar-actions`: Cancelar is a 36px `.tool-button`, the submit a
                    // `.plugins-button` (min-height 32, 13px/650, its own 11px margin-left).
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .items_center()
                            .gap(m.px(11.0))
                            .pt(m.px(9.0))
                            .border_t(m.border(1.0))
                            .border_color(t.border)
                            .child(cancel)
                            .child(div().flex().flex_none().ml(m.px(11.0)).child(submit)),
                    ),
            )
            .into_any_element()
    }

    /// "Atualizar prévia": the preview takes the current dependency stamp.
    fn refresh_import(&mut self, cx: &mut Context<Self>) {
        let stamp = self
            .compositions
            .import
            .as_ref()
            .map(|p| self.portable_stamp(&p.record));
        if let (Some(preview), Some(stamp)) = (self.compositions.import.as_mut(), stamp) {
            preview.stamp = stamp;
        }
        cx.notify();
    }

    pub(crate) fn mapping_dialog(
        &mut self,
        mapping: &Mapping,
        m: Metrics,
        _t: Theme,
        tr: Tr,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let deps =
            portable_dependencies(self.session.draft(), self.session.registry(), &mapping.item);
        let ambiguous: Vec<_> = deps
            .into_iter()
            .filter(|d| d.candidates.len() > 1)
            .collect();
        let stale = self.portable_stamp(&mapping.item) != mapping.stamp;
        let complete = ambiguous.iter().all(|d| {
            mapping
                .choices
                .iter()
                .any(|(k, v)| *k == d.key && !v.is_empty())
        });
        // What the toast says shows here too; the dialog says what nothing else shows.
        let (how, status) = if stale {
            (
                Announce::Status,
                tr.t(Msg::CompositionsPresentationsChanged),
            )
        } else {
            (Announce::Quiet, self.latest_message(tr))
        };
        let choose = tr.t(Msg::CompositionsMappingChoose);
        dialog("composition-mapping", tr.t(Msg::CompositionsMappingTitle))
            .on_dismiss({
                let view = cx.entity().downgrade();
                move |_, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.compositions.mapping = None;
                        cx.notify();
                    });
                }
            })
            // The children sit directly in the dialog: a margin-less paragraph, one
            // field per widget, the status and the actions.
            .child(div().child(geppui::wrapped_text(
                tr.f(Msg::CompositionsMappingHint, &[&mapping.item.name]),
            )))
            .children(ambiguous.iter().map(|d| {
                let key = d.key.clone();
                let label = tr.arg(&d.label);
                let options: Vec<(SharedString, SharedString)> =
                    std::iter::once((SharedString::from(""), choose.clone()))
                        .chain(
                            d.candidates
                                .iter()
                                .map(|c| (SharedString::from(c.id.clone()), tr.text(&c.label))),
                        )
                        .collect();
                let value = mapping
                    .choices
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map_or(SharedString::from(""), |(_, v)| v.clone().into());
                div()
                    .flex()
                    .flex_col()
                    .gap(m.px(9.0))
                    .font_weight(css_weight(500.0))
                    .child(geppui::wrapped_text(label.clone()).id(SharedString::from(key.clone())))
                    .child(
                        geppui::select(
                            SharedString::from(format!("composition-map-{}", kebab(&key))),
                            options,
                            value,
                        )
                        // `.custom-bar-field .ui-input`: 36px, 13px text.
                        .metrics(36.0, 13.0, 17.0)
                        .label(label)
                        .on_change(cx.listener(
                            move |this, value: &SharedString, _, cx| {
                                if let Some(mapping) = this.compositions.mapping.as_mut() {
                                    mapping.choices.retain(|(k, _)| *k != key);
                                    mapping.choices.push((key.clone(), value.to_string()));
                                }
                                cx.notify();
                            },
                        )),
                    )
            }))
            .child(message_line("composition-mapping-status", how, status))
            .child(
                div()
                    .mt(m.px(22.0))
                    .flex()
                    .justify_end()
                    .gap(m.px(9.0))
                    .child(
                        dialog_button(
                            "composition-mapping-cancel",
                            tr.t(Msg::CommonCancel),
                            DialogButtonKind::Secondary,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.compositions.mapping = None;
                            cx.notify();
                        })),
                    )
                    .child(
                        dialog_button(
                            "composition-mapping-run",
                            tr.t(Msg::CompositionsApplyWidgets),
                            DialogButtonKind::Primary,
                        )
                        .disabled(stale || !complete)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(mapping) = this.compositions.mapping.clone() {
                                this.resolve_portable(
                                    mapping.item,
                                    mapping.choices,
                                    mapping.stamp,
                                    cx,
                                );
                            }
                        })),
                    ),
            )
            .into_any_element()
    }
}
