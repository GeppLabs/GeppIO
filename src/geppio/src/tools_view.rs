//! "Relatórios do projeto": the project reports of
//! `.geppio/tools.json`, shown in the third floating window ([`crate::floating::Kind::Tools`]).
//!
//! - **Session** ([`geppio_core::workspace_tools::Session`]): one read when a root is
//!   selected or restored, then only on "Atualizar"; opening, raising or closing the window
//!   never reads. A changed or closed root clears the snapshot and makes an older reply
//!   stale; a confirmed missing file clears the list; a read error on the same root keeps
//!   the last snapshot as "Desatualizado. …".
//! - **Read** ([`tools_fs::read`]): off the UI thread with a copy of the Explorer's grant
//!   (a read waits while an Explorer operation holds it).
//! - **Window**: the "Relatório" select (only with a report) and "Atualizar"; the status,
//!   with "Última leitura: {data}" in local time as the current language writes it; the
//!   article with its title and blocks as literal text: paragraphs, bulleted lists and the
//!   focusable, horizontally scrolling "Tabela do relatório".
use std::collections::HashMap;

use geppio_core::workspace_tools::{Block, ReadResult, Session, texts};
use geppui::{
    Accessible, Announce, AutomationId, Metrics, Theme, button, own_lines, own_order, select,
    wrapped_text,
};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::floating::Kind;
use crate::i18n::Tr;
use crate::tools_fs;
use crate::workbench::Workbench;

/// `.workspace-tools`: 13px text; the normal line height for it.
const TEXT: f32 = 13.0;
const LINE: f32 = 17.0;
/// The shared table rules (`table`, `th`, `td`) under the reports' cells.
const CELL: f32 = 10.0;
const CELL_LINE: f32 = 16.0;
const HEAD: f32 = 8.0;
const HEAD_LINE: f32 = 11.0;
/// `min-width: 5em` of a cell (10px text).
const CELL_MIN: f32 = 50.0;

/// The window's session and its presentation state.
pub struct ToolsUi {
    pub session: Session,
    /// A read waits for the Explorer's grant (an operation holds it for a moment).
    waiting: bool,
    scroll: ScrollHandle,
    /// Each table's horizontal scroll, by block index.
    tables: HashMap<usize, ScrollHandle>,
}

impl ToolsUi {
    pub fn new() -> Self {
        Self {
            session: Session::default(),
            waiting: false,
            scroll: ScrollHandle::new(),
            tables: HashMap::new(),
        }
    }
}

/// Milliseconds since 1970 UTC (`Date.now()`).
fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_millis() as f64)
}

/// "Última leitura: {data}", the local date and time as `tr`'s language writes it.
pub fn last_read_label(tr: Tr, epoch_ms: f64) -> Option<SharedString> {
    let local = geppio_platform::local_time(epoch_ms)?;
    Some(last_read_text(
        tr,
        geppio_i18n::DateTime {
            year: local.year,
            month: local.month,
            day: local.day,
            hour: local.hour,
            minute: local.minute,
            second: local.second,
        },
    ))
}

fn last_read_text(tr: Tr, at: geppio_i18n::DateTime) -> SharedString {
    tr.f(texts::LAST_READ, &[&tr.date_time(at)])
}

impl Workbench {
    /// The Explorer's root changed, or its grant came back (`connect`'s sync): a new root
    /// clears the snapshot and reads once; a read that waited for the grant goes ahead.
    pub(crate) fn tools_sync(&mut self, cx: &mut Context<Self>) {
        #[cfg(test)]
        crate::testkit::heard::note("reports");
        let root = self.explorer.session().root().map(|r| r.id.0);
        if self.tools.session.sync(root) {
            self.tools.waiting = false;
            self.tools.tables.clear();
            self.tools_refresh(cx);
        } else if self.tools.waiting {
            self.tools_launch(cx);
        }
        cx.notify();
    }

    /// "Atualizar" (`refresh()`): one read at a time, for the current root.
    pub(crate) fn tools_refresh(&mut self, cx: &mut Context<Self>) {
        if self.tools.session.begin().is_some() {
            self.tools_launch(cx);
        }
        cx.notify();
    }

