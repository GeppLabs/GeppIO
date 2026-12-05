//! The find widget of a [`CodeEditor`] view a box floating at the top
//! right of the text with a chevron that shows the replace row, the "Find" input with its
//! Match Case, Match Whole Word and Use Regular Expression toggles, the match count, the
//! previous and next arrows, Find in Selection and Close; the replace row holds the "Replace"
//! input, Replace and Replace All. Labels, tooltips and the match count come from the
//! application's [`EditorLabels`] (English by default). The widget is 419px wide. While it
//! is open an empty zone of its height sits above the first line.
//!
//! Each view has its own find state; searching runs on the shared text, cached per version.
use gpui::{
    AnyElement, AppContext, ClickEvent, Div, Hsla, PathBuilder, Stateful,
    StatefulInteractiveElement, canvas,
};

use super::*;
use crate::editor::commands::Op;
use crate::editor::find::{
    FindOptions, HistoryCursor, InputHistory, MATCHES_LIMIT, Matcher, escape, within,
};
use crate::editor::labels::EditorLabels;
use crate::keymap::find as find_keys;
use crate::{Accessible, AutomationId, TextField, TextFieldEvent, titled};

/// Widget width, its right offset (twice the scrollbar) and its heights.
const WIDTH: f32 = 419.0;
const HEIGHT: f32 = 33.0;
const HEIGHT_REPLACE: f32 = 62.0;
/// The find and replace inputs: left edge, width, height and rows.
const INPUT_LEFT: f32 = 26.0;
const INPUT_WIDTH: f32 = 230.0;
const INPUT_HEIGHT: f32 = 25.0;
const FIND_TOP: f32 = 3.0;
const REPLACE_TOP: f32 = 31.0;
/// The inputs' toggles (20px boxes) and the space they keep free.
const TOGGLE: f32 = 20.0;
const TOGGLES_WIDTH: f32 = 66.0;

/// The inputs' values join the history this long after the search last changed.
const HISTORY_DELAY_MS: u64 = 500;

/// The find and replace histories every editor of the application shares this session
/// (kept in memory).
#[derive(Default)]
pub(super) struct FindHistories {
    find: InputHistory,
    replace: InputHistory,
}

impl gpui::Global for FindHistories {}

/// A find option toggled by its key or button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FindToggle {
    MatchCase,
    WholeWord,
    Regex,
    InSelection,
    PreserveCase,
}

/// The version, query, options and scope a match list belongs to.
type SearchKey = (u64, String, FindOptions, Option<Vec<Range<usize>>>);

/// One view's find widget.
#[derive(Default)]
pub(super) struct FindState {
    pub visible: bool,
    /// The replace row is shown.
    pub replace: bool,
    pub options: FindOptions,
    /// Find in Selection: the ranges searched (they follow edits).
    pub scope: Option<Vec<Range<usize>>>,
    /// Preserve Case ("AB" in the replace input, Alt+P).
    pub preserve_case: bool,
    fields: Option<(Entity<TextField>, Entity<TextField>)>,
    pub query: String,
    pub replacement: String,
    /// The listed matches (at most [`MATCHES_LIMIT`]) and whether more exist.
    pub matches: Vec<Range<usize>>,
    pub capped: bool,
    /// The query is an invalid regular expression.
    pub invalid: bool,
    matcher: Option<Matcher>,
    /// What `matches` were computed for.
    key: Option<SearchKey>,
    /// Each input's place in the shared histories.
    find_cursor: HistoryCursor,
    replace_cursor: HistoryCursor,
    /// Counts search changes; a history update waits for 500 ms without one.
    history_tick: u64,
}

impl FindState {
    pub fn height(&self) -> f32 {
        if !self.visible {
            0.0
        } else if self.replace {
            HEIGHT_REPLACE
        } else {
            HEIGHT
        }
    }

    /// Recomputes the matches when the text, query, options or scope changed.
    pub fn refresh(&mut self, text: &str, version: u64) {
        let key = (
            version,
            self.query.clone(),
            self.options,
            self.scope.clone(),
        );
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let same_search = self
            .key
            .as_ref()
            .is_some_and(|k| k.1 == self.query && k.2 == self.options);
        if !same_search {
            match Matcher::new(&self.query, self.options) {
                Ok(matcher) => {
                    self.matcher = matcher;
                    self.invalid = false;
                }
                Err(_) => {
                    self.matcher = None;
                    self.invalid = true;
                }
            }
        }
        let (matches, capped) = match &self.matcher {
            Some(m) => match &self.scope {
                Some(scope) => {
                    let (all, _) = m.find_all(text, usize::MAX);
                    let mut inside = within(all, scope);
                    let capped = inside.len() > MATCHES_LIMIT;
                    inside.truncate(MATCHES_LIMIT);
                    (inside, capped)
                }
                None => m.find_all(text, MATCHES_LIMIT),
            },
            None => (Vec::new(), false),
        };
        self.matches = matches;
        self.capped = capped;
        self.key = Some(key);
    }

