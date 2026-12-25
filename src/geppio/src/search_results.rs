//! The rows of a project search's results: the checkbox that includes a match in the
//! replacement (while the replace section is open) and the result button with the file,
//! its line and column and the highlighted snippet.
use geppio_core::search::scan::SearchMatch;
use geppio_core::search::text::char_to_byte;
use geppio_core::search::{self, replace};
use geppui::{Accessible, AutomationId, Metrics, Theme, checkbox, own_order};
use gpui::{
    AnyElement, Context, FocusHandle, Hsla, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder,
};

use crate::search_view::Surface;
use crate::workbench::Workbench;

/// One result (`li`): with "Substituir ocorrências" open, its "Incluir na substituição"
/// checkbox (`selected`: checked and disabled), then the `button.search-result` with
/// `{file} L:C` and the snippet with its highlight.
#[allow(clippy::too_many_arguments)]
pub(crate) fn result_row(
    surface: Surface,
    index: usize,
    found: &SearchMatch,
    locked: bool,
    selected: Option<(bool, bool)>,
    mark: Hsla,
    m: Metrics,
    t: Theme,
    controls: geppui::focus::Registry,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let button = result_button(surface, index, found, locked, mark, m, t, controls, cx);
    let Some((checked, disabled)) = selected else {
        return button;
    };
    let id = found.id;
    let include = div()
        .automation_id(format!("{}-include-row-{index}", surface.key()))
        .flex()
        .items_center()
        .gap(m.px(6.0))
        .when(!disabled, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| this.replace_select(id, !checked, cx)))
        })
        .child(
            checkbox(
                SharedString::from(format!("{}-include-{index}", surface.key())),
                checked,
            )
            .label(crate::i18n::text(&replace::include_label(
                &found.file,
                found.line,
                found.column,
            )))
            .disabled(disabled)
            .on_toggle(
                cx.listener(move |this, value: &bool, _, cx| this.replace_select(id, *value, cx)),
            ),
        )
        .child(crate::i18n::t(replace::texts::INCLUDE));
    div()
        .flex()
        .flex_col()
        .child(include)
        .child(button)
        .into_any_element()
}

/// `button.search-result`: `{file} L:C` and the snippet with its highlight.
#[allow(clippy::too_many_arguments)]
fn result_button(
    surface: Surface,
    index: usize,
    found: &SearchMatch,
    locked: bool,
    mark: Hsla,
    m: Metrics,
    t: Theme,
    controls: geppui::focus::Registry,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let key = SharedString::from(format!("{}-result-{index}", surface.key()));
    let focus: FocusHandle = controls.handle(&key, cx);
    let label = crate::i18n::text(&search::result_label(&found.file, found.line, found.column));
    // The marks take as many bytes as what they stand for, so what was found keeps its place.
    let snippet = own_order(found.snippet.clone());
    let start = char_to_byte(&snippet, found.highlight_start);
    let end = char_to_byte(&snippet, found.highlight_end).max(start);
    let run = |len: usize, bold: bool| gpui::TextRun {
        len,
        font: gpui::Font {
            weight: if bold {
                gpui::FontWeight::BOLD
            } else {
                gpui::FontWeight::NORMAL
            },
            ..gpui::font("Consolas")
        },
        color: t.text,
        background_color: bold.then_some(mark),
        underline: None,
        strikethrough: None,
    };
    let runs: Vec<gpui::TextRun> = [
        (start, false),
        (end - start, true),
        (snippet.len() - end, false),
    ]
    .into_iter()
    .filter(|(len, _)| *len > 0)
    .map(|(len, bold)| run(len, bold))
    .collect();
    let id = found.id;
    let ring = t.ring;
    div()
        .automation_id(key)
        .accessible(gpui::Role::Button, label)
        .when(!locked, |el| {
            el.track_focus(&focus)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.search_open(id, cx)))
        })
        .when(locked, |el| el.opacity(0.5))
        .focus_visible(move |s| {
            s.shadow(vec![
                gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), ring)
                    .spread_radius(gpui::px(2.0)),
            ])
        })
        .w_full()
        .min_w_0()
        .px(m.px(3.0))
        .py(m.px(5.0))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap(m.px(3.0))
                .child(own_order(found.file.clone()))
                .child(
                    div()
                        .flex_none()
                        .text_size(m.px(10.0))
                        .text_color(t.text_muted)
                        .whitespace_nowrap()
                        .child(SharedString::from(format!(
                            "{}:{}",
                            found.line, found.column
                        ))),
                ),
        )
        .child(
            div()
                .text_size(m.px(11.0))
                .line_height(m.px(13.0))
                .child(gpui::StyledText::new(snippet).with_runs(runs)),
        )
        .into_any_element()
}