    /// Starts the begun read once the grant is at hand.
    fn tools_launch(&mut self, cx: &mut Context<Self>) {
        let generation = self.tools.session.generation;
        let Some(grant) = self.project.grant() else {
            self.tools.waiting = true;
            return;
        };
        self.tools.waiting = false;
        let Some((root, store)) = grant.filter(|(root, _)| Some(root.0) == self.tools.session.root)
        else {
            self.tools
                .session
                .finish(generation, ReadResult::Expired, now_ms());
            return;
        };
        let task = cx
            .background_executor()
            .spawn(async move { tools_fs::read(&store, root) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.tools.session.finish(generation, result, now_ms()) {
                    this.tools.tables.clear();
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "Abrir relatórios do projeto" from GeppIO Code's rail.
    fn tools_open_from_rail(&mut self, cx: &mut Context<Self>) {
        let opener = self.controls.handle("code-tools-window", cx);
        self.floating_open(Kind::Tools, Some(opener), cx);
    }

    /// The rail's "Abrir relatórios do projeto" button.
    pub(crate) fn tools_rail_button(&self, t: Theme, cx: &mut Context<Self>) -> geppui::IconButton {
        geppui::icon_button("code-tools-window", "document-chart-bar")
            .label(crate::i18n::tr(cx).t(texts::OPEN_WINDOW))
            .color(t.text_muted)
            .on_click(cx.listener(|this, _, _, cx| this.tools_open_from_rail(cx)))
    }

    /// `WorkspaceTools`: the controls, the status and the selected report.
    pub(crate) fn tools_panel(
        &mut self,
        m: Metrics,
        t: Theme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tr = crate::i18n::tr(cx);
        let session = &self.tools.session;
        let report = session.report().cloned();
        let message = session.message().map(|m| tr.text(&m));
        let last_read = session.last_read.and_then(|at| last_read_label(tr, at));
        let disabled = session.root.is_none() || session.reading;
        let options: Vec<(SharedString, SharedString)> = session
            .reports
            .iter()
            .map(|r| (r.id.clone().into(), own_order(r.title.clone())))
            .collect();
        let picker = report.as_ref().map(|report| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(m.px(4.0))
                .child(tr.t(texts::REPORT))
                .child(
                    select("tools-report", options, report.id.clone())
                        .label(tr.t(texts::REPORT))
                        .plain()
                        .metrics(19.0, TEXT, LINE)
                        .on_change(cx.listener(|this, id: &SharedString, _, cx| {
                            if this.tools.session.select(id) {
                                this.tools.tables.clear();
                                cx.notify();
                            }
                        })),
                )
        });
        let controls = div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap(m.px(8.0))
            .children(picker)
            .child(
                button("tools-refresh")
                    .label(tr.t(texts::REFRESH))
                    .text(TEXT, 400.0)
                    .height(35.0, 10.0)
                    .disabled(disabled)
                    .on_click(cx.listener(|this, _, _, cx| this.tools_refresh(cx))),
            );
        // The paragraphs' 8px margins collapse between blocks: the columns use 8px gaps.
        let lines: Vec<SharedString> = [message.filter(|m| !m.is_empty()), last_read]
            .into_iter()
            .flatten()
            .collect();
        let status = (!lines.is_empty()).then(|| {
            // Said as the window opens and when a reading ends; that one runs is only read.
            let how = if session.reading {
                Announce::Quiet
            } else {
                Announce::Status
            };
            let words = div()
                .automation_id("tools-status")
                .flex()
                .flex_col()
                .gap(m.px(8.0))
                .text_color(t.text_muted)
                .children(lines.iter().cloned());
            how.say(words, lines.join(" "))
        });
        let article = report.map(|report| {
            let blocks: Vec<AnyElement> = report
                .blocks
                .iter()
                .enumerate()
                .map(|(i, block)| self.tools_block(i, block, m, t, cx))
                .collect();
            div()
                .automation_id("tools-article")
                .accessible_role(gpui::Role::Article)
                .accessible_name(own_order(report.title.clone()))
                .flex()
                .flex_col()
                .gap(m.px(8.0))
                .child(
                    div()
                        .id("tools-title")
                        .accessible_role(gpui::Role::Heading)
                        .aria_level(3)
                        .child(wrapped_text(own_order(report.title.clone()))),
                )
                .children(blocks)
        });
        let content = div()
            .flex()
            .flex_col()
            .gap(m.px(8.0))
            .p(m.px(12.0))
            .text_size(m.px(TEXT))
            .line_height(m.px(LINE))
            .text_color(t.text)
            .child(controls)
            .children(status)
            .children(article);
        div()
            .id("tools-panel")
            .size_full()
            .child(
                geppui::scroll_area("tools-scroll", &self.tools.scroll)
                    .gutter(11.0, 5.0)
                    .arrows(true)
                    .auto_gutter()
                    .child(content),
            )
            .into_any_element()
    }

    /// One block: a paragraph, a bulleted list or the table.
    fn tools_block(
        &mut self,
        index: usize,
        block: &Block,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match block {
            Block::Text(text) => div().child(own_words(text)).into_any_element(),
            Block::List(items) => div()
                .id(SharedString::from(format!("tools-list-{index}")))
                .accessible_role(gpui::Role::List)
                .flex()
                .flex_col()
                .children(items.iter().map(|item| {
                    // `list-style: disc` with `padding-inline-start: 1.4em`.
                    div()
                        .flex()
                        .child(
                            div()
                                .flex_none()
                                .w(m.px(TEXT * 1.4))
                                .flex()
                                .justify_center()
                                .child("•"),
                        )
                        .child(div().flex_1().min_w_0().child(own_words(item)))
                }))
                .into_any_element(),
            Block::Table { columns, rows } => {
                let scroll = self.tools.tables.entry(index).or_default().clone();
                let key = SharedString::from(format!("tools-table-{index}"));
                let focus = self.controls.handle(&key, cx);
                let ring = t.ring;
                let count = columns.len().max(1);
                let cell = |text: &str, head: bool| {
                    div()
                        .flex_1()
                        .min_w(m.px(CELL_MIN))
                        .px(m.px(6.0))
                        .py(m.px(4.0))
                        .border_r(m.border(1.0))
                        .border_color(t.border)
                        .when(head, |el| {
                            el.text_size(m.px(HEAD))
                                .line_height(m.px(HEAD_LINE))
                                .text_color(t.text_muted)
                                .font_weight(gpui::FontWeight::MEDIUM)
                        })
                        .when(!head, |el| {
                            el.text_size(m.px(CELL)).line_height(m.px(CELL_LINE))
                        })
                        .child(if head {
                            // `text-transform: uppercase; letter-spacing: .8px` (0.1 em).
                            geppui::spaced_text(own_order(text.to_uppercase()), m)
                                .size(HEAD, HEAD_LINE)
                                .weight(gpui::FontWeight::MEDIUM)
                                .color(t.text_muted)
                                .letter_spacing_em(0.1)
                                .truncate()
                                .into_any_element()
                        } else {
                            own_words(text).into_any_element()
                        })
                };
                let row = |cells: &[String], head: bool| {
                    div()
                        .flex()
                        .w_full()
                        .border_b(m.border(1.0))
                        .border_color(t.border)
                        .children(cells.iter().map(|c| cell(c, head)))
                };
                let table = div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .min_w(m.px(CELL_MIN * count as f32 + 1.0))
                    .border_t(m.border(1.0))
                    .border_l(m.border(1.0))
                    .border_color(t.border)
                    .child(row(columns, true))
                    .children(rows.iter().map(|r| row(r, false)));
                div()
                    .id(key)
                    .accessible(gpui::Role::Region, crate::i18n::tr(cx).t(texts::TABLE))
                    .track_focus(&focus)
                    .focus_visible(move |s| {
                        s.shadow(vec![
                            gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), ring)
                                .spread_radius(gpui::px(2.0)),
                        ])
                    })
                    .w_full()
                    .overflow_x_scroll()
                    .track_scroll(&scroll)
                    .child(table)
                    .into_any_element()
            }
        }
    }

    /// The trace's view of the reports: status, titles, selection, message, whether a read
    /// runs and the window (never a path).
    pub(crate) fn trace_tools(&self) -> serde_json::Value {
        let s = &self.tools.session;
        let tr = crate::i18n::current();
        serde_json::json!({
            "status": s.status.as_str(),
            "reports": s.reports.iter().map(|r| r.title.clone()).collect::<Vec<_>>(),
            "selected": s.selected,
            "reading": s.reading,
            "message": s.message().map_or_else(String::new, |m| tr.text(&m).to_string()),
            "lastRead": s.last_read.and_then(|at| last_read_label(tr, at)).map(|l| l.to_string()),
            "blocks": s.report().map(|r| r.blocks.len()),
            "window": self.floating.is_open(Kind::Tools),
        })
    }
}

/// A text of a report. There are many in one place of the program, and what is kept of one is
/// found by what it says.
fn own_words(text: &str) -> geppui::WrappedText {
    let text = own_lines(text.to_owned());
    wrapped_text(text.clone()).id(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;

    #[test]
    fn the_last_read_line_follows_the_language() {
        let at = geppio_i18n::DateTime {
            year: 2026,
            month: 11,
            day: 29,
            hour: 21,
            minute: 15,
            second: 21,
        };
        assert_eq!(
            last_read_text(Tr(Locale::PtBr), at),
            "Última leitura: 29/11/2026, 21:15:21"
        );
        assert_eq!(
            last_read_text(Tr(Locale::En), at),
            "Last read: 2026-11-29 21:15:21"
        );
    }
}