    /// The listed match equal to `selection`, if any.
    pub fn current(&self, selection: Selection) -> Option<usize> {
        let range = selection.range();
        let i = self.matches.partition_point(|m| m.start < range.start);
        (self.matches.get(i) == Some(&range)).then_some(i)
    }

    /// The count label: "No results", "3 of 12", "? of 12" or "1 of 19999+" in English.
    pub fn count_label(&self, selection: Selection, labels: &EditorLabels) -> String {
        if self.matches.is_empty() {
            return labels.no_results.to_string();
        }
        let position = self
            .current(selection)
            .map_or_else(|| "?".to_owned(), |i| (i + 1).to_string());
        let total = if self.capped {
            format!("{MATCHES_LIMIT}+")
        } else {
            self.matches.len().to_string()
        };
        labels.count(&position, &total)
    }

    /// Moves the scope through a change's edits.
    pub fn follow(&mut self, edits: &[TextEdit]) {
        let Some(scope) = &mut self.scope else {
            return;
        };
        let map = |offset: usize, left: bool| {
            super::super::state::map_offset(
                edits
                    .iter()
                    .rev()
                    .map(|e| (e.range.start, e.range.end, e.text.len())),
                offset,
                left,
            )
        };
        for r in scope.iter_mut() {
            *r = map(r.start, true)..map(r.end, false).max(map(r.start, true));
        }
    }

    fn matches_in(&self, range: &Range<usize>) -> bool {
        self.scope.as_ref().is_none_or(|scope| {
            scope
                .iter()
                .any(|s| s.start <= range.start && range.end <= s.end)
        })
    }
}

/// A small line icon of the widget, drawn in a 16px box (codicon shapes, project-drawn).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Glyph {
    ChevronRight,
    ChevronDown,
    ArrowUp,
    ArrowDown,
    Selection,
    Close,
    Replace,
    ReplaceAll,
    /// The bracket under "ab" (Match Whole Word).
    WordBracket,
}

/// Polylines of `glyph` in 16px box coordinates.
fn glyph_lines(glyph: Glyph) -> Vec<Vec<(f32, f32)>> {
    let square =
        |x0: f32, y0: f32, x1: f32, y1: f32| vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)];
    match glyph {
        Glyph::ChevronRight => vec![vec![(6.0, 3.5), (10.5, 8.0), (6.0, 12.5)]],
        Glyph::ChevronDown => vec![vec![(3.5, 6.0), (8.0, 10.5), (12.5, 6.0)]],
        Glyph::ArrowUp => vec![
            vec![(8.0, 2.5), (8.0, 13.5)],
            vec![(3.5, 7.0), (8.0, 2.5), (12.5, 7.0)],
        ],
        Glyph::ArrowDown => vec![
            vec![(8.0, 2.5), (8.0, 13.5)],
            vec![(3.5, 9.0), (8.0, 13.5), (12.5, 9.0)],
        ],
        Glyph::Selection => vec![
            vec![(1.5, 4.0), (14.5, 4.0)],
            vec![(1.5, 8.0), (14.5, 8.0)],
            vec![(1.5, 12.0), (10.5, 12.0)],
        ],
        Glyph::Close => vec![
            vec![(2.5, 2.5), (13.5, 13.5)],
            vec![(13.5, 2.5), (2.5, 13.5)],
        ],
        Glyph::Replace => vec![
            square(1.5, 1.5, 7.5, 6.5),
            vec![(4.5, 8.0), (4.5, 12.0), (9.0, 12.0)],
            vec![(7.0, 10.0), (9.0, 12.0), (7.0, 14.0)],
            square(10.5, 9.5, 14.5, 14.5),
        ],
        Glyph::ReplaceAll => vec![
            square(1.5, 1.5, 6.5, 5.5),
            vec![(3.5, 7.0), (3.5, 11.0), (8.0, 11.0)],
            vec![(6.0, 9.0), (8.0, 11.0), (6.0, 13.0)],
            square(9.5, 2.5, 14.5, 6.5),
            square(9.5, 9.0, 14.5, 13.5),
        ],
        Glyph::WordBracket => vec![vec![(2.5, 12.0), (2.5, 14.0), (15.5, 14.0), (15.5, 12.0)]],
    }
}

