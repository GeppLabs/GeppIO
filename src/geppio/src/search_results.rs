//! The rows of a project search's results: the checkbox that includes a match in the
//! replacement (while the replace section is open) and the result button with the file,
//! its line and column and the highlighted snippet. And the header of a replacement's preview.
use geppio_core::search::scan::SearchMatch;
use geppio_core::search::text::char_to_byte;
use geppio_core::search::{self, replace};
use geppui::{
    Accessible, AutomationId, Metrics, Theme, WrappedText, checkbox, own_order, wrapped_text,
};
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
    // A mark is one character as what it stands for is, so what was found keeps its place.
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
                // A long path goes to a second line, it is not cut.
                .child(
                    div()
                        .min_w_0()
                        .child(wrapped_text(crate::i18n::own_path(&found.file))),
                )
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
                .child(wrapped_text(snippet).runs(runs)),
        )
        .into_any_element()
}

/// The header of a replacement's preview, from its pieces and whether each is code. The names of
/// the fonts are that of the code and `font`.
pub(crate) fn header(pieces: &[(String, bool)], font: SharedString, color: Hsla) -> WrappedText {
    let (text, lengths) = one_line(pieces);
    let runs = lengths
        .into_iter()
        .zip(pieces)
        .filter(|&(len, _)| len > 0)
        .map(|(len, &(_, code))| gpui::TextRun {
            len,
            font: gpui::font(if code {
                "Consolas".into()
            } else {
                font.clone()
            }),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect();
    wrapped_text(text).runs(runs)
}

/// The pieces as the one line that they are, in its own order, and how many bytes of it each has.
/// They are looked at together: a letter of one can move what is beside it in another.
fn one_line(pieces: &[(String, bool)]) -> (SharedString, Vec<usize>) {
    let whole: String = pieces.iter().map(|(text, _)| text.as_str()).collect();
    let line = own_order(whole);
    // A mark is one character as what it stands for is.
    let mut shown = line.chars();
    let mut length = |text: &str| {
        let shown = shown.by_ref().take(text.chars().count());
        shown.map(char::len_utf8).sum()
    };
    let lengths = pieces.iter().map(|(text, _)| length(text)).collect();
    (line, lengths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pieces_of_a_header_are_one_line() {
        let line = |query: &str, replacement: &str| {
            let pieces = replace::header_pieces("{0} to {1}.", query, replacement, "nothing");
            let (line, lengths) = one_line(&pieces);
            let mut rest = line.as_str();
            let parts = lengths.into_iter().map(|len| {
                let (part, after) = rest.split_at(len);
                rest = after;
                part.to_owned()
            });
            let parts: Vec<String> = parts.filter(|part| !part.is_empty()).collect();
            assert!(rest.is_empty(), "{rest:?}");
            parts
        };
        assert_eq!(line("a", "b"), ["a", " to ", "b", "."]);
        assert_eq!(
            line("a\u{61c}b\n", ""),
            ["a\u{fffd}b\u{fffd}", " to ", "nothing", "."]
        );
        // A blank letter is one that moves something only beside a right-to-left one.
        assert_eq!(line("a\u{3164}", "b"), ["a\u{3164}", " to ", "b", "."]);
        let mixed = ["a\u{fffd}", " to ", "\u{5d0}", "."];
        assert_eq!(line("a\u{3164}", "\u{5d0}"), mixed);
    }
}