/// `glyph` as an element `size` CSS pixels square.
fn glyph(glyph: Glyph, color: Hsla, m: Metrics, size_css: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let scale = bounds.size.width / 16.0;
            let at = |(x, y): (f32, f32)| {
                point(bounds.origin.x + scale * x, bounds.origin.y + scale * y)
            };
            for line in glyph_lines(glyph) {
                let mut path = PathBuilder::stroke(m.px(1.0).max(px(1.0)));
                path.move_to(at(line[0]));
                for &p in &line[1..] {
                    path.line_to(at(p));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .size(m.px(size_css))
    .flex_none()
}

impl CodeEditor {
    /// Whether this view's find widget is open.
    pub fn is_find_open(&self) -> bool {
        self.find.visible
    }

    /// The find widget's search text, replace text and Preserve Case toggle.
    pub fn find_inputs(&self) -> (&str, &str, bool) {
        (
            &self.find.query,
            &self.find.replacement,
            self.find.preserve_case,
        )
    }

    /// The find and replace inputs, created on first use.
    fn find_fields(&mut self, cx: &mut Context<Self>) -> (Entity<TextField>, Entity<TextField>) {
        if let Some(fields) = &self.find.fields {
            return fields.clone();
        }
        let (query_id, replace_id) = (self.part_id("find-input"), self.part_id("replace-input"));
        let labels = crate::labels(cx).editor.clone();
        let query = cx.new(|cx| {
            TextField::new(query_id, cx)
                .label(labels.find)
                .font(13.0, 19.0)
        });
        let replace = cx.new(|cx| {
            TextField::new(replace_id, cx)
                .label(labels.replace)
                .font(13.0, 19.0)
        });
        cx.subscribe(&query, |editor, field, event: &TextFieldEvent, cx| {
            if *event == TextFieldEvent::Changed {
                editor.find.query = field.read(cx).text().to_owned();
                editor.research(cx);
                editor.history_soon(cx);
            }
        })
        .detach();
        cx.subscribe(&replace, |editor, field, event: &TextFieldEvent, cx| {
            if *event == TextFieldEvent::Changed {
                editor.find.replacement = field.read(cx).text().to_owned();
                editor.history_soon(cx);
            }
        })
        .detach();
        self.find.fields = Some((query.clone(), replace.clone()));
        (query, replace)
    }

    /// Adds the inputs' values to the shared histories 500 ms after the search last
    /// changed.
    fn history_soon(&mut self, cx: &mut Context<Self>) {
        self.find.history_tick += 1;
        let tick = self.find.history_tick;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(HISTORY_DELAY_MS))
                .await;
            let _ = this.update(cx, |editor, cx| {
                if editor.find.history_tick == tick {
                    editor.update_history(cx);
                }
            });
        })
        .detach();
    }

    fn update_history(&mut self, cx: &mut Context<Self>) {
        let (query, replacement) = (self.find.query.clone(), self.find.replacement.clone());
        let histories = cx.default_global::<FindHistories>();
        histories
            .find
            .add_value(&mut self.find.find_cursor, &query, false);
        histories
            .replace
            .add_value(&mut self.find.replace_cursor, &replacement, false);
    }

    /// Up or Down in the find or replace input: the previous or next history entry.
    fn show_history(&mut self, replace: bool, previous: bool, cx: &mut Context<Self>) {
        let Some((query, replace_field)) = self.find.fields.clone() else {
            return;
        };
        let field = if replace { replace_field } else { query };
        let value = field.read(cx).text().to_owned();
        let histories = cx.default_global::<FindHistories>();
        let (history, cursor) = if replace {
            (&mut histories.replace, &mut self.find.replace_cursor)
        } else {
            (&mut histories.find, &mut self.find.find_cursor)
        };
        let next = if previous {
            history.show_previous(cursor, &value)
        } else {
            Some(history.show_next(cursor, &value))
        };
        if let Some(next) = next
            && next != value
        {
            field.update(cx, |f, cx| f.set_text(&next, cx));
            if replace {
                self.find.replacement = next;
            } else {
                self.find.query = next;
                self.research(cx);
            }
            self.history_soon(cx);
        }
    }

    /// Sets the zone above the first line, keeping the text where it was on screen.
    fn set_zone(&mut self, height: f32) {
        let delta = height - self.zone;
        self.zone = height;
        self.scroll.1 = (self.scroll.1 + delta).max(0.0);
    }

    pub(super) fn refresh_find(&mut self) {
        if !self.find.visible {
            return;
        }
        let shared = self.model.borrow();
        self.find.refresh(shared.doc.text(), shared.doc.version());
    }

    /// Ctrl+F (`replace` false) or Ctrl+H: opens the widget, seeded with a one-line
    /// selection (Ctrl+F: or the word at the caret), and with `focus` focuses the find input
    /// (Ctrl+H after a seed: the replace input) and selects its text. Without `focus` (F3)
    /// only an empty search is seeded.
    pub fn open_find(
        &mut self,
        replace: bool,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (query, replace_field) = self.find_fields(cx);
        let primary = self.cursors.primary();
        // F3 with the widget closed seeds only an empty search;
        // Ctrl+H seeds only from a non-empty one-line selection (`StartFindReplaceAction`).
        let wanted = if replace {
            focus && !primary.is_empty()
        } else {
            focus || self.find.query.is_empty()
        };
        let seed = if !wanted {
            None
        } else {
            let shared = self.model.borrow();
            let doc = &shared.doc;
            if primary.is_empty() {
                doc.word_at(primary.head).map(|r| doc.text()[r].to_owned())
            } else {
                let text = &doc.text()[primary.range()];
                (!text.contains('\n')).then(|| text.to_owned())
            }
        };
        let seeded = seed.is_some();
        if let Some(seed) = seed {
            let seed = if self.find.options.regex {
                escape(&seed)
            } else {
                seed
            };
            query.update(cx, |f, cx| f.set_text(&seed, cx));
            self.find.query = seed;
        }
        self.find.visible = true;
        self.find.replace = self.find.replace || replace;
        self.set_zone(self.find.height());
        if focus {
            // Ctrl+H focuses the replace input only after seeding from the selection.
            let target = if replace && seeded {
                &replace_field
            } else {
                &query
            };
            target.update(cx, |f, cx| f.select_all(cx));
            window.focus(&target.focus_handle(cx), cx);
        }
        if seeded {
            self.research(cx);
        }
        cx.notify();
    }

    /// Escape: closes the widget and returns the focus to the text.
    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.find.visible {
            return;
        }
        self.find.visible = false;
        self.find.scope = None;
        self.set_zone(0.0);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// The query changed: select the first match from the primary selection's start.
    fn research(&mut self, cx: &mut Context<Self>) {
        self.refresh_find();
        let from = self.cursors.primary().start();
        let found = self
            .find
            .matches
            .iter()
            .find(|m| m.start >= from)
            .or(self.find.matches.first())
            .cloned();
        if let Some(found) = found {
            self.select_match(found, cx);
        }
        cx.notify();
    }

    fn select_match(&mut self, found: Range<usize>, cx: &mut Context<Self>) {
        self.run(|c| c.set_selection(found.start, found.end));
        self.moved(false, cx);
        self.reveal = Reveal::Center(found.start, found.end);
    }

    /// Enter, F3 (next) and Shift+Enter, Shift+F3 (previous).
    pub(super) fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.refresh_find();
        let primary = self.cursors.primary();
        let matches = &self.find.matches;
        let (Some(first), Some(last)) = (matches.first(), matches.last()) else {
            return;
        };
        let current = self.find.current(primary);
        let found = if forward {
            let next = match current {
                Some(i) => matches.get(i + 1).cloned(),
                None => matches.iter().find(|m| m.start >= primary.end()).cloned(),
            };
            match next {
                Some(found) => found,
                None if self.find.capped => {
                    // Past the listed matches: search the rest of the text.
                    let text = self.text();
                    let from = current.map_or(primary.end(), |i| {
                        let m = &matches[i];
                        let step = text[m.end..].chars().next().map_or(1, char::len_utf8);
                        m.end + if m.is_empty() { step } else { 0 }
                    });
                    self.find
                        .matcher
                        .as_ref()
                        .and_then(|m| m.find_from(&text, from))
                        .unwrap_or_else(|| first.clone())
                }
                None => first.clone(),
            }
        } else {
            let previous = match current {
                Some(i) => i.checked_sub(1).map(|i| matches[i].clone()),
                None => matches
                    .iter()
                    .rev()
                    .find(|m| m.start < primary.start())
                    .cloned(),
            };
            previous.unwrap_or_else(|| last.clone())
        };
        self.select_match(found, cx);
    }

    /// Replace: the current match (when the selection is one) and on to the next.
    fn replace_one(&mut self, cx: &mut Context<Self>) {
        if !self.writable() {
            return;
        }
        self.refresh_find();
        let primary = self.cursors.primary();
        let replacement = {
            let text = self.text();
            self.find.matcher.as_ref().and_then(|m| {
                m.find_from(&text, primary.start())
                    .filter(|found| *found == primary.range() && self.find.matches_in(found))
                    .map(|found| {
                        (
                            found.clone(),
                            m.replacement(
                                &text,
                                found,
                                &self.find.replacement,
                                self.find.preserve_case,
                            ),
                        )
                    })
            })
        };
        if let Some((found, text)) = replacement {
            self.edit(cx, |c| c.replace(found, &text));
            self.refresh_find();
        }
        self.find_step(true, cx);
    }

    /// Replace All: every match (beyond the listed ones too) as one change and one step.
    fn replace_all(&mut self, cx: &mut Context<Self>) {
        if !self.writable() {
            return;
        }
        self.refresh_find();
        let ops: Vec<Op> = {
            let text = self.text();
            let Some(matcher) = &self.find.matcher else {
                return;
            };
            let (all, _) = matcher.find_all(&text, usize::MAX);
            all.into_iter()
                .filter(|found| self.find.matches_in(found))
                .map(|found| {
                    let replacement = matcher.replacement(
                        &text,
                        found.clone(),
                        &self.find.replacement,
                        self.find.preserve_case,
                    );
                    Op::new(found, replacement)
                })
                .collect()
        };
        if ops.is_empty() {
            return;
        }
        self.edit(cx, |c| c.replace_ranges(ops));
        cx.notify();
    }

    /// Alt+Enter: a selection on every listed match; the text gets the focus.
    pub(super) fn select_all_matches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_find();
        if self.find.matches.is_empty() {
            return;
        }
        let primary = self.cursors.primary();
        let first = self
            .find
            .matches
            .iter()
            .position(|m| m.start >= primary.start())
            .unwrap_or(0);
        let mut sels = vec![Selection::new(
            self.find.matches[first].start,
            self.find.matches[first].end,
        )];
        sels.extend(
            self.find
                .matches
                .iter()
                .enumerate()
                .filter(|&(i, _)| i != first)
                .map(|(_, m)| Selection::new(m.start, m.end)),
        );
        self.run(|c| c.set_selections(sels));
        self.moved(true, cx);
        window.focus(&self.focus, cx);
    }

    /// Alt+C, Alt+W, Alt+R, Alt+L, Alt+P and the toggles.
    pub(super) fn toggle_find(&mut self, toggle: FindToggle, cx: &mut Context<Self>) {
        let options = &mut self.find.options;
        match toggle {
            FindToggle::MatchCase => options.match_case = !options.match_case,
            FindToggle::WholeWord => options.whole_word = !options.whole_word,
            FindToggle::Regex => options.regex = !options.regex,
            FindToggle::PreserveCase => self.find.preserve_case = !self.find.preserve_case,
            FindToggle::InSelection => {
                if self.find.scope.is_some() {
                    self.find.scope = None;
                } else {
                    let shared = self.model.borrow();
                    let b = shared.doc.buffer();
                    let scope: Vec<Range<usize>> = self
                        .cursors
                        .all()
                        .iter()
                        .filter(|s| !s.is_empty())
                        .map(|s| {
                            let mut end = s.end();
                            let p = b.point(end);
                            if p.column == 0 && b.line_of(s.start()) < p.line {
                                end = b.line_end(p.line - 1);
                            }
                            s.start()..end
                        })
                        .collect();
                    drop(shared);
                    if !scope.is_empty() {
                        self.find.scope = Some(scope);
                    }
                }
            }
        }
        self.refresh_find();
        if toggle != FindToggle::InSelection {
            self.history_soon(cx);
        }
        cx.notify();
    }

    /// The find widget's element with a handler for each of its actions
    /// ([`crate::keymap::find`]); the inputs are its only focusable elements.
    fn find_actions(el: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        el.on_action(cx.listener(|e, _: &find_keys::Close, w, cx| e.close_find(w, cx)))
            .on_action(
                cx.listener(|e, _: &find_keys::HistoryPrevious, w, cx| e.history(true, w, cx)),
            )
            .on_action(cx.listener(|e, _: &find_keys::HistoryNext, w, cx| e.history(false, w, cx)))
            .on_action(cx.listener(|e, _: &find_keys::NextMatch, _, cx| e.find_step(true, cx)))
            .on_action(cx.listener(|e, _: &find_keys::PreviousMatch, _, cx| e.find_step(false, cx)))
            .on_action(cx.listener(|e, _: &find_keys::ReplaceOne, _, cx| e.replace_one(cx)))
            .on_action(cx.listener(|e, _: &find_keys::ReplaceAll, _, cx| e.replace_all(cx)))
            .on_action(
                cx.listener(|e, _: &find_keys::FocusQuery, w, cx| e.focus_input(false, w, cx)),
            )
            .on_action(
                cx.listener(|e, _: &find_keys::FocusReplace, w, cx| e.focus_input(true, w, cx)),
            )
            .on_action(cx.listener(|e, _: &find_keys::NextInput, w, cx| e.next_input(true, w, cx)))
            .on_action(
                cx.listener(|e, _: &find_keys::PreviousInput, w, cx| e.next_input(false, w, cx)),
            )
    }

    /// Up (`previous`) or Down in a focused input: its history.
    fn history(&mut self, previous: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.find.fields.clone() {
            Some((_, replace)) => {
                let in_replace = replace.focus_handle(cx).is_focused(window);
                self.show_history(in_replace, previous, cx);
            }
            None => cx.propagate(),
        }
    }

    /// Ctrl+F (the find input) or Ctrl+H (the replace input, opening its row): selects the
    /// input's text and focuses it.
    fn focus_input(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((query, replace_field)) = self.find.fields.clone() else {
            cx.propagate();
            return;
        };
        let field = if replace {
            self.find.replace = true;
            self.set_zone(self.find.height());
            replace_field
        } else {
            query
        };
        field.update(cx, |f, cx| f.select_all(cx));
        window.focus(&field.focus_handle(cx), cx);
    }

    /// Tab (to the replace input) or Shift+Tab (to the find input), while the replace row
    /// shows; otherwise the key goes on.
    fn next_input(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((query, replace)) = self.find.fields.clone().filter(|_| self.find.replace) else {
            cx.propagate();
            return;
        };
        let target = if forward { replace } else { query };
        window.focus(&target.focus_handle(cx), cx);
    }

    /// The widget element.
    pub(super) fn render_find(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.refresh_find();
        let (query, replace) = self.find_fields(cx);
        let m = metrics(window, cx);
        let theme = crate::theme(cx);
        let colors = self.style.colors(&theme);
        let w = colors.widget;
        let find = &self.find;
        let primary = self.cursors.primary();
        let has_matches = !find.matches.is_empty();
        let labels = crate::labels(cx).editor.clone();
        let count = find.count_label(primary, &labels);
        let no_results = !find.query.is_empty() && !has_matches;
        let query_focused = query.focus_handle(cx).is_focused(window);
        let replace_focused = replace.focus_handle(cx).is_focused(window);
        // A focused input's placeholder mentions the history once it has entries.
        let (find_history, replace_history) = {
            let histories = cx.default_global::<FindHistories>();
            (!histories.find.is_empty(), !histories.replace.is_empty())
        };
        let hint = |label: &SharedString, on: bool| {
            if on {
                format!("{label}{}", labels.history_hint)
            } else {
                label.to_string()
            }
        };
        let find_placeholder = hint(&labels.find, query_focused && find_history);
        let replace_placeholder = hint(&labels.replace, replace_focused && replace_history);
        query.update(cx, |f, _| f.relabel(labels.find.clone(), find_placeholder));
        replace.update(cx, |f, _| {
            f.relabel(labels.replace.clone(), replace_placeholder)
        });
        let find = &self.find;
        let entity = cx.entity();

        let button =
            |id: SharedString,
             tip: SharedString,
             icon: Glyph,
             enabled: bool,
             x: f32,
             y: f32,
             width: f32,
             on: fn(&mut CodeEditor, &mut Window, &mut Context<CodeEditor>)| {
                let entity = entity.clone();
                let color = if enabled { w.icon } else { w.disabled };
                titled(
                    div()
                        .automation_id(id.clone())
                        .absolute()
                        .left(m.px(x))
                        .top(m.px(y))
                        .w(m.px(width))
                        .h(m.px(16.0).max(m.px(width.min(22.0))))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(m.px(5.0))
                        .accessible(gpui::Role::Button, tip.clone())
                        .when(enabled, |el| el.hover(|s| s.bg(w.toolbar_hover)))
                        .child(glyph(icon, color, m, 16.0))
                        .on_click(move |_: &ClickEvent, window, cx| {
                            if enabled {
                                entity.update(cx, |editor, cx| on(editor, window, cx));
                            }
                        }),
                    id,
                    Some(tip),
                )
            };

        let toggle = |id: SharedString,
                      tip: SharedString,
                      text: SharedString,
                      checked: bool,
                      x: f32,
                      top: f32,
                      which: FindToggle| {
            let entity = entity.clone();
            let field = match which {
                FindToggle::InSelection => None,
                FindToggle::PreserveCase => Some(replace.clone()),
                _ => Some(query.clone()),
            };
            let color = if checked {
                w.option_active_foreground
            } else {
                w.icon
            };
            titled(
                div()
                    .automation_id(id.clone())
                    .absolute()
                    .left(m.px(x))
                    .top(m.px(top + 3.0))
                    .size(m.px(TOGGLE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(m.px(3.0))
                    .border(m.px(1.0))
                    .border_color(if checked {
                        w.option_active_border
                    } else {
                        gpui::transparent_black()
                    })
                    .when(checked, |el| el.bg(w.option_active_background))
                    .when(!checked, |el| el.hover(|s| s.bg(w.option_hover)))
                    .accessible(gpui::Role::CheckBox, tip.clone())
                    .accessible_toggled(if checked {
                        gpui::Toggled::True
                    } else {
                        gpui::Toggled::False
                    })
                    .text_color(color)
                    .text_size(m.px(13.0))
                    .line_height(m.px(16.0))
                    .child(text)
                    .when(which == FindToggle::WholeWord, |el| {
                        el.child(div().absolute().left(m.px(1.0)).top(m.px(1.0)).child(glyph(
                            Glyph::WordBracket,
                            color,
                            m,
                            16.0,
                        )))
                    })
                    .on_click(move |_: &ClickEvent, window, cx| {
                        entity.update(cx, |editor, cx| editor.toggle_find(which, cx));
                        if let Some(field) = &field {
                            window.focus(&field.focus_handle(cx), cx);
                        }
                    }),
                id,
                Some(tip),
            )
        };

        let input =
            |id: SharedString, top: f32, field: Entity<TextField>, focused: bool, error: bool| {
                let border = if error {
                    w.error_border
                } else if focused {
                    w.focus_border
                } else {
                    gpui::transparent_black()
                };
                div()
                    .id(id)
                    .key_context(if top == FIND_TOP {
                        find_keys::QUERY
                    } else {
                        find_keys::REPLACE
                    })
                    .absolute()
                    .left(m.px(INPUT_LEFT))
                    .top(m.px(top))
                    .w(m.px(INPUT_WIDTH))
                    .h(m.px(INPUT_HEIGHT))
                    .bg(w.input_background)
                    .border(m.px(1.0))
                    .border_color(border)
                    .rounded(m.px(2.0))
                    .pl(m.px(4.0))
                    // The find input keeps room for its three toggles.
                    .pr(m.px(if top == FIND_TOP {
                        TOGGLES_WIDTH
                    } else {
                        TOGGLE + 6.0
                    }))
                    .pt(m.px(2.0))
                    .text_color(w.input_foreground)
                    .child(field)
            };

        let toggle_x = INPUT_LEFT + INPUT_WIDTH - 1.0 - 2.0 - 3.0 * TOGGLE - 2.0 * 2.0;
        let height = find.height();
        let replace_open = find.replace;
        let options = find.options;
        let preserve_case = find.preserve_case;
        let in_selection = find.scope.is_some();
        let invalid = find.invalid;

        let mut widget = div()
            .automation_id(self.part_id("find"))
            .occlude()
            .absolute()
            .top(m.px(4.0))
            .right(m.px(2.0 * self.style.vertical_scrollbar))
            .w(m.px(WIDTH))
            .h(m.px(height))
            .bg(w.background)
            .text_color(w.foreground)
            .font_family(crate::fonts(cx).ui.name.clone())
            .text_size(m.px(12.0))
            .accessible(gpui::Role::Dialog, labels.find_replace.clone())
            .key_context(find_keys::CONTEXT)
            .map(|el| Self::find_actions(el, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .absolute()
                    .left(m.px(0.0))
                    .top(m.px(0.0))
                    .w(m.px(2.0))
                    .h(m.px(height))
                    .bg(w.sash),
            )
            .child(titled(
                div()
                    .automation_id(self.part_id("find-toggle-replace"))
                    .absolute()
                    .left(m.px(5.0))
                    .top(m.px(4.0))
                    .w(m.px(18.0))
                    .h(m.px(height - 8.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(m.px(3.0))
                    .accessible(gpui::Role::Button, labels.toggle_replace.clone())
                    .accessible_expanded(replace_open)
                    .hover(|s| s.bg(w.toolbar_hover))
                    .child(glyph(
                        if replace_open {
                            Glyph::ChevronDown
                        } else {
                            Glyph::ChevronRight
                        },
                        w.icon,
                        m,
                        16.0,
                    ))
                    .on_click(cx.listener(|editor, _: &ClickEvent, _, cx| {
                        editor.find.replace = !editor.find.replace;
                        editor.set_zone(editor.find.height());
                        cx.notify();
                    })),
                self.part_id("find-toggle-replace"),
                Some(labels.toggle_replace.clone()),
            ))
            .child(input(
                self.part_id("find-box"),
                FIND_TOP,
                query.clone(),
                query_focused,
                invalid || no_results,
            ))
            .child(toggle(
                self.part_id("find-case"),
                labels.match_case.clone(),
                labels.match_case_glyph.clone(),
                options.match_case,
                toggle_x,
                FIND_TOP,
                FindToggle::MatchCase,
            ))
            .child(toggle(
                self.part_id("find-word"),
                labels.whole_word.clone(),
                labels.whole_word_glyph.clone(),
                options.whole_word,
                toggle_x + TOGGLE + 2.0,
                FIND_TOP,
                FindToggle::WholeWord,
            ))
            .child(toggle(
                self.part_id("find-regex"),
                labels.regex.clone(),
                labels.regex_glyph.clone(),
                options.regex,
                toggle_x + 2.0 * (TOGGLE + 2.0),
                FIND_TOP,
                FindToggle::Regex,
            ))
            .child(
                div()
                    .id(self.part_id("find-count"))
                    .absolute()
                    .left(m.px(INPUT_LEFT + INPUT_WIDTH + 5.0))
                    .top(m.px(FIND_TOP))
                    .h(m.px(INPUT_HEIGHT))
                    .min_w(m.px(67.0))
                    .flex()
                    .items_center()
                    .text_color(if no_results {
                        w.error_foreground
                    } else {
                        w.foreground
                    })
                    .accessible_name(count.clone())
                    .child(count),
            )
            .child(button(
                self.part_id("find-previous"),
                labels.previous.clone(),
                Glyph::ArrowUp,
                has_matches,
                331.0,
                FIND_TOP + 4.5,
                16.0,
                |editor, _, cx| editor.find_step(false, cx),
            ))
            .child(button(
                self.part_id("find-next"),
                labels.next.clone(),
                Glyph::ArrowDown,
                has_matches,
                350.0,
                FIND_TOP + 4.5,
                16.0,
                |editor, _, cx| editor.find_step(true, cx),
            ))
            .child({
                let entity = entity.clone();
                titled(
                    div()
                        .automation_id(self.part_id("find-in-selection"))
                        .absolute()
                        .left(m.px(368.0))
                        .top(m.px(FIND_TOP + 1.5))
                        .size(m.px(22.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(m.px(5.0))
                        .border(m.px(1.0))
                        .border_color(if in_selection {
                            w.option_active_border
                        } else {
                            gpui::transparent_black()
                        })
                        .when(in_selection, |el| el.bg(w.option_active_background))
                        .when(!in_selection, |el| el.hover(|s| s.bg(w.toolbar_hover)))
                        .accessible(gpui::Role::CheckBox, labels.in_selection.clone())
                        .accessible_toggled(if in_selection {
                            gpui::Toggled::True
                        } else {
                            gpui::Toggled::False
                        })
                        .child(glyph(
                            Glyph::Selection,
                            if in_selection {
                                w.option_active_foreground
                            } else {
                                w.icon
                            },
                            m,
                            16.0,
                        ))
                        .on_click(move |_: &ClickEvent, _, cx| {
                            entity.update(cx, |editor, cx| {
                                editor.toggle_find(FindToggle::InSelection, cx)
                            });
                        }),
                    self.part_id("find-in-selection"),
                    Some(labels.in_selection.clone()),
                )
            })
            .child(button(
                self.part_id("find-close"),
                labels.close.clone(),
                Glyph::Close,
                true,
                WIDTH - 4.0 - 16.0,
                5.0,
                16.0,
                |editor, window, cx| editor.close_find(window, cx),
            ));
        if replace_open {
            let editable = self.writable();
            widget = widget
                .child(input(
                    self.part_id("replace-box"),
                    REPLACE_TOP,
                    replace.clone(),
                    replace_focused,
                    false,
                ))
                .child(toggle(
                    self.part_id("replace-preserve-case"),
                    labels.preserve_case.clone(),
                    labels.preserve_case_glyph.clone(),
                    preserve_case,
                    toggle_x + 2.0 * (TOGGLE + 2.0),
                    REPLACE_TOP,
                    FindToggle::PreserveCase,
                ))
                .child(button(
                    self.part_id("replace-one"),
                    labels.replace_one.clone(),
                    Glyph::Replace,
                    has_matches && editable,
                    INPUT_LEFT + INPUT_WIDTH + 3.0,
                    REPLACE_TOP + 4.5,
                    16.0,
                    |editor, _, cx| editor.replace_one(cx),
                ))
                .child(button(
                    self.part_id("replace-all"),
                    labels.replace_all.clone(),
                    Glyph::ReplaceAll,
                    has_matches && editable,
                    INPUT_LEFT + INPUT_WIDTH + 22.0,
                    REPLACE_TOP + 4.5,
                    16.0,
                    |editor, _, cx| editor.replace_all(cx),
                ));
        }
        widget.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_state_counts_and_follows_edits() {
        let mut find = FindState {
            visible: true,
            query: "ab".into(),
            ..FindState::default()
        };
        find.refresh("ab xab AB", 1);
        assert_eq!(find.matches, vec![0..2, 4..6, 7..9]);
        let labels = EditorLabels::default();
        assert_eq!(find.count_label(Selection::new(4, 6), &labels), "2 of 3");
        assert_eq!(find.count_label(Selection::caret(1), &labels), "? of 3");
        find.options.match_case = true;
        find.options.whole_word = true;
        find.refresh("ab xab AB", 1);
        assert_eq!(find.matches, vec![0..2]);
        find.query = "(".into();
        find.options.regex = true;
        find.refresh("ab xab AB", 1);
        assert!(find.invalid);
        assert_eq!(find.count_label(Selection::caret(0), &labels), "No results");
        let slashed = EditorLabels {
            count: "{0}/{1}".into(),
            ..EditorLabels::default()
        };
        assert_eq!(slashed.count("?", "19999+"), "?/19999+");
        assert_eq!(slashed.count("{1}", "2"), "{1}/2");
        // A scope limits the matches and follows edits.
        find.query = "a".into();
        find.options = FindOptions::default();
        find.scope = Some(vec![3..6, 30..30]);
        find.refresh("ab xab AB", 2);
        assert_eq!(find.matches, vec![4..5]);
        find.follow(&[TextEdit {
            range: 0..0,
            text: "zz".into(),
            removed_utf16: 0,
        }]);
        assert_eq!(find.scope, Some(vec![5..8, 32..32]));
        assert_eq!(FindState::default().height(), 0.0);
        assert!(glyph_lines(Glyph::ReplaceAll).iter().all(|l| l.len() >= 2));
    }
}
