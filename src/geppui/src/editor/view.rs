//! The code editor view. [`CodeEditor`] is one view of a document shared with its other views
//! ([`CodeEditor::shared_view`]); it owns its selections and scroll and draws a line-number
//! gutter, the caret lines, the selections, syntax colours, blinking carets (steady with
//! reduced motion) and overlay scrollbars. Only visible lines are shaped and highlighted; a
//! line longer than [`LONG_LINE`] bytes is shaped around the visible columns only, so megabyte
//! documents and minified lines scroll smoothly. Keyboard input follows the default
//! Windows bindings; text and IME composition arrive through GPUI's platform input handler.
//!
//! Defaults:
//! - bracket pair colours, and the pair at (or around) an empty caret boxed 50 ms after a
//!   move while the view has the focus;
//! - folding: chevrons in the line decorations strip, shown while the gutter is hovered (the
//!   folded ones always), a `⋯` after a folded line, click and key commands, and motions
//!   that skip folded lines;
//! - the word at the caret and the selection's other occurrences highlighted, indentation
//!   guides, rounded selections with their whitespace shown;
//! - the overview ruler inside the vertical scrollbar (carets, bracket match, occurrences,
//!   find matches);
//! - box selection (Shift+Alt+drag, Ctrl+Shift+Alt+arrows);
//! - a per-view read-only mode ([`CodeEditor::set_read_only`]) and the "Cannot edit in
//!   read-only editor" message when typing into a read-only view or document.
//!
//! The host sizes the editor (it fills its parent), draws any frame or focus ring around it
//! and subscribes to [`CodeEditorEvent`].
use std::{
    cell::{Ref, RefCell},
    ops::Range,
    rc::Rc,
    time::Duration,
};

use gpui::{
    App, BorderStyle, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, DispatchPhase,
    Element, ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, Font, FontFallbacks, FontFeatures, FontStyle, FontWeight, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, InteractiveElement, IntoElement, KeyDownEvent, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PathBuilder, Pixels,
    Point, Render, ScrollEvent, ShapedLine, SharedString, StatefulInteractiveElement, Style,
    Styled, TextAlign, TextRun, UTF16Selection, UnderlineStyle, WeakEntity, Window, div, fill,
    outline, point, prelude::FluentBuilder, px, relative, size,
};

use super::brackets;
use super::column::{self, ColumnSelect, ColumnStep};
use super::folding::{FoldAction, Hidden};
use super::occurrences::{self, FindSearch};
use super::state::{
    Clip, Commands, Cursors, Document, Editing, EditorChange, Indent, Motion, Position, Selection,
    TextEdit,
};
use super::style::{EditorColors, EditorStyle};
use super::syntax::{Language, Token, TokenKind};
use super::words;
use crate::scroll::{bars_needed, thumb_geometry};

#[path = "find_widget.rs"]
mod find_widget;
#[path = "view_ids.rs"]
mod ids;
use crate::{Accessible, AutomationId, Metrics, appearance, metrics};
use find_widget::{FindState, FindToggle};

/// Caret blink phase, as the GeppUI text field.
const BLINK_MS: f64 = 500.0;
/// Lines longer than this many bytes are shaped only around the visible columns.
pub const LONG_LINE: usize = 4096;
/// Columns shaped beyond each side of the viewport on a long line.
const WINDOW_MARGIN: usize = 32;
/// Clipboard metadata of a whole line copied from an empty selection.
const LINE_CLIP: &str = "geppui-editor:whole-line";
/// Smallest scrollbar thumb, CSS pixels.
const MIN_THUMB: f32 = 20.0;
/// Selection sets kept for cursor undo (Ctrl+U).
const CURSOR_UNDO: usize = 50;
/// Bracket matching and word occurrences follow the caret after this many milliseconds
/// (50 ms).
const HIGHLIGHT_DELAY_MS: f64 = 50.0;
/// The folding chevrons fade in and out over this long (`transition: opacity 0.5s`).
const CHEVRON_FADE_MS: f64 = 500.0;
/// The read-only message fades in and out (`fadeIn 150ms`, `fadeOut 100ms`).
const MESSAGE_IN_MS: f64 = 150.0;
const MESSAGE_OUT_MS: f64 = 100.0;
/// The message when typing into a read-only editor (the editor stays in English).
pub const READ_ONLY_MESSAGE: &str = "Cannot edit in read-only editor";
/// Bracket matching runs for at most this many carets.
const BRACKET_CARETS: usize = 100;
/// The overview ruler's smallest mark and its caret marks, CSS pixels.
const RULER_MIN_MARK: f32 = 6.0;
const RULER_CARET: f32 = 2.0;

/// What the editor reports to its owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeEditorEvent {
    /// The text changed through this view (typing, deletion, clipboard, IME, undo, redo);
    /// see the change contract in [`super`].
    Changed(EditorChange),
    /// The selections or carets moved (including after a change, in any view).
    SelectionChanged,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Reveal {
    None,
    /// The primary caret.
    Caret,
    /// This offset (a caret just added).
    Offset(usize),
    /// Center this range vertically when it is outside the viewport.
    Center(usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Granularity {
    Character,
    Word,
    Line,
}

#[derive(Clone, Debug, PartialEq)]
enum Drag {
    Select {
        granularity: Granularity,
        origin: Range<usize>,
        /// The selection being dragged when others stay (Alt+drag), else all are replaced.
        index: Option<usize>,
    },
    /// A scrollbar thumb, grabbed this far from its start (window pixels).
    Thumb { vertical: bool, grab: Pixels },
    /// A box selection (Shift+Alt+drag) from a line and visible column.
    Column {
        from_line: usize,
        from_column: usize,
    },
}

/// Word occurrences: the version and word they were found for, and the matches.
type WordMatches = (u64, Range<usize>, Rc<Vec<Range<usize>>>);
/// Selection occurrences: what they were found for (version, selection, options and the
/// find widget's search) and the matches.
type SelectionMatches = (String, Rc<Vec<Range<usize>>>);

/// What a key does in a view that refuses edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadOnlyKey {
    /// Not an edit attempt (navigation, copy), or a command that is disabled without a
    /// message (its precondition is a writable editor: line moves, indentation, comments).
    Pass,
    /// Typing, Enter, Backspace, Delete and paste: "Cannot edit in read-only editor".
    Refuse,
    /// A cut: copies, then shows the message.
    CopyRefuse,
}

fn read_only_key(key: &str, control: bool, shift: bool, alt: bool) -> ReadOnlyKey {
    let ctrl = control && !alt;
    match key {
        "x" if ctrl && !shift => ReadOnlyKey::CopyRefuse,
        "delete" if shift && !control && !alt => ReadOnlyKey::CopyRefuse,
        "v" if ctrl && !shift => ReadOnlyKey::Refuse,
        "insert" if shift && !control && !alt => ReadOnlyKey::Refuse,
        // deleteLeft and deleteRight have no writable precondition; the word deletions do.
        "backspace" | "delete" if !alt && !control => ReadOnlyKey::Refuse,
        "enter" if !control && !alt => ReadOnlyKey::Refuse,
        _ => ReadOnlyKey::Pass,
    }
}

/// The read-only message: where it points and when it appeared (or began to fade out).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Message {
    at: usize,
    line: usize,
    shown: f64,
    closing: Option<f64>,
}

/// A fold toggle waiting for the mouse up on the same line: from the gutter chevron, or from
/// a click at the end of a folded line (its `⋯`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FoldClick {
    line: usize,
    chevron: bool,
}

/// A displayed substitute: a tab as spaces, a control character as its picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Substitute {
    /// Byte in the row's window of the line.
    at: usize,
    /// Byte length in the line and in the display text.
    source: usize,
    shown: usize,
}

/// The display text of a window of a line, and where its substitutes are.
fn display_text(line: &str, window: Range<usize>, tab: usize) -> (String, Vec<Substitute>) {
    let mut out = String::with_capacity(window.len());
    let mut substitutes = Vec::new();
    let mut visible = words::visible_column(line, window.start, tab);
    for (at, c) in line[window].char_indices() {
        let next = words::next_visible(c, visible, tab);
        if c == '\t' {
            let width = next - visible;
            substitutes.push(Substitute {
                at,
                source: 1,
                shown: width,
            });
            out.extend(std::iter::repeat_n(' ', width));
        } else if (c as u32) < 0x20 || c == '\u{7f}' {
            // Control Pictures: U+2400 + code, and U+2421 for DEL.
            let picture = if c == '\u{7f}' {
                '\u{2421}'
            } else {
                char::from_u32(0x2400 + c as u32).unwrap_or('?')
            };
            substitutes.push(Substitute {
                at,
                source: 1,
                shown: picture.len_utf8(),
            });
            out.push(picture);
        } else {
            out.push(c);
        }
        visible = next;
    }
    (out, substitutes)
}

/// The display byte of window byte `at`.
fn to_display(substitutes: &[Substitute], at: usize) -> usize {
    substitutes
        .iter()
        .take_while(|s| s.at < at)
        .fold(at, |d, s| d + s.shown - s.source)
}

/// The window byte of display byte `shown`; inside a substitute, its nearer side.
fn from_display(substitutes: &[Substitute], shown: usize) -> usize {
    let mut extra = 0usize;
    for s in substitutes {
        let start = s.at + extra;
        if shown <= start {
            break;
        }
        if shown < start + s.shown {
            return if (shown - start) * 2 <= s.shown {
                s.at
            } else {
                s.at + s.source
            };
        }
        extra += s.shown - s.source;
    }
    shown - extra
}

/// How a run of a row is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RunStyle {
    color: gpui::Hsla,
    bold: bool,
    italic: bool,
    underline: bool,
}

/// The styled segments of a row's window (line bytes): the tokens' colours, the bracket
/// pair colours (`brackets`: one-byte brackets as line bytes, sorted) and the IME
/// composition's underline, as `(window byte start, window byte end, style)`.
fn row_segments(
    window: &Range<usize>,
    tokens: &[Token],
    brackets: &[(usize, gpui::Hsla)],
    marked: Option<Range<usize>>,
    color: impl Fn(TokenKind) -> gpui::Hsla,
    text: gpui::Hsla,
) -> Vec<(usize, usize, RunStyle)> {
    let mut cuts = vec![window.start, window.end];
    for t in tokens {
        for at in [t.start as usize, t.end as usize] {
            if at > window.start && at < window.end {
                cuts.push(at);
            }
        }
    }
    for &(at, _) in brackets {
        for at in [at, at + 1] {
            if at > window.start && at < window.end {
                cuts.push(at);
            }
        }
    }
    if let Some(m) = &marked {
        for at in [m.start, m.end] {
            if at > window.start && at < window.end {
                cuts.push(at);
            }
        }
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut token = 0;
    let mut out: Vec<(usize, usize, RunStyle)> = Vec::with_capacity(cuts.len());
    for w in cuts.windows(2) {
        let (a, z) = (w[0], w[1]);
        while token < tokens.len() && (tokens[token].end as usize) <= a {
            token += 1;
        }
        let kind = tokens
            .get(token)
            .filter(|t| (t.start as usize) <= a)
            .map(|t| t.kind);
        let bracket = brackets
            .binary_search_by_key(&a, |b| b.0)
            .ok()
            .filter(|_| z == a + 1)
            .map(|i| brackets[i].1);
        let style = RunStyle {
            color: bracket.unwrap_or_else(|| kind.map_or(text, &color)),
            bold: kind == Some(TokenKind::Strong),
            italic: kind == Some(TokenKind::Emphasis),
            underline: marked.as_ref().is_some_and(|m| m.start <= a && z <= m.end),
        };
        match out.last_mut() {
            Some(last) if last.2 == style && last.1 == a => last.1 = z,
            _ => out.push((a, z, style)),
        }
    }
    out.into_iter()
        .map(|(a, z, s)| (a - window.start, z - window.start, s))
        .collect()
}

#[derive(Clone)]
struct Row {
    line: usize,
    /// The displayed row (lines minus the folded ones above).
    row: usize,
    /// The shaped byte range of the line.
    window: Range<usize>,
    /// X of the window start from the text origin.
    x0: Pixels,
    substitutes: Vec<Substitute>,
    shaped: ShapedLine,
    number: Option<ShapedLine>,
}

#[derive(Clone)]
struct Bar {
    vertical: bool,
    track: Bounds<Pixels>,
    thumb: Bounds<Pixels>,
    /// Scroll range, CSS pixels.
    max: f32,
}

/// The last layout: what mouse, IME and paint need.
#[derive(Clone)]
struct Frame {
    gutter: Bounds<Pixels>,
    /// The gutter's line decorations strip (the folding chevrons), right of the numbers.
    decorations: Bounds<Pixels>,
    /// Folded lines.
    hidden: Hidden,
    /// The `⋯` of each visible folded line (window bounds).
    placeholders: Vec<(usize, Bounds<Pixels>)>,
    /// The visible text area (scrollbars overlay its edges).
    text: Bounds<Pixels>,
    /// Where column 0 of line 0 lands.
    origin: Point<Pixels>,
    line_height: Pixels,
    advance: Pixels,
    rows: Vec<Row>,
    bars: Vec<Bar>,
    page_rows: usize,
    metrics: Metrics,
}

impl Frame {
    fn row(&self, line: usize) -> Option<&Row> {
        let first = self.rows.first()?.row;
        let row = self.rows.get(self.hidden.row(line).checked_sub(first)?)?;
        (row.line == line).then_some(row)
    }
    /// The top of `line`'s row (a folded line: its fold's first row).
    fn top(&self, line: usize) -> Pixels {
        self.origin.y + self.line_height * self.hidden.row(line) as f32
    }
    /// The line under window y `y` (clamped to the text's rows).
    fn line_at(&self, y: Pixels, lines: usize) -> Option<usize> {
        let dy = y - self.origin.y;
        if dy < px(0.0) {
            return None;
        }
        let row = (dy / self.line_height).floor() as usize;
        (row < self.hidden.rows(lines)).then(|| self.hidden.line(row))
    }
}

/// What the views of one document share.
pub(crate) struct Shared {
    pub(crate) doc: Document,
    views: Vec<WeakEntity<CodeEditor>>,
}

/// One view of a multi-line code editor. Create it with
/// `cx.new(|cx| CodeEditor::new("notes-editor", cx))`, and a second view of the same document
/// with `cx.new(|cx| CodeEditor::shared_view("notes-editor-2", &first, cx))`.
pub struct CodeEditor {
    /// The view's automation id; its parts' ids extend it ([`Self::part_id`]).
    id: SharedString,
    focus: FocusHandle,
    model: Rc<RefCell<Shared>>,
    cursors: Cursors,
    style: EditorStyle,
    label: Option<SharedString>,
    /// Scroll offset in CSS pixels, never negative.
    scroll: (f32, f32),
    reveal: Reveal,
    frame: Option<Frame>,
    drag: Option<Drag>,
    /// The last pointer position while dragging a selection (for edge autoscroll).
    pointer: Option<Point<Pixels>>,
    blink_from: f64,
    focused: bool,
    /// A whole line this editor copied, for platforms without clipboard metadata.
    line_clip: Option<String>,
    /// The parts of this editor's last multi-cursor copy, with their joined text.
    multi_clip: Option<(String, Vec<String>)>,
    /// Earlier selection sets while the text stayed (Ctrl+U), the last one on top.
    cursor_undo: Vec<Vec<Selection>>,
    /// The version and selections cursor undo last saw.
    recorded: (u64, Vec<Selection>),
    /// Ctrl+D began on a caret: further presses match whole words with their case.
    word_occurrences: bool,
    /// Space above the first line in CSS pixels (the find widget's zone).
    zone: f32,
    find: FindState,
    /// This view refuses edits; the document's own mode applies as well.
    read_only: bool,
    /// "Cannot edit in read-only editor", while shown.
    message: Option<Message>,
    /// When the selections or the text last changed (bracket matching follows 50 ms later).
    changed_at: f64,
    /// When the caret last moved by navigation (word occurrences follow 50 ms later); `None`
    /// after typing, which clears them.
    explicit_at: Option<f64>,
    /// The last word occurrences: the version and word they were found for.
    occurrences: Option<WordMatches>,
    /// The last selection occurrences: version, text, match case and whole word.
    selection_matches: Option<SelectionMatches>,
    /// Ctrl+K was pressed: the next key completes the chord.
    chord: bool,
    /// The box selection the keyboard extends (cleared by other selection changes).
    column: Option<ColumnSelect>,
    /// The gutter is hovered, since when, and the chevrons' opacity at that moment.
    gutter_hover: (bool, f64, f32),
    fold_click: Option<FoldClick>,
    /// The focus is inside this view (its text or its find widget).
    focus_within: bool,
    /// The appearance's reduced motion, as last rendered.
    reduced_motion: bool,
    /// A pending repaint (clock milliseconds).
    wake: Option<f64>,
}

impl EventEmitter<CodeEditorEvent> for CodeEditor {}

impl Focusable for CodeEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CodeEditor {
    /// A view of a new, empty document.
    /// A view of a new, empty document; `id` is its automation id, unique in the window.
    pub fn new(id: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        let model = Rc::new(RefCell::new(Shared {
            doc: Document::default(),
            views: vec![cx.weak_entity()],
        }));
        Self::with_model(id.into(), model, cx)
    }

    /// Another view of `source`'s document: it shares the text, history, versions, editing
    /// mode, indentation and language, and starts with `source`'s style, label, selections
    /// and scroll.
    /// `id` is the new view's automation id, unique in the window.
    pub fn shared_view(
        id: impl Into<SharedString>,
        source: &Entity<CodeEditor>,
        cx: &mut Context<Self>,
    ) -> Self {
        let source = source.read(cx);
        let model = source.model.clone();
        let (style, label, cursors, scroll) = (
            source.style.clone(),
            source.label.clone(),
            source.cursors.clone(),
            source.scroll,
        );
        model.borrow_mut().views.push(cx.weak_entity());
        let mut view = Self::with_model(id.into(), model, cx);
        view.style = style;
        view.label = label;
        view.cursors = cursors;
        view.scroll = scroll;
        view.recorded.1 = view.cursors.all().to_vec();
        view
    }

    fn with_model(id: SharedString, model: Rc<RefCell<Shared>>, cx: &mut Context<Self>) -> Self {
        // A cheap 2Hz repaint while focused keeps the caret blinking.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(BLINK_MS as u64))
                    .await;
                let alive = this.update(cx, |editor, cx| {
                    if editor.focused && !appearance(cx).reduced_motion {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        let version = model.borrow().doc.version();
        Self {
            id,
            focus: cx.focus_handle(),
            model,
            cursors: Cursors::default(),
            style: EditorStyle::default(),
            label: None,
            scroll: (0.0, 0.0),
            reveal: Reveal::None,
            frame: None,
            drag: None,
            pointer: None,
            blink_from: 0.0,
            focused: false,
            line_clip: None,
            multi_clip: None,
            cursor_undo: Vec::new(),
            recorded: (version, vec![Selection::caret(0)]),
            word_occurrences: false,
            zone: 0.0,
            find: FindState::default(),
            read_only: false,
            message: None,
            changed_at: 0.0,
            explicit_at: None,
            occurrences: None,
            selection_matches: None,
            chord: false,
            column: None,
            gutter_hover: (false, 0.0, 0.0),
            fold_click: None,
            focus_within: false,
            reduced_motion: false,
            wake: None,
        }
    }

    pub fn style(&self) -> &EditorStyle {
        &self.style
    }
    /// This view's style (each view has its own).
    pub fn set_style(&mut self, style: EditorStyle, cx: &mut Context<Self>) {
        self.style = style;
        cx.notify();
    }

    /// The shared document (text, history, versions, language).
    pub fn document(&self) -> Ref<'_, Document> {
        Ref::map(self.model.borrow(), |s| &s.doc)
    }
    /// This view's selections.
    pub fn cursors(&self) -> &Cursors {
        &self.cursors
    }
    /// The text (LF line breaks).
    pub fn text(&self) -> Ref<'_, str> {
        Ref::map(self.model.borrow(), |s| s.doc.text())
    }
    /// Whether `other` shows the same document.
    pub fn shares_document_with(&self, other: &CodeEditor) -> bool {
        Rc::ptr_eq(&self.model, &other.model)
    }

    /// Replaces the document programmatically (no [`CodeEditorEvent::Changed`]): the history
    /// clears, every view's caret goes to the start and every view scrolls to the top. The
    /// indentation is detected from the text, falling back to four spaces.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        {
            let mut shared = self.model.borrow_mut();
            shared.doc.set_text(text);
            let indent = super::state::detect_indent(shared.doc.text(), Indent::default());
            shared.doc.set_indent(indent);
        }
        self.reset_view(cx);
        self.for_other_views(cx, |view, cx| view.reset_view(cx));
    }

    fn reset_view(&mut self, cx: &mut Context<Self>) {
        self.cursors = Cursors::default();
        self.find.scope = None;
        self.message = None;
        self.column = None;
        self.explicit_at = None;
        self.chord = false;
        self.scroll = (0.0, 0.0);
        self.reveal = Reveal::None;
        self.drag = None;
        self.cursor_undo.clear();
        self.recorded = (
            self.model.borrow().doc.version(),
            self.cursors.all().to_vec(),
        );
        cx.emit(CodeEditorEvent::SelectionChanged);
        cx.notify();
    }

    /// The primary selection.
    pub fn selection(&self) -> Selection {
        self.cursors.primary()
    }
    /// Every selection, the primary one first.
    pub fn selections(&self) -> &[Selection] {
        self.cursors.all()
    }
    /// Selects `anchor..head` (byte offsets) as the only selection and reveals the caret.
    pub fn set_selection(&mut self, anchor: usize, head: usize, cx: &mut Context<Self>) {
        self.run(|c| c.set_selection(anchor, head));
        self.moved(true, cx);
    }
    /// Sets several selections (the primary one first) and reveals the primary caret.
    pub fn set_selections(&mut self, selections: Vec<Selection>, cx: &mut Context<Self>) {
        self.run(|c| c.set_selections(selections));
        self.moved(true, cx);
    }
    /// The primary selection as UTF-16 offsets `(anchor, head)`.
    pub fn selection_utf16(&self) -> (usize, usize) {
        let s = self.cursors.primary();
        let shared = self.model.borrow();
        let b = shared.doc.buffer();
        (b.to_utf16(s.anchor), b.to_utf16(s.head))
    }
    /// Selects UTF-16 offsets `anchor..head` (a stored view state).
    pub fn set_selection_utf16(&mut self, anchor: usize, head: usize, cx: &mut Context<Self>) {
        let (anchor, head) = {
            let shared = self.model.borrow();
            let b = shared.doc.buffer();
            (b.from_utf16(anchor), b.from_utf16(head))
        };
        self.set_selection(anchor, head, cx);
    }
    /// The primary caret's line and UTF-16 column, both 1-based (the status bar's `Ln, Col`).
    pub fn cursor_position(&self) -> Position {
        self.model
            .borrow()
            .doc
            .position_of(self.cursors.primary().head)
    }
    pub fn editing(&self) -> Editing {
        self.model.borrow().doc.editing()
    }
    /// Whether this view refuses edits on its own (see [`CodeEditor::set_read_only`]).
    pub fn read_only(&self) -> bool {
        self.read_only
    }
    /// Makes this view read-only (or not) without touching the shared document: the other
    /// views of the document keep editing. The view stays selectable, scrollable and
    /// copyable; typing shows "Cannot edit in read-only editor" and undo and redo do nothing.
    pub fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        if self.read_only != read_only {
            self.read_only = read_only;
            if read_only {
                let after = self.cursors.all().to_vec();
                self.model.borrow_mut().doc.finish_composition(Some(after));
            }
            cx.notify();
        }
    }
    /// Whether edits are accepted here (the document's mode and this view's).
    fn writable(&self) -> bool {
        !self.read_only && self.editing() == Editing::Enabled
    }
    /// Whether undo and redo run here.
    fn can_history(&self) -> bool {
        !self.read_only && self.editing() != Editing::ReadOnly
    }
    /// Whether the read-only message is showing (not fading out).
    pub fn is_read_only_message_shown(&self) -> bool {
        self.message.is_some_and(|m| m.closing.is_none())
    }
    /// Runs a fold command at the selections (Ctrl+Shift+[, Ctrl+Shift+], Ctrl+K chords).
    pub fn fold(&mut self, action: FoldAction, cx: &mut Context<Self>) {
        let before = self.cursors.all().to_vec();
        if self.run(|c| c.fold_action(action)) {
            if self.cursors.all() != before.as_slice() {
                self.moved(true, cx);
            }
            cx.notify();
        }
    }
    /// The collapsed regions of this view as `(first, last)` 0-based lines.
    pub fn folded_lines(&self) -> Vec<(usize, usize)> {
        let shared = self.model.borrow();
        self.cursors.folds().lines(shared.doc.buffer())
    }
    /// Locks or unlocks editing of the document in every view ([`Editing::HistoryOnly`]
    /// keeps undo and redo).
    pub fn set_editing(&mut self, editing: Editing, cx: &mut Context<Self>) {
        self.model.borrow_mut().doc.set_editing(editing);
        cx.notify();
        self.for_other_views(cx, |_, cx| cx.notify());
    }
    pub fn indent(&self) -> Indent {
        self.model.borrow().doc.indent()
    }
    pub fn set_indent(&mut self, indent: Indent, cx: &mut Context<Self>) {
        self.model.borrow_mut().doc.set_indent(indent);
        cx.notify();
        self.for_other_views(cx, |_, cx| cx.notify());
    }
    pub fn language(&self) -> Language {
        self.model.borrow().doc.language()
    }
    /// The highlighting and comment language of the document in every view; [`Language::from_id`] maps language ids.
    pub fn set_language(&mut self, language: Language, cx: &mut Context<Self>) {
        self.model.borrow_mut().doc.set_language(language);
        cx.notify();
        self.for_other_views(cx, |_, cx| cx.notify());
    }
    /// Keeps at most `steps` undo steps and `bytes` of their text.
    pub fn set_history_limits(&mut self, steps: usize, bytes: usize) {
        self.model
            .borrow_mut()
            .doc
            .history_mut()
            .set_limits(steps, bytes);
    }
    /// Forgets the redo steps (a refused change the host undid must not come back).
    pub fn clear_redo(&mut self) {
        self.model.borrow_mut().doc.history_mut().clear_redo();
    }
    pub fn version(&self) -> u64 {
        self.model.borrow().doc.version()
    }
    pub fn alternative_version(&self) -> u64 {
        self.model.borrow().doc.alternative_version()
    }
    pub fn can_undo(&self) -> bool {
        self.model.borrow().doc.can_undo()
    }
    pub fn can_redo(&self) -> bool {
        self.model.borrow().doc.can_redo()
    }
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        self.edit(cx, |c| c.undo());
    }
    pub fn redo(&mut self, cx: &mut Context<Self>) {
        self.edit(cx, |c| c.redo());
    }
    /// Replaces `range` as one undoable step (a host's replace or format).
    pub fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        self.edit(cx, |c| c.replace(range, text));
    }
    /// The scroll offset `(left, top)` in CSS pixels.
    pub fn scroll_offset(&self) -> (f32, f32) {
        self.scroll
    }
    /// Scrolls to `(left, top)` CSS pixels (clamped at the next layout).
    pub fn set_scroll_offset(&mut self, offset: (f32, f32), cx: &mut Context<Self>) {
        self.scroll = (offset.0.max(0.0), offset.1.max(0.0));
        self.reveal = Reveal::None;
        cx.notify();
    }
    /// Selects `range` and centers it when it is outside the viewport (a search match).
    pub fn reveal_range(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.run(|c| c.set_selection(range.start, range.end));
        self.reveal = Reveal::Center(range.start, range.end);
        self.moved(false, cx);
    }
    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    // ---- plumbing ---------------------------------------------------------------------------

    /// Runs `f` over the shared document and this view's selections.
    fn run<R>(&mut self, f: impl FnOnce(&mut Commands) -> R) -> R {
        let model = self.model.clone();
        let mut shared = model.borrow_mut();
        let mut commands = Commands {
            doc: &mut shared.doc,
            cur: &mut self.cursors,
        };
        f(&mut commands)
    }

    /// Calls `f` on every other live view of the document.
    fn for_other_views(
        &mut self,
        cx: &mut Context<Self>,
        mut f: impl FnMut(&mut CodeEditor, &mut Context<CodeEditor>),
    ) {
        let me = cx.entity_id();
        let views = {
            let mut shared = self.model.borrow_mut();
            shared.views.retain(|v| v.upgrade().is_some());
            shared.views.clone()
        };
        for view in views {
            if view.entity_id() != me {
                let _ = view.update(cx, |view, cx| f(view, cx));
            }
        }
    }

    /// Another view changed the text: the selections move through its edits.
    fn follow(&mut self, edits: &[TextEdit], cx: &mut Context<Self>) {
        let before = self.cursors.all().to_vec();
        {
            let shared = self.model.borrow();
            self.cursors.transform(edits, shared.doc.buffer());
        }
        self.find.follow(edits);
        self.cursor_undo.clear();
        self.recorded = (
            self.model.borrow().doc.version(),
            self.cursors.all().to_vec(),
        );
        let now = appearance(cx).clock.now();
        self.changed_at = now;
        self.explicit_at = None;
        if self.cursors.all() != before.as_slice() {
            self.close_message(now);
            self.column = None;
            cx.emit(CodeEditorEvent::SelectionChanged);
        }
        cx.notify();
    }

    /// Shows "Cannot edit in read-only editor" above the primary caret after a refused edit.
    fn refuse_edit(&mut self, cx: &mut Context<Self>) {
        let head = self.cursors.primary().head;
        let line = self.model.borrow().doc.buffer().line_of(head);
        self.message = Some(Message {
            at: head,
            line,
            shown: appearance(cx).clock.now(),
            closing: None,
        });
        self.reveal = Reveal::Center(head, head);
        cx.notify();
    }

    /// Starts the read-only message's fade-out.
    fn close_message(&mut self, now: f64) {
        if let Some(m) = &mut self.message
            && m.closing.is_none()
        {
            m.closing = Some(now);
        }
    }

    /// Repaints at clock time `at` (a delayed highlight); one timer per pending time.
    fn wake_at(&mut self, at: f64, cx: &mut Context<Self>) {
        if self.wake.is_some_and(|w| w <= at) {
            return;
        }
        self.wake = Some(at);
        let delay = (at - appearance(cx).clock.now()).max(1.0);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay.ceil() as u64))
                .await;
            let _ = this.update(cx, |editor, cx| {
                if editor.wake == Some(at) {
                    editor.wake = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn touch(&mut self, cx: &mut Context<Self>) {
        self.blink_from = appearance(cx).clock.now();
        cx.notify();
    }

    /// After a caret or selection move (or a change): folds hiding a caret open, the
    /// read-only message closes and the highlights restart their delay.
    fn moved(&mut self, reveal: bool, cx: &mut Context<Self>) {
        if reveal {
            self.reveal = Reveal::Caret;
        }
        self.word_occurrences = false;
        self.run(|c| c.reveal_folds());
        let now = appearance(cx).clock.now();
        self.changed_at = now;
        self.explicit_at = Some(now);
        self.column = None;
        self.close_message(now);
        self.record_cursors();
        self.touch(cx);
        cx.emit(CodeEditorEvent::SelectionChanged);
    }

    /// Cursor undo keeps the selections before each move while the text stays.
    fn record_cursors(&mut self) {
        let version = self.model.borrow().doc.version();
        if version != self.recorded.0 {
            self.cursor_undo.clear();
        } else if self.cursors.all() != self.recorded.1.as_slice() {
            let previous = std::mem::take(&mut self.recorded.1);
            if self.cursor_undo.last() != Some(&previous) {
                self.cursor_undo.push(previous);
                if self.cursor_undo.len() > CURSOR_UNDO {
                    self.cursor_undo.remove(0);
                }
            }
        }
        self.recorded = (version, self.cursors.all().to_vec());
    }

    /// Runs an editing command: a change is reported once, from this view, and the other
    /// views follow it.
    fn edit(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Commands) -> Option<EditorChange>,
    ) {
        let before = self.cursors.all().to_vec();
        match self.run(f) {
            Some(change) => {
                let edits = change.edits.clone();
                self.find.follow(&edits);
                self.for_other_views(cx, |view, cx| view.follow(&edits, cx));
                cx.emit(CodeEditorEvent::Changed(change));
                self.moved(true, cx);
                // Typing is not navigation: the word occurrences clear until the next move.
                self.explicit_at = None;
            }
            None if self.cursors.all() != before.as_slice() => self.moved(true, cx),
            None => {
                self.reveal = Reveal::Caret;
                self.touch(cx);
            }
        }
    }

    /// Runs a selection command; `reveal` scrolls to the primary caret when it moved.
    fn select(
        &mut self,
        cx: &mut Context<Self>,
        reveal: bool,
        f: impl FnOnce(&mut Commands) -> bool,
    ) {
        if self.run(f) {
            self.moved(reveal, cx);
        } else {
            if reveal {
                self.reveal = Reveal::Caret;
            }
            self.touch(cx);
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let clip = Commands::copy_of(&self.model.borrow().doc, &self.cursors);
        self.write_clip(clip, cx);
    }

    fn write_clip(&mut self, clip: Clip, cx: &mut Context<Self>) {
        self.multi_clip = (!clip.parts.is_empty()).then(|| (clip.text.clone(), clip.parts.clone()));
        let item = if clip.whole_line {
            self.line_clip = Some(clip.text.clone());
            ClipboardItem::new_string_with_metadata(clip.text, LINE_CLIP.to_owned())
        } else {
            self.line_clip = None;
            ClipboardItem::new_string(clip.text)
        };
        cx.write_to_clipboard(item);
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let Some(text) = item.text() else {
            return;
        };
        let whole_line = item.metadata().is_some_and(|m| m == LINE_CLIP)
            || self.line_clip.as_deref() == Some(text.as_str());
        let parts = self
            .multi_clip
            .as_ref()
            .filter(|(joined, _)| *joined == text)
            .map(|(_, parts)| parts.clone())
            .unwrap_or_default();
        let clip = Clip {
            text,
            whole_line,
            parts,
        };
        self.edit(cx, |c| c.paste(&clip));
    }

    fn scroll_lines(&mut self, lines: f32, cx: &mut Context<Self>) {
        self.scroll.1 = (self.scroll.1 + lines * self.style.line_height).max(0.0);
        self.reveal = Reveal::None;
        cx.notify();
    }

    /// Ctrl+U: back to the selections before the last cursor move.
    fn cursor_undo(&mut self, cx: &mut Context<Self>) {
        let version = self.model.borrow().doc.version();
        if version != self.recorded.0 {
            self.cursor_undo.clear();
        }
        let Some(previous) = self.cursor_undo.pop() else {
            return;
        };
        self.run(|c| c.set_selections(previous));
        self.recorded = (version, self.cursors.all().to_vec());
        self.reveal = Reveal::Caret;
        self.touch(cx);
        cx.emit(CodeEditorEvent::SelectionChanged);
    }

    /// Ctrl+D: the word at empty carets, then the next occurrence of the primary text.
    fn add_next_occurrence(&mut self, cx: &mut Context<Self>) {
        let session = self.word_occurrences;
        let single_caret = self.cursors.len() == 1 && self.cursors.primary().is_empty();
        let options = self.find.options;
        let (match_case, whole_word) = if session {
            (true, true)
        } else {
            (options.match_case, options.whole_word)
        };
        let found = self.run(|c| c.add_next_occurrence(match_case, whole_word));
        if let Some(range) = found {
            self.moved(false, cx);
            self.reveal = Reveal::Center(range.start, range.end);
        }
        self.word_occurrences = session || single_caret;
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Keys of other focused elements inside the editor (its find widget) are theirs.
        if !self.focus.is_focused(window) {
            return;
        }
        // While the IME composes, its keys are its own.
        if self.model.borrow().doc.composing() {
            return;
        }
        let k = &event.keystroke;
        let control = k.modifiers.control || k.modifiers.platform;
        let (shift, alt) = (k.modifiers.shift, k.modifiers.alt);
        let ctrl = control && !alt;
        let editable = self.writable();
        let history = self.can_history();
        let page = self.frame.as_ref().map_or(1, |f| f.page_rows);
        let key = k.key.as_str();
        // The second key of a Ctrl+K chord; any other key ends the chord.
        if self.chord {
            self.chord = false;
            let action = match key {
                "0" if ctrl => Some(FoldAction::FoldAll),
                "j" if ctrl => Some(FoldAction::UnfoldAll),
                "l" if ctrl => Some(FoldAction::Toggle),
                "[" if ctrl => Some(FoldAction::FoldRecursively),
                "]" if ctrl => Some(FoldAction::UnfoldRecursively),
                _ => None,
            };
            if let Some(action) = action {
                self.fold(action, cx);
            }
            cx.stop_propagation();
            return;
        }
        if !editable {
            let outcome = read_only_key(key, control, shift, alt);
            if outcome == ReadOnlyKey::CopyRefuse {
                self.copy(cx);
            }
            if outcome != ReadOnlyKey::Pass {
                self.refuse_edit(cx);
                cx.stop_propagation();
                return;
            }
        }
        let handled = match key {
            "escape" if self.is_read_only_message_shown() => {
                self.close_message(appearance(cx).clock.now());
                cx.notify();
                true
            }
            "k" if ctrl && !shift => {
                self.chord = true;
                true
            }
            // Ctrl+Shift+[ and Ctrl+Shift+] (GPUI reports the shifted characters).
            "{" if ctrl => {
                self.fold(FoldAction::Fold, cx);
                true
            }
            "[" if ctrl && shift => {
                self.fold(FoldAction::Fold, cx);
                true
            }
            "}" if ctrl => {
                self.fold(FoldAction::Unfold, cx);
                true
            }
            "]" if ctrl && shift => {
                self.fold(FoldAction::Unfold, cx);
                true
            }
            "left" | "right" | "up" | "down" | "pageup" | "pagedown" if control && shift && alt => {
                let step = match key {
                    "left" => ColumnStep::Left,
                    "right" => ColumnStep::Right,
                    "up" => ColumnStep::Up(1),
                    "down" => ColumnStep::Down(1),
                    "pageup" => ColumnStep::Up(page),
                    _ => ColumnStep::Down(page),
                };
                self.column_step(step, cx);
                true
            }
            "left" if !alt => {
                let motion = if ctrl { Motion::WordLeft } else { Motion::Left };
                self.select(cx, true, |c| c.move_caret(motion, shift));
                true
            }
            "right" if !alt => {
                let motion = if ctrl {
                    Motion::WordRight
                } else {
                    Motion::Right
                };
                self.select(cx, true, |c| c.move_caret(motion, shift));
                true
            }
            "up" | "down" if control && alt && !shift => {
                let down = k.key == "down";
                if let Some(offset) = self.run(|c| c.add_cursor_vertical(down)) {
                    self.moved(false, cx);
                    self.reveal = Reveal::Offset(offset);
                }
                true
            }
            "up" | "down" if alt && !control && editable => {
                let down = k.key == "down";
                if shift {
                    self.edit(cx, |c| c.copy_lines(down));
                } else {
                    self.edit(cx, |c| c.move_lines(down));
                }
                true
            }
            "up" if ctrl && !shift => {
                self.scroll_lines(-1.0, cx);
                true
            }
            "down" if ctrl && !shift => {
                self.scroll_lines(1.0, cx);
                true
            }
            "up" if !alt => {
                self.select(cx, true, |c| c.move_caret(Motion::Up, shift));
                true
            }
            "down" if !alt => {
                self.select(cx, true, |c| c.move_caret(Motion::Down, shift));
                true
            }
            "home" => {
                let motion = if ctrl {
                    Motion::DocStart
                } else {
                    Motion::LineStart
                };
                self.select(cx, true, |c| c.move_caret(motion, shift));
                true
            }
            "end" => {
                let motion = if ctrl {
                    Motion::DocEnd
                } else {
                    Motion::LineEnd
                };
                self.select(cx, true, |c| c.move_caret(motion, shift));
                true
            }
            "pageup" if !ctrl => {
                self.scroll.1 = (self.scroll.1 - page as f32 * self.style.line_height).max(0.0);
                self.select(cx, true, |c| c.move_caret(Motion::PageUp(page), shift));
                true
            }
            "pagedown" if !ctrl => {
                self.scroll.1 += page as f32 * self.style.line_height;
                self.select(cx, true, |c| c.move_caret(Motion::PageDown(page), shift));
                true
            }
            "a" if ctrl && !shift => {
                self.select(cx, false, |c| c.select_all());
                true
            }
            "a" if shift && alt && !control => {
                if editable {
                    self.edit(cx, |c| c.toggle_block_comment());
                }
                true
            }
            "c" | "insert" if ctrl && !shift => {
                self.copy(cx);
                true
            }
            "x" if ctrl && !shift && editable => {
                let (clip, change) = self.run(|c| c.cut());
                self.write_clip(clip, cx);
                self.edit(cx, |_| change);
                true
            }
            "delete" if shift && !ctrl && !alt && editable => {
                let (clip, change) = self.run(|c| c.cut());
                self.write_clip(clip, cx);
                self.edit(cx, |_| change);
                true
            }
            "v" if ctrl && !shift && editable => {
                self.paste(cx);
                true
            }
            "insert" if shift && !ctrl && editable => {
                self.paste(cx);
                true
            }
            "z" if ctrl && !shift && history => {
                self.undo(cx);
                true
            }
            "y" if ctrl && !shift && history => {
                self.redo(cx);
                true
            }
            "z" if ctrl && shift && history => {
                self.redo(cx);
                true
            }
            "backspace" if editable && !alt => {
                self.edit(cx, |c| c.backspace(ctrl));
                true
            }
            "delete" if editable && !alt && !shift => {
                self.edit(cx, |c| c.delete(ctrl));
                true
            }
            "enter" if editable && ctrl => {
                self.edit(cx, |c| c.insert_line(!shift));
                true
            }
            "enter" if editable && !control && !alt => {
                self.edit(cx, |c| c.newline());
                true
            }
            "tab" if editable && !control && !alt => {
                if shift {
                    self.edit(cx, |c| c.outdent());
                } else {
                    self.edit(cx, |c| c.tab());
                }
                true
            }
            "k" if ctrl && shift && editable => {
                self.edit(cx, |c| c.delete_lines());
                true
            }
            "l" if ctrl && !shift => {
                self.select(cx, true, |c| c.expand_line_selection());
                true
            }
            "l" if ctrl && shift => {
                let options = self.find.options;
                self.select(cx, true, |c| {
                    c.select_all_occurrences(options.match_case, options.whole_word)
                });
                true
            }
            "f" if ctrl && !shift => {
                self.open_find(false, true, window, cx);
                true
            }
            "h" if ctrl && !shift => {
                self.open_find(true, true, window, cx);
                true
            }
            "f3" if !control && !alt => {
                if !self.find.visible {
                    self.open_find(false, false, window, cx);
                }
                self.find_step(!shift, cx);
                true
            }
            "escape" if self.find.visible => {
                self.close_find(window, cx);
                true
            }
            "enter" if alt && !control && self.find.visible => {
                self.select_all_matches(window, cx);
                true
            }
            "c" | "w" | "r" | "l" | "p" if alt && !control && self.find.visible => {
                let toggle = match k.key.as_str() {
                    "c" => FindToggle::MatchCase,
                    "w" => FindToggle::WholeWord,
                    "r" => FindToggle::Regex,
                    "p" => FindToggle::PreserveCase,
                    _ => FindToggle::InSelection,
                };
                self.toggle_find(toggle, cx);
                true
            }
            "]" if ctrl && !shift && editable => {
                self.edit(cx, |c| c.indent_lines());
                true
            }
            "[" if ctrl && !shift && editable => {
                self.edit(cx, |c| c.outdent_lines());
                true
            }
            "/" if ctrl && editable => {
                self.edit(cx, |c| c.toggle_line_comment());
                true
            }
            "d" if ctrl && !shift => {
                self.add_next_occurrence(cx);
                true
            }
            "u" if ctrl && !shift => {
                self.cursor_undo(cx);
                true
            }
            "escape" if self.cursors.is_multiple() => {
                self.select(cx, true, |c| c.keep_primary());
                true
            }
            "escape" if !self.cursors.primary().is_empty() => {
                let head = self.cursors.primary().head;
                self.select(cx, false, |c| c.set_selection(head, head));
                true
            }
            _ => false,
        };
        if handled {
            cx.stop_propagation();
        }
    }

    /// The line and visible column of `offset`.
    fn line_column(doc: &Document, offset: usize) -> (usize, usize) {
        let b = doc.buffer();
        let p = b.point(offset);
        (
            p.line,
            words::visible_column(b.line(p.line), p.column, doc.indent().size),
        )
    }

    /// Ctrl+Shift+Alt+arrows: extends the box selection, starting from the primary
    /// selection's anchor and caret.
    fn column_step(&mut self, step: ColumnStep, cx: &mut Context<Self>) {
        let (next, sels, reveal) = {
            let shared = self.model.borrow();
            let doc = &shared.doc;
            let primary = self.cursors.primary();
            let data = self.column.unwrap_or_else(|| {
                let (from_line, from_column) = Self::line_column(doc, primary.anchor);
                let (to_line, to_column) = Self::line_column(doc, primary.head);
                ColumnSelect {
                    from_line,
                    from_column,
                    to_line,
                    to_column,
                }
            });
            let b = doc.buffer();
            let tab = doc.indent().size;
            let hidden = self.cursors.folds().hidden(b);
            let next = column::step(b, &hidden, tab, data, step);
            let sels = column::column_select(b, &hidden, tab, next);
            let reveal = sels.last().map(|s| s.head);
            (next, sels, reveal)
        };
        self.run(|c| c.set_selections(sels));
        self.moved(false, cx);
        if let Some(at) = reveal {
            self.reveal = Reveal::Offset(at);
        }
        self.column = Some(next);
    }

    /// The offset under a window position (clamped to the text).
    fn offset_at(&self, doc: &Document, frame: &Frame, position: Point<Pixels>) -> usize {
        let b = doc.buffer();
        if position.y < frame.origin.y {
            return 0;
        }
        let Some(line) = frame.line_at(position.y, b.line_count()) else {
            return b.len();
        };
        let x = position.x - frame.origin.x;
        let text = b.line(line);
        let start = b.line_start(line);
        let tab = doc.indent().size;
        if let Some(row) = frame.row(line) {
            let width = row.shaped.width();
            if x >= row.x0 && (x <= row.x0 + width || row.window.end == text.len()) {
                let shown = row.shaped.closest_index_for_x(x - row.x0);
                let column = row.window.start + from_display(&row.substitutes, shown);
                return b.clip(start + column.min(text.len()));
            }
        }
        let visible = (x / frame.advance).round().max(0.0) as usize;
        start + words::column_for_visible(text, visible, tab)
    }

    /// The line and pointer column under a window position (whole
    /// advances from the text origin, past the line end too) for a box selection.
    fn column_at(doc: &Document, frame: &Frame, position: Point<Pixels>) -> (usize, usize) {
        let b = doc.buffer();
        let line = if position.y < frame.origin.y {
            0
        } else {
            frame
                .line_at(position.y, b.line_count())
                .unwrap_or_else(|| frame.hidden.line(frame.hidden.rows(b.line_count()) - 1))
        };
        let x = position.x - frame.origin.x;
        (line, (x / frame.advance).round().max(0.0) as usize)
    }

    /// X of `offset` from the text origin.
    fn x_for(doc: &Document, frame: &Frame, offset: usize) -> Pixels {
        let b = doc.buffer();
        let p = b.point(offset);
        if let Some(row) = frame.row(p.line)
            && p.column >= row.window.start
            && p.column <= row.window.end
        {
            let shown = to_display(&row.substitutes, p.column - row.window.start);
            return row.x0 + row.shaped.x_for_index(shown);
        }
        let tab = doc.indent().size;
        frame.advance * words::visible_column(b.line(p.line), p.column, tab) as f32
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(frame) = self.frame.clone() else {
            return;
        };
        // The line decorations strip holds the folding chevrons: a click there neither moves
        // the caret nor takes the focus, it toggles a fold on mouse up.
        if frame.decorations.contains(&e.position) {
            let line = {
                let shared = self.model.borrow();
                frame.line_at(e.position.y, shared.doc.buffer().line_count())
            };
            let inset = e.position.x - frame.decorations.left();
            if let Some(line) = line
                && inset >= frame.metrics.px(4.0)
            {
                self.fold_click = Some(FoldClick {
                    line,
                    chevron: true,
                });
            }
            return;
        }
        window.focus(&self.focus, cx);
        let after = self.cursors.all().to_vec();
        self.model.borrow_mut().doc.finish_composition(Some(after));
        for bar in &frame.bars {
            if bar.track.contains(&e.position) {
                let (along, start, length) = if bar.vertical {
                    (e.position.y, bar.thumb.top(), bar.thumb.size.height)
                } else {
                    (e.position.x, bar.thumb.left(), bar.thumb.size.width)
                };
                let grab = if along >= start && along <= start + length {
                    along - start
                } else {
                    // A track click centres the thumb under the pointer, then drags it.
                    length / 2.0
                };
                self.drag = Some(Drag::Thumb {
                    vertical: bar.vertical,
                    grab,
                });
                self.drag_thumb(&frame, bar.vertical, grab, e.position, cx);
                return;
            }
        }
        if !frame.text.contains(&e.position) && !frame.gutter.contains(&e.position) {
            return;
        }
        let in_gutter = frame.gutter.contains(&e.position);
        if e.modifiers.alt && e.modifiers.shift && !in_gutter && e.click_count <= 1 {
            // Shift+Alt+drag: a box selection from the primary selection's anchor (or the
            // last box's start) to the pointer.
            let (from_line, from_column) = match self.column {
                Some(c) => (c.from_line, c.from_column),
                None => {
                    let shared = self.model.borrow();
                    Self::line_column(&shared.doc, self.cursors.primary().anchor)
                }
            };
            self.drag = Some(Drag::Column {
                from_line,
                from_column,
            });
            self.pointer = Some(e.position);
            self.select_to(&frame, e.position, cx);
            return;
        }
        let (at, line_range, word_range, fold_end) = {
            let shared = self.model.borrow();
            let doc = &shared.doc;
            let at = self.offset_at(doc, &frame, e.position);
            let line = doc.buffer().line_of(at);
            // A click on a folded line's end or its `⋯` unfolds it on mouse up.
            let fold_end = frame
                .placeholders
                .iter()
                .find(|(l, _)| *l == line)
                .filter(|(_, bounds)| {
                    at == doc.buffer().line_end(line) && e.position.x <= bounds.right()
                })
                .map(|(l, _)| *l);
            (at, doc.line_range(line), doc.word_range(at), fold_end)
        };
        if e.modifiers.alt && !e.modifiers.shift && !in_gutter && e.click_count <= 1 {
            // Alt+Click adds a caret (or removes the one there); a drag extends the new one.
            let added = self.run(|c| c.toggle_caret(at));
            let index = self
                .cursors
                .all()
                .iter()
                .position(|s| s.is_empty() && s.head == at);
            if let Some(index) = index {
                self.drag = Some(Drag::Select {
                    granularity: Granularity::Character,
                    origin: at..at,
                    index: Some(index),
                });
                self.pointer = Some(e.position);
            }
            if added {
                self.moved(false, cx);
            }
            return;
        }
        let (granularity, origin) = if in_gutter {
            (Granularity::Line, line_range)
        } else {
            match e.click_count {
                0 | 1 => (Granularity::Character, at..at),
                2 => (Granularity::Word, word_range),
                _ => (Granularity::Line, line_range),
            }
        };
        if granularity == Granularity::Character
            && let Some(line) = fold_end
        {
            self.fold_click = Some(FoldClick {
                line,
                chevron: false,
            });
        }
        if granularity == Granularity::Character && e.modifiers.shift {
            let anchor = self.cursors.primary().anchor;
            self.run(|c| c.set_selection(anchor, at));
            self.drag = Some(Drag::Select {
                granularity,
                origin: anchor..anchor,
                index: None,
            });
        } else {
            self.run(|c| c.set_selection(origin.start, origin.end));
            self.drag = Some(Drag::Select {
                granularity,
                origin,
                index: None,
            });
        }
        self.pointer = Some(e.position);
        self.moved(true, cx);
    }

    fn drag_thumb(
        &mut self,
        frame: &Frame,
        vertical: bool,
        grab: Pixels,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = frame.bars.iter().find(|b| b.vertical == vertical) else {
            return;
        };
        let (along, track_start, track_len, thumb_len) = if vertical {
            (
                position.y,
                bar.track.top(),
                bar.track.size.height,
                bar.thumb.size.height,
            )
        } else {
            (
                position.x,
                bar.track.left(),
                bar.track.size.width,
                bar.thumb.size.width,
            )
        };
        let room = f32::from(track_len - thumb_len).max(1.0);
        let at = (f32::from(along - grab - track_start) / room).clamp(0.0, 1.0);
        if vertical {
            self.scroll.1 = at * bar.max;
        } else {
            self.scroll.0 = at * bar.max;
        }
        self.reveal = Reveal::None;
        cx.notify();
    }

    fn select_to(&mut self, frame: &Frame, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(Drag::Column {
            from_line,
            from_column,
        }) = self.drag
        {
            let (data, sels) = {
                let shared = self.model.borrow();
                let doc = &shared.doc;
                let (to_line, to_column) = Self::column_at(doc, frame, position);
                let data = ColumnSelect {
                    from_line,
                    from_column,
                    to_line,
                    to_column,
                };
                let b = doc.buffer();
                let hidden = self.cursors.folds().hidden(b);
                let sels = column::column_select(b, &hidden, doc.indent().size, data);
                (data, sels)
            };
            let reveal = sels.last().map(|s| s.head);
            if self.run(|c| c.set_selections(sels)) {
                self.moved(false, cx);
                if let Some(at) = reveal {
                    self.reveal = Reveal::Offset(at);
                }
            }
            self.column = Some(data);
            return;
        }
        let Some(Drag::Select {
            granularity,
            origin,
            index,
        }) = self.drag.clone()
        else {
            return;
        };
        let (anchor, head) = {
            let shared = self.model.borrow();
            let doc = &shared.doc;
            let at = self.offset_at(doc, frame, position);
            match granularity {
                Granularity::Character => (origin.start, at),
                Granularity::Word | Granularity::Line => {
                    let unit = if granularity == Granularity::Word {
                        doc.word_range(at)
                    } else {
                        doc.line_range(doc.buffer().line_of(at))
                    };
                    if unit.start < origin.start {
                        (origin.end, unit.start)
                    } else {
                        (origin.start, unit.end.max(origin.end))
                    }
                }
            }
        };
        let changed = match index {
            Some(i) if i < self.cursors.len() => {
                let mut sels = self.cursors.all().to_vec();
                sels[i] = Selection::new(anchor, head);
                self.run(|c| c.set_selections(sels))
            }
            Some(_) => false,
            None => self.run(|c| c.set_selection(anchor, head)),
        };
        if changed {
            self.moved(true, cx);
        }
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(frame) = self.frame.clone() else {
            return;
        };
        match self.drag.clone() {
            Some(Drag::Thumb { vertical, grab }) => {
                self.drag_thumb(&frame, vertical, grab, e.position, cx)
            }
            Some(Drag::Select { .. } | Drag::Column { .. }) => {
                self.pointer = Some(e.position);
                self.select_to(&frame, e.position, cx);
            }
            None => {}
        }
    }

    /// The pointer moved anywhere in the window: the gutter hover (folding chevrons) and the
    /// read-only message, which closes once the pointer leaves the lines around it.
    fn pointer_moved(&mut self, position: Point<Pixels>, gutter: bool, cx: &mut Context<Self>) {
        if gutter != self.gutter_hover.0 {
            let now = appearance(cx).clock.now();
            let opacity = self.chevron_opacity(now);
            self.gutter_hover = (gutter, now, opacity);
            cx.notify();
        }
        let Some(frame) = &self.frame else {
            return;
        };
        if let Some(message) = self.message
            && message.closing.is_none()
            && frame.text.contains(&position)
        {
            let lines = self.model.borrow().doc.buffer().line_count();
            if let Some(line) = frame.line_at(position.y, lines)
                && line.abs_diff(message.line) > 3
            {
                self.close_message(appearance(cx).clock.now());
                cx.notify();
            }
        }
    }

    /// The expanded chevrons' opacity at `now` (they fade with the gutter hover).
    fn chevron_opacity(&self, now: f64) -> f32 {
        let (hovered, since, from) = self.gutter_hover;
        let target = if hovered { 1.0 } else { 0.0 };
        if self.reduced_motion {
            return target;
        }
        let t = ((now - since) / CHEVRON_FADE_MS).clamp(0.0, 1.0) as f32;
        from + (target - from) * t
    }

    fn mouse_up(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        if let Some(click) = self.fold_click.take()
            && let Some(frame) = self.frame.clone()
        {
            let lines = self.model.borrow().doc.buffer().line_count();
            let same_line = frame.line_at(e.position.y, lines) == Some(click.line);
            let target = if click.chevron {
                frame.decorations.contains(&e.position)
            } else {
                frame.text.contains(&e.position)
            };
            if same_line && target {
                let line = click.line;
                let before = self.cursors.all().to_vec();
                let toggled = if click.chevron {
                    self.run(|c| c.toggle_fold_at(line))
                } else {
                    self.run(|c| c.fold_at(line) == Some(true) && c.toggle_fold_at(line))
                };
                if toggled {
                    if self.cursors.all() != before.as_slice() {
                        self.moved(false, cx);
                    }
                    cx.notify();
                }
            }
        }
        if self.drag.take().is_some() {
            self.pointer = None;
            cx.notify();
        }
    }

    fn wheel(&mut self, e: &ScrollEvent, frame: &Frame, cx: &mut Context<Self>) {
        let delta = e.delta.pixel_delta(frame.line_height);
        let (mut dx, mut dy) = (frame.metrics.css(delta.x), frame.metrics.css(delta.y));
        if e.modifiers.shift && dx == 0.0 {
            (dx, dy) = (dy, 0.0);
        }
        self.scroll.0 = (self.scroll.0 - dx).max(0.0);
        self.scroll.1 = (self.scroll.1 - dy).max(0.0);
        self.reveal = Reveal::None;
        cx.notify();
    }

    /// The accessible value: the primary caret's line (a whole document would be rebuilt
    /// every frame).
    fn accessible_line(&self) -> SharedString {
        let shared = self.model.borrow();
        let b = shared.doc.buffer();
        let line = b.line(b.line_of(self.cursors.primary().head));
        let mut end = line.len().min(1000);
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        SharedString::from(line[..end].to_owned())
    }
}

/// UTF-8 range of UTF-16 range `units` inside `text`.
fn utf8_in(text: &str, units: Range<usize>) -> Range<usize> {
    let at = |target: usize| {
        let mut count = 0;
        for (i, c) in text.char_indices() {
            if count >= target {
                return i;
            }
            count += c.len_utf16();
        }
        text.len()
    };
    at(units.start)..at(units.end)
}

impl EntityInputHandler for CodeEditor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let shared = self.model.borrow();
        let b = shared.doc.buffer();
        let r = b.span(b.from_utf16(range.start), b.from_utf16(range.end));
        adjusted.replace(b.to_utf16(r.start)..b.to_utf16(r.end));
        Some(b.slice(r).to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let s = self.cursors.primary();
        let shared = self.model.borrow();
        let b = shared.doc.buffer();
        Some(UTF16Selection {
            range: b.to_utf16(s.start())..b.to_utf16(s.end()),
            reversed: s.reversed(),
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let shared = self.model.borrow();
        let b = shared.doc.buffer();
        shared
            .doc
            .marked()
            .map(|r| b.to_utf16(r.start)..b.to_utf16(r.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let after = self.cursors.all().to_vec();
        self.model.borrow_mut().doc.finish_composition(Some(after));
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.writable() {
            if !text.is_empty() {
                self.refuse_edit(cx);
            }
            return;
        }
        let range = {
            let shared = self.model.borrow();
            let b = shared.doc.buffer();
            range.map(|r| b.from_utf16(r.start)..b.from_utf16(r.end))
        };
        self.edit(cx, |c| c.commit(range, text));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.writable() {
            self.refuse_edit(cx);
            return;
        }
        let range = {
            let shared = self.model.borrow();
            let b = shared.doc.buffer();
            range.map(|r| b.from_utf16(r.start)..b.from_utf16(r.end))
        };
        let selected = new_selected.map(|r| utf8_in(new_text, r));
        self.edit(cx, |c| c.compose(range, new_text, selected));
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let frame = self.frame.as_ref()?;
        let shared = self.model.borrow();
        let doc = &shared.doc;
        let b = doc.buffer();
        let (start, end) = (b.from_utf16(range.start), b.from_utf16(range.end));
        let line = b.line_of(start);
        let top = frame.top(line);
        let x0 = frame.origin.x + Self::x_for(doc, frame, start);
        let x1 = if b.line_of(end) == line {
            frame.origin.x + Self::x_for(doc, frame, end)
        } else {
            x0 + frame.advance
        };
        Some(Bounds::from_corners(
            point(x0, top),
            point(x1.max(x0), top + frame.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let frame = self.frame.as_ref()?;
        let shared = self.model.borrow();
        let at = self.offset_at(&shared.doc, frame, position);
        Some(shared.doc.buffer().to_utf16(at))
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.model.borrow().doc.buffer().len_utf16())
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.writable()
    }
}

impl Render for CodeEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        if focused && !self.focused {
            // Gaining focus restarts the blink with a visible caret.
            self.blink_from = appearance(cx).clock.now();
        }
        if !focused && self.focused {
            // The read-only message closes when the text loses the focus.
            self.close_message(appearance(cx).clock.now());
        }
        self.focused = focused;
        self.focus_within = self.focus.contains_focused(window, cx);
        // A frozen clock (deterministic captures) shows every transition at its end.
        self.reduced_motion = appearance(cx).reduced_motion || appearance(cx).clock.frozen();
        let find = if self.find.visible {
            Some(self.render_find(window, cx))
        } else {
            None
        };
        div()
            .automation_id(self.id.clone())
            .accessible_role(gpui::Role::MultilineTextInput)
            .when_some(self.label.clone(), |el, label| el.accessible_name(label))
            .aria_value(self.accessible_line())
            .track_focus(&self.focus)
            .key_context("CodeEditor")
            .size_full()
            .relative()
            .overflow_hidden()
            .on_key_down(cx.listener(Self::on_key))
            .child(EditorElement {
                editor: cx.entity(),
            })
            .children(find)
    }
}

struct EditorElement {
    editor: Entity<CodeEditor>,
}

struct Prepared {
    frame: Frame,
    colors: EditorColors,
    hitbox: Hitbox,
    text_hitbox: Hitbox,
    gutter_hitbox: Hitbox,
    /// Scrollbar tracks over the text: an arrow, not an I-beam.
    bar_hitboxes: Vec<Hitbox>,
    /// Paint rectangles.
    current_lines: Vec<Bounds<Pixels>>,
    selections: Vec<Bounds<Pixels>>,
    /// Each selection rectangle's corner radii (`roundedSelection`).
    selection_corners: Vec<gpui::Corners<Pixels>>,
    /// Spaces and tabs inside the selections (`renderWhitespace: selection`).
    whitespace: Vec<(ShapedLine, Point<Pixels>)>,
    /// Find in Selection's scope, the other matches, the current match and its lines.
    find_scope: Vec<Bounds<Pixels>>,
    find_matches: Vec<Bounds<Pixels>>,
    find_current: Vec<Bounds<Pixels>>,
    range_lines: Vec<Bounds<Pixels>>,
    /// Indentation guides (1px lines) with their colours.
    indent_guides: Vec<(Bounds<Pixels>, gpui::Hsla)>,
    /// Folded lines: their background and `⋯`.
    fold_backgrounds: Vec<Bounds<Pixels>>,
    placeholders: Vec<(ShapedLine, Point<Pixels>)>,
    /// Occurrences of the word at the caret and of the selection.
    word_highlights: Vec<Bounds<Pixels>>,
    selection_highlights: Vec<Bounds<Pixels>>,
    selection_highlight: gpui::Hsla,
    /// Matching bracket boxes.
    bracket_boxes: Vec<Bounds<Pixels>>,
    /// Folding chevrons: a row's top left at the text origin, collapsed, opacity.
    chevrons: Vec<(Point<Pixels>, bool, f32)>,
    ruler: Ruler,
    message: Option<MessageLayout>,
    carets: Vec<Bounds<Pixels>>,
    focused: bool,
    hovered_bar: Option<bool>,
}

/// The overview ruler inside the vertical scrollbar.
struct Ruler {
    bounds: Bounds<Pixels>,
    /// Marks in paint order: decoration groups, then the carets.
    marks: Vec<(Bounds<Pixels>, gpui::Hsla)>,
    border: gpui::Hsla,
}

/// The read-only message as painted.
struct MessageLayout {
    bounds: Bounds<Pixels>,
    text: ShapedLine,
    text_origin: Point<Pixels>,
    /// The arrow's tip and whether it points up (the message below its line).
    tip: Point<Pixels>,
    below: bool,
    opacity: f32,
}

/// Corner radii of one selection's line rectangles: a corner
/// that sticks out past the neighbouring line (or has none) is rounded; corners along a
/// neighbour's edge, or inside it, stay square.
fn rounded_corners(rects: &[Bounds<Pixels>], radius: Pixels) -> Vec<gpui::Corners<Pixels>> {
    let joined = |a: &Bounds<Pixels>, b: &Bounds<Pixels>| (a.bottom() - b.top()).abs() < px(0.5);
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.5);
    (0..rects.len())
        .map(|i| {
            let r = rects[i];
            let prev = i.checked_sub(1).map(|k| rects[k]).filter(|p| joined(p, &r));
            let next = rects.get(i + 1).copied().filter(|n| joined(&r, n));
            // Rounded unless the neighbour covers that corner's edge.
            let left = |o: Option<Bounds<Pixels>>| match o {
                Some(o) => !(o.left() < r.left() || near(o.left(), r.left())),
                None => true,
            };
            let right = |o: Option<Bounds<Pixels>>| match o {
                Some(o) => !(o.right() > r.right() || near(o.right(), r.right())),
                None => true,
            };
            let pick = |round: bool| if round { radius } else { px(0.0) };
            gpui::Corners {
                top_left: pick(left(prev)),
                top_right: pick(right(prev)),
                bottom_left: pick(left(next)),
                bottom_right: pick(right(next)),
            }
        })
        .collect()
}

/// Overview ruler marks of one colour in one lane: device pixel spans, merged when they
/// touch.
fn ruler_spans(mut spans: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    spans.sort_unstable();
    let mut out: Vec<(i32, i32)> = Vec::with_capacity(spans.len());
    for (a, z) in spans {
        match out.last_mut() {
            Some(last) if a <= last.1 + 1 => last.1 = last.1.max(z),
            _ => out.push((a, z)),
        }
    }
    out
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepared;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepared {
        self.editor.update(cx, |e, _| {
            e.refresh_find();
            e.run(|c| c.sync_folds());
        });
        let theme = crate::theme(cx);
        let m = metrics(window, cx);
        let reduced = appearance(cx).reduced_motion;
        let now = appearance(cx).clock.now();
        // With a frozen clock the delayed highlights show at once.
        let frozen = appearance(cx).clock.frozen();
        let editor = self.editor.read(cx);
        let model = editor.model.clone();
        let mut shared = model.borrow_mut();
        let widest = shared.doc.widest_line();
        let doc = &mut shared.doc;
        let style = editor.style.clone();
        let colors = style.colors(&theme);
        let font = Font {
            family: style.font_family.clone(),
            features: FontFeatures::default(),
            fallbacks: (!style.font_fallbacks.is_empty())
                .then(|| FontFallbacks::from_fonts(style.font_fallbacks.clone())),
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        };
        let font_size = m.px(style.font_size);
        let line_height = m.px(style.line_height);
        let text_system = window.text_system().clone();
        let font_id = text_system.resolve_font(&font);
        let advance = text_system
            .advance(font_id, font_size, 'm')
            .map(|s| s.width)
            .unwrap_or(font_size * 0.55);
        let digit = text_system
            .advance(font_id, font_size, '0')
            .map(|s| s.width)
            .unwrap_or(advance);
        let tab = doc.indent().size;
        let language = doc.language();
        let lines = doc.buffer().line_count();
        let cursors = editor.cursors.clone();
        let primary = cursors.primary();
        let zone = editor.zone;
        let hidden = cursors.folds().hidden(doc.buffer());
        let rows_total = hidden.rows(lines);
        let version = doc.version();

        // Gutter (line numbers, then the line decorations with the chevrons) and text area.
        let digits = style.min_number_digits.max(lines.to_string().len());
        let number_width = (digit * digits as f32).round();
        let gutter_width = if style.line_numbers {
            m.px(style.gutter_before) + number_width + m.px(style.gutter_after)
        } else {
            m.px(4.0)
        };
        let gutter = Bounds {
            origin: bounds.origin,
            size: size(gutter_width.min(bounds.size.width), bounds.size.height),
        };
        let strip = if style.line_numbers {
            m.px(style.gutter_after).min(gutter.size.width)
        } else {
            px(0.0)
        };
        let decorations = Bounds::from_corners(
            point(gutter.right() - strip, gutter.top()),
            gutter.bottom_right(),
        );
        let text = Bounds::from_corners(point(gutter.right(), bounds.top()), bounds.bottom_right());

        // Scroll ranges (CSS pixels) with overlay bars reserving their thickness.
        let lh_css = style.line_height;
        let adv_css = m.css(advance);
        let view = (m.css(text.size.width), m.css(text.size.height));
        let content = (
            (widest as f32 + 1.0) * adv_css,
            rows_total as f32 * lh_css + zone,
        );
        let (vbar, hbar) = bars_needed(content, view, style.vertical_scrollbar);
        let avail = (
            view.0 - if vbar { style.vertical_scrollbar } else { 0.0 },
            view.1
                - if hbar {
                    style.horizontal_scrollbar
                } else {
                    0.0
                },
        );
        let max = (
            (content.0 - avail.0).max(0.0),
            (content.1 - avail.1).max(0.0),
        );
        let (mut sx, mut sy) = editor.scroll;
        // Edge autoscroll while a selection drag holds the pointer outside the text.
        let mut autoscrolled = false;
        if let (Some(Drag::Select { .. } | Drag::Column { .. }), Some(pointer)) =
            (&editor.drag, editor.pointer)
        {
            let above = m.css(text.top() - pointer.y);
            let below = m.css(pointer.y - text.bottom());
            if above > 0.0 {
                sy -= above.min(lh_css * 3.0);
                autoscrolled = true;
            } else if below > 0.0 {
                sy += below.min(lh_css * 3.0);
                autoscrolled = true;
            }
        }
        let reveal_x = |sx: &mut f32, x: f32| {
            let margin = (adv_css * 4.0).min(avail.0 / 3.0);
            if x < *sx {
                *sx = (x - margin).max(0.0);
            } else if x + style.cursor_width > *sx + avail.0 {
                *sx = x + style.cursor_width + margin - avail.0;
            }
        };
        let reveal_target = match editor.reveal {
            Reveal::Caret => Some(primary.head),
            Reveal::Offset(at) => Some(at),
            _ => None,
        };
        {
            let b = doc.buffer();
            if let Some(at) = reveal_target {
                let p = b.point(at);
                let top = hidden.row(p.line) as f32 * lh_css + zone;
                if top < sy {
                    sy = top;
                } else if top + lh_css > sy + avail.1 {
                    sy = top + lh_css - avail.1;
                }
                let x = words::visible_column(b.line(p.line), p.column, tab) as f32 * adv_css;
                reveal_x(&mut sx, x);
            }
            if let Reveal::Center(start, end) = editor.reveal {
                let (first, last) = (hidden.row(b.line_of(start)), hidden.row(b.line_of(end)));
                let (top, bottom) = (
                    first as f32 * lh_css + zone,
                    (last + 1) as f32 * lh_css + zone,
                );
                if top < sy || bottom > sy + avail.1 {
                    sy = top - ((avail.1 - (bottom - top)) / 2.0).max(0.0);
                }
                let p = b.point(start);
                reveal_x(
                    &mut sx,
                    words::visible_column(b.line(p.line), p.column, tab) as f32 * adv_css,
                );
            }
        }
        sx = sx.clamp(0.0, max.0);
        sy = sy.clamp(0.0, max.1);

        // Bracket pairs: colours and, 50 ms after a change while focused, the match.
        let colorize = brackets::colorizes(language);
        let empties = cursors.all().iter().filter(|s| s.is_empty()).count();
        let match_due = editor.changed_at + HIGHLIGHT_DELAY_MS;
        let want_match = editor.focus_within && empties > 0 && cursors.len() <= BRACKET_CARETS;
        let match_ready = want_match && (frozen || now >= match_due);
        let index = (colorize || match_ready).then(|| doc.bracket_index());

        // Folding regions for the chevrons: every region while the gutter shows them.
        let chevron_opacity = editor.chevron_opacity(now);
        let collapsed_lines = cursors.folds().lines(doc.buffer());
        let region_starts: Vec<(usize, bool)> = if strip > px(0.0) && chevron_opacity > 0.0 {
            let ranges = doc.fold_ranges();
            super::folding::regions(&ranges[..], &collapsed_lines, &[])
                .iter()
                .map(|r| (r.start, r.collapsed))
                .collect()
        } else {
            collapsed_lines.iter().map(|&(s, _)| (s, true)).collect()
        };

        // Visible rows.
        let first_row = ((sy - zone).max(0.0) / lh_css).floor() as usize;
        let last_row = ((((sy - zone) + view.1) / lh_css).ceil().max(0.0) as usize).min(rows_total);
        let marked = doc.marked();
        let caret_lines: Vec<usize> = {
            let b = doc.buffer();
            let mut v: Vec<usize> = cursors.all().iter().map(|s| b.line_of(s.head)).collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let mut rows = Vec::with_capacity(last_row.saturating_sub(first_row));
        let mut tokens = Vec::new();
        for row in first_row..last_row {
            let line = hidden.line(row);
            let (b, syntax) = (&doc.buffer, &mut doc.syntax);
            let text_line = b.line(line);
            let start = b.line_start(line);
            let window_range = if text_line.len() > LONG_LINE {
                let c0 = ((sx / adv_css).floor() as usize).saturating_sub(WINDOW_MARGIN);
                let c1 = ((sx + view.0) / adv_css).ceil() as usize + WINDOW_MARGIN;
                words::column_for_visible(text_line, c0, tab)
                    ..words::column_for_visible(text_line, c1, tab)
            } else {
                0..text_line.len()
            };
            syntax.line_tokens_in(b, line, window_range.clone(), &mut tokens);
            let x0 = advance * words::visible_column(text_line, window_range.start, tab) as f32;
            let (shown, substitutes) = display_text(text_line, window_range.clone(), tab);
            let line_marked = marked.as_ref().and_then(|r| {
                let (a, z) = (r.start.max(start), r.end.min(start + text_line.len()));
                (a < z).then(|| a - start..z - start)
            });
            let bracket_colors: Vec<(usize, gpui::Hsla)> = match (&index, colorize) {
                (Some(index), true) => index
                    .within(start + window_range.start..start + window_range.end)
                    .iter()
                    .map(|br| {
                        let color = if br.unexpected() {
                            colors.bracket_unexpected
                        } else {
                            colors.bracket_levels[br.level as usize % colors.bracket_levels.len()]
                        };
                        (br.offset - start, color)
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let segments = row_segments(
                &window_range,
                &tokens,
                &bracket_colors,
                line_marked,
                |kind| colors.syntax.color(language, kind, colors.text),
                colors.text,
            );
            let underline = UnderlineStyle {
                thickness: m.px(1.0).max(px(1.0)),
                color: Some(colors.text),
                wavy: false,
            };
            let runs: Vec<TextRun> = segments
                .iter()
                .filter_map(|&(a, z, s)| {
                    let len = to_display(&substitutes, z) - to_display(&substitutes, a);
                    (len > 0).then(|| TextRun {
                        len,
                        font: Font {
                            weight: if s.bold {
                                FontWeight::BOLD
                            } else {
                                FontWeight::NORMAL
                            },
                            style: if s.italic {
                                FontStyle::Italic
                            } else {
                                FontStyle::Normal
                            },
                            ..font.clone()
                        },
                        color: s.color,
                        background_color: None,
                        underline: s.underline.then_some(underline),
                        strikethrough: None,
                    })
                })
                .collect();
            let runs = if shown.is_empty() { Vec::new() } else { runs };
            let shaped = text_system.shape_line(shown.into(), font_size, &runs, None);
            let number = style.line_numbers.then(|| {
                let label = (line + 1).to_string();
                let color = if caret_lines.binary_search(&line).is_ok() {
                    colors.active_line_number
                } else {
                    colors.line_number
                };
                let run = TextRun {
                    len: label.len(),
                    font: font.clone(),
                    color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                text_system.shape_line(label.into(), font_size, &[run], None)
            });
            rows.push(Row {
                line,
                row,
                window: window_range,
                x0,
                substitutes,
                shaped,
                number,
            });
        }
        // Word occurrences (50 ms after a caret move while the text has the focus) and
        // selection occurrences, cached per version.
        let word_due = editor.explicit_at.map(|t| t + HIGHLIGHT_DELAY_MS);
        let word_cache: Option<WordMatches> = match (editor.focused, word_due) {
            (true, Some(due)) if frozen || now >= due => occurrences::occurrence_word(doc, primary)
                .and_then(|word| match &editor.occurrences {
                    Some((v, w, found)) if *v == version && *w == word => {
                        Some((*v, w.clone(), found.clone()))
                    }
                    _ => occurrences::word_occurrences(doc, primary)
                        .map(|found| (version, word, Rc::new(found))),
                }),
            _ => None,
        };
        let find_widget_focused = editor.focus_within && !editor.focused;
        let options = editor.find.options;
        let selection_cache: Option<SelectionMatches> = if find_widget_focused || primary.is_empty()
        {
            None
        } else {
            let find = editor.find.visible.then_some(FindSearch {
                query: &editor.find.query,
                match_case: options.match_case,
                whole_word: options.whole_word,
                regex: options.regex,
            });
            let key = format!(
                "{version}:{}:{}:{}:{}:{}:{}:{:?}",
                cursors.len(),
                primary.start(),
                primary.end(),
                options.match_case,
                options.whole_word,
                options.regex,
                find.map(|f| f.query),
            );
            match &editor.selection_matches {
                Some((k, found)) if *k == key && cursors.len() == 1 => Some((key, found.clone())),
                _ => {
                    let found = occurrences::selection_occurrences(
                        doc,
                        cursors.all(),
                        options.match_case,
                        options.whole_word,
                        find,
                    );
                    Some((key, Rc::new(found)))
                }
            }
        };
        let doc: &Document = doc;
        let b = doc.buffer();
        let mut frame = Frame {
            gutter,
            decorations,
            hidden: hidden.clone(),
            placeholders: Vec::new(),
            text,
            origin: point(text.left() - m.px(sx), text.top() - m.px(sy - zone)),
            line_height,
            advance,
            rows,
            bars: Vec::new(),
            page_rows: ((avail.1 / lh_css).floor() as usize)
                .saturating_sub(2)
                .max(1),
            metrics: m,
        };
        // The caret's precise x on a shaped line can differ from the column estimate.
        if let Some(at) = reveal_target {
            let x = m.css(CodeEditor::x_for(doc, &frame, at));
            let before = sx;
            reveal_x(&mut sx, x);
            sx = sx.clamp(0.0, max.0);
            frame.origin.x -= m.px(sx - before);
        }

        // Scrollbars over the text area's edges.
        let bar_for = |vertical: bool| {
            let (thickness, track) = if vertical {
                (
                    m.px(style.vertical_scrollbar),
                    Bounds::from_corners(
                        point(bounds.right() - m.px(style.vertical_scrollbar), text.top()),
                        point(
                            bounds.right(),
                            text.bottom()
                                - if hbar {
                                    m.px(style.horizontal_scrollbar)
                                } else {
                                    px(0.0)
                                },
                        ),
                    ),
                )
            } else {
                (
                    m.px(style.horizontal_scrollbar),
                    Bounds::from_corners(
                        point(
                            text.left(),
                            bounds.bottom() - m.px(style.horizontal_scrollbar),
                        ),
                        point(
                            bounds.right()
                                - if vbar {
                                    m.px(style.vertical_scrollbar)
                                } else {
                                    px(0.0)
                                },
                            bounds.bottom(),
                        ),
                    ),
                )
            };
            let (len, viewport, content, offset, maximum) = if vertical {
                (track.size.height, avail.1, content.1, sy, max.1)
            } else {
                (track.size.width, avail.0, content.0, sx, max.0)
            };
            let (start, length) = thumb_geometry(
                m.css(len),
                viewport,
                content,
                offset,
                MIN_THUMB.min(m.css(len)),
            )?;
            let thumb = if vertical {
                Bounds {
                    origin: point(track.left(), track.top() + m.px(start)),
                    size: size(thickness, m.px(length)),
                }
            } else {
                Bounds {
                    origin: point(track.left() + m.px(start), track.top()),
                    size: size(m.px(length), thickness),
                }
            };
            Some(Bar {
                vertical,
                track,
                thumb,
                max: maximum,
            })
        };
        frame.bars = [vbar.then(|| bar_for(true)), hbar.then(|| bar_for(false))]
            .into_iter()
            .flatten()
            .flatten()
            .collect();

        // Selections, caret lines and carets on the visible rows.
        let focused = editor.focused;
        let (first_line, last_line) = if last_row > first_row {
            (hidden.line(first_row), hidden.line(last_row - 1))
        } else {
            (0, 0)
        };
        let visible = if last_row > first_row {
            b.line_start(first_line)..b.line_end(last_line)
        } else {
            0..0
        };
        let shown = |line: usize| {
            last_row > first_row
                && (first_line..=last_line).contains(&line)
                && !hidden.is_hidden(line)
        };
        // The rectangles of `range` on the visible rows (a line break as one advance).
        let rects = |range: Range<usize>, out: &mut Vec<Bounds<Pixels>>| {
            if last_row <= first_row || range.end < visible.start || range.start > visible.end {
                return;
            }
            let (l0, l1) = (
                b.line_of(range.start).max(first_line),
                b.line_of(range.end).min(last_line),
            );
            let mut line = l0;
            while line <= l1 {
                if let Some((_, end)) = hidden.run(line) {
                    line = end + 1;
                    continue;
                }
                let (ls, le) = (b.line_start(line), b.line_end(line));
                line += 1;
                if range.end < ls || range.start > le {
                    continue;
                }
                let (a, z) = (range.start.max(ls), range.end.min(le));
                let newline = range.start <= le && range.end > le;
                if a == z && !newline {
                    continue;
                }
                let x0 = CodeEditor::x_for(doc, &frame, a);
                let x1 =
                    CodeEditor::x_for(doc, &frame, z) + if newline { advance } else { px(0.0) };
                let top = frame.top(line - 1);
                out.push(Bounds::from_corners(
                    point(frame.origin.x + x0, top),
                    point(frame.origin.x + x1, top + line_height),
                ));
            }
        };
        let mut selections = Vec::new();
        let mut selection_corners = Vec::new();
        let mut carets = Vec::new();
        for sel in cursors.all() {
            if !sel.is_empty() {
                let from = selections.len();
                rects(sel.range(), &mut selections);
                selection_corners.extend(rounded_corners(&selections[from..], m.px(3.0)));
            }
            let head_line = b.line_of(sel.head);
            if shown(head_line) {
                carets.push(Bounds {
                    origin: point(
                        frame.origin.x + CodeEditor::x_for(doc, &frame, sel.head),
                        frame.top(head_line),
                    ),
                    size: size(m.px(style.cursor_width).max(px(1.0)), line_height),
                });
            }
        }
        // Find: the scope, every listed match on the visible rows (the current one
        // stronger) and the whole lines of the current match.
        let mut find_scope = Vec::new();
        let mut find_matches = Vec::new();
        let mut find_current = Vec::new();
        let mut range_lines = Vec::new();
        let current_match = editor.find.current(primary);
        if editor.find.visible {
            for range in editor.find.scope.iter().flatten() {
                rects(range.clone(), &mut find_scope);
            }
            let matches = &editor.find.matches;
            let from = matches.partition_point(|r| r.end < visible.start);
            for (i, range) in matches.iter().enumerate().skip(from) {
                if range.start > visible.end {
                    break;
                }
                if Some(i) == current_match {
                    rects(range.clone(), &mut find_current);
                } else {
                    rects(range.clone(), &mut find_matches);
                }
            }
            if let Some(i) = current_match {
                let range = &matches[i];
                for line in b.line_of(range.start)..=b.line_of(range.end) {
                    if shown(line) {
                        range_lines.push(Bounds {
                            origin: point(text.left(), frame.top(line)),
                            size: size(text.size.width, line_height),
                        });
                    }
                }
            }
        }
        let all_empty = cursors.all().iter().all(Selection::is_empty);
        let current_lines = if all_empty {
            caret_lines
                .iter()
                .filter(|&&l| shown(l))
                .map(|&l| Bounds {
                    origin: point(text.left(), frame.top(l)),
                    size: size(text.size.width, line_height),
                })
                .collect()
        } else {
            Vec::new()
        };
        // Whitespace inside the selections: a middle dot for a space, an arrow for a tab.
        let mut whitespace = Vec::new();
        if last_row > first_row {
            let glyph = |c: char| {
                let run = TextRun {
                    len: c.len_utf8(),
                    font: font.clone(),
                    color: colors.whitespace,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                text_system.shape_line(c.to_string().into(), font_size, &[run], None)
            };
            let (dot, arrow) = (glyph('\u{b7}'), glyph('\u{2192}'));
            for sel in cursors.all().iter().filter(|s| !s.is_empty()) {
                let range = sel.start().max(visible.start)..sel.end().min(visible.end);
                if range.start >= range.end {
                    continue;
                }
                for (i, c) in b.text()[range.clone()].char_indices() {
                    let at = range.start + i;
                    if c != ' ' && c != '\t' {
                        continue;
                    }
                    let line = b.line_of(at);
                    if !shown(line) {
                        continue;
                    }
                    let x = frame.origin.x + CodeEditor::x_for(doc, &frame, at);
                    let shaped = if c == ' ' { dot.clone() } else { arrow.clone() };
                    whitespace.push((shaped, point(x, frame.top(line))));
                }
            }
        }
        // Indentation guides on the visible lines, the caret's block active.
        let mut indent_guides = Vec::new();
        if last_row > first_row {
            let unit = doc.indent().size.max(1);
            let off_side = super::folding::off_side(language);
            let levels = super::guides::line_levels(b, tab, unit, off_side, first_line, last_line);
            let (active_start, active_end, active_level) = super::guides::active_guide(
                b,
                tab,
                unit,
                off_side,
                b.line_of(primary.head),
                first_line,
                last_line,
            );
            for (i, &level) in levels.iter().enumerate() {
                let line = first_line + i;
                if level == 0 || hidden.is_hidden(line) {
                    continue;
                }
                let top = frame.top(line);
                for k in 1..=level {
                    let x = frame.origin.x + advance * ((k - 1) * unit) as f32;
                    let active = (active_start..=active_end).contains(&line) && k == active_level;
                    indent_guides.push((
                        Bounds {
                            origin: point(x, top),
                            size: size(m.border(1.0), line_height),
                        },
                        if active {
                            colors.indent_guide_active
                        } else {
                            colors.indent_guide
                        },
                    ));
                }
            }
        }
        // Folded lines: the background over the whole row and the `⋯` after the text.
        let mut fold_backgrounds = Vec::new();
        let mut placeholders = Vec::new();
        let mut placeholder_bounds = Vec::new();
        let placeholder_run = TextRun {
            len: '\u{22ef}'.len_utf8(),
            font: font.clone(),
            color: colors.fold_placeholder,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        for &(start, _) in &collapsed_lines {
            if !shown(start) {
                continue;
            }
            let top = frame.top(start);
            fold_backgrounds.push(Bounds {
                origin: point(text.left(), top),
                size: size(text.size.width, line_height),
            });
            let end_x = frame.origin.x + CodeEditor::x_for(doc, &frame, b.line_end(start));
            let shaped = text_system.shape_line(
                "\u{22ef}".into(),
                font_size,
                std::slice::from_ref(&placeholder_run),
                None,
            );
            let margin = font_size * 0.2;
            let origin = point(end_x + margin, top);
            placeholder_bounds.push((
                start,
                Bounds {
                    origin: point(end_x, top),
                    size: size(shaped.width() + margin * 2.0, line_height),
                },
            ));
            placeholders.push((shaped, origin));
        }
        // Occurrence highlights.
        let mut word_highlights = Vec::new();
        let word_ranges = word_cache.as_ref().map(|c| c.2.clone());
        for range in word_ranges.iter().flat_map(|r| r.iter()) {
            if range.end >= visible.start && range.start <= visible.end {
                rects(range.clone(), &mut word_highlights);
            }
        }
        let mut selection_highlights = Vec::new();
        let selection_ranges = selection_cache.as_ref().map(|c| c.1.clone());
        for range in selection_ranges.iter().flat_map(|r| r.iter()) {
            if range.end >= visible.start && range.start <= visible.end {
                rects(range.clone(), &mut selection_highlights);
            }
        }
        let selection_highlight = if focused {
            colors.selection_highlight
        } else {
            colors.selection_highlight.opacity(0.5)
        };
        // Matching brackets: the pair touching an empty caret (marked in the ruler), else
        // the pair around it.
        let mut bracket_boxes = Vec::new();
        let mut ruler_brackets: Vec<usize> = Vec::new();
        if match_ready && let Some(index) = &index {
            for sel in cursors.all().iter().filter(|s| s.is_empty()) {
                let (pair, direct) = match index.match_at(sel.head) {
                    Some(pair) => (Some(pair), true),
                    None => (index.enclosing(sel.head), false),
                };
                let Some((open, close)) = pair else {
                    continue;
                };
                for at in [open, close] {
                    let line = b.line_of(at);
                    if direct {
                        ruler_brackets.push(line);
                    }
                    if shown(line) {
                        let (x0, x1) = (
                            CodeEditor::x_for(doc, &frame, at),
                            CodeEditor::x_for(doc, &frame, at + 1),
                        );
                        let top = frame.top(line);
                        bracket_boxes.push(Bounds::from_corners(
                            point(frame.origin.x + x0, top),
                            point(frame.origin.x + x1, top + line_height),
                        ));
                    }
                }
            }
        }
        // Folding chevrons on the visible region starts.
        let mut chevrons = Vec::new();
        for &(start, collapsed) in &region_starts {
            let opacity = if collapsed { 1.0 } else { chevron_opacity };
            if opacity > 0.0 && shown(start) {
                chevrons.push((point(text.left(), frame.top(start)), collapsed, opacity));
            }
        }

        // The overview ruler: its marks span the whole content height,
        // in device pixels, two lanes (6 + 7 px at 100 %) after a border.
        let device = m.device();
        let ruler_width = (style.vertical_scrollbar * device).floor().max(3.0) as i32;
        let ruler_height = (m.css(bounds.size.height) * device).floor().max(1.0) as i32;
        let ruler_bounds = Bounds::from_corners(
            point(
                bounds.right() - m.device_px(ruler_width as f32),
                bounds.top(),
            ),
            bounds.bottom_right(),
        );
        let scroll_height = (content.1
            + if hbar {
                style.horizontal_scrollbar
            } else {
                0.0
            })
        .max(view.1)
        .max(1.0);
        let ratio = ruler_height as f32 / (scroll_height * device);
        let line_span = |first: usize, last: usize| -> (i32, i32) {
            let y1 = ((hidden.row(first) as f32 * lh_css + zone) * device * ratio) as i32;
            let y2 = (((hidden.row(last) + 1) as f32 * lh_css + zone) * device * ratio) as i32;
            let min = (RULER_MIN_MARK * device) as i32;
            if y2 - y1 < min {
                let half = min / 2;
                let center = ((y1 + y2) / 2).clamp(half, (ruler_height - half).max(half));
                (center - half, center + half)
            } else {
                (y1, y2)
            }
        };
        let left_lane = (ruler_width - 1) / 2;
        let lane = |center: bool| -> (i32, i32) {
            if center {
                (1, 1 + left_lane)
            } else {
                (1 + left_lane, ruler_width)
            }
        };
        let mut ruler_marks: Vec<(Bounds<Pixels>, gpui::Hsla)> = Vec::new();
        let mut push_group = |spans: Vec<(i32, i32)>, lanes: (i32, i32), color: gpui::Hsla| {
            for (y1, y2) in ruler_spans(spans) {
                ruler_marks.push((
                    Bounds::from_corners(
                        point(
                            ruler_bounds.left() + m.device_px(lanes.0 as f32),
                            ruler_bounds.top() + m.device_px(y1 as f32),
                        ),
                        point(
                            ruler_bounds.left() + m.device_px(lanes.1 as f32),
                            ruler_bounds.top() + m.device_px(y2 as f32),
                        ),
                    ),
                    color,
                ));
            }
        };
        let lines_of = |ranges: &[Range<usize>]| -> Vec<(i32, i32)> {
            ranges
                .iter()
                .map(|r| line_span(b.line_of(r.start), b.line_of(r.end)))
                .collect()
        };
        push_group(
            ruler_brackets.iter().map(|&l| line_span(l, l)).collect(),
            lane(true),
            colors.ruler.bracket,
        );
        let mut occurrence_spans = Vec::new();
        if let Some(r) = &word_ranges {
            occurrence_spans.extend(lines_of(r));
        }
        if let Some(r) = &selection_ranges {
            occurrence_spans.extend(lines_of(r));
        }
        push_group(occurrence_spans, lane(true), colors.ruler.occurrence);
        if editor.find.visible {
            push_group(
                lines_of(&editor.find.matches),
                lane(true),
                colors.ruler.find_match,
            );
        }
        let caret_height = ((RULER_CARET * device) as i32).max(1);
        let caret_spans: Vec<(i32, i32)> = caret_lines
            .iter()
            .map(|&l| {
                let top = ((hidden.row(l) as f32 * lh_css + zone) * device * ratio) as i32;
                let half = caret_height / 2;
                let center = top.clamp(half, (ruler_height - half).max(half));
                (center - half, center - half + caret_height)
            })
            .collect();
        push_group(caret_spans, (1, ruler_width), colors.ruler.cursor);
        let ruler = Ruler {
            bounds: ruler_bounds,
            marks: ruler_marks,
            border: colors.ruler.border.opacity(0.5),
        };

        // The read-only message above the caret's line (below when there is no room).
        let mut message_gone = false;
        let message = editor.message.and_then(|msg| {
            let opacity = match msg.closing {
                Some(_) if reduced || frozen => 0.0,
                Some(at) => 1.0 - ((now - at) / MESSAGE_OUT_MS).clamp(0.0, 1.0) as f32,
                None if reduced || frozen => 1.0,
                None => ((now - msg.shown) / MESSAGE_IN_MS).clamp(0.0, 1.0) as f32,
            };
            if msg.closing.is_some() && opacity <= 0.0 {
                message_gone = true;
                return None;
            }
            let w = colors.widget;
            let run = TextRun {
                len: READ_ONLY_MESSAGE.len(),
                font: Font {
                    family: crate::metrics::UI_FONT.into(),
                    ..font.clone()
                },
                color: w.foreground.opacity(opacity),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped = text_system.shape_line(READ_ONLY_MESSAGE.into(), m.px(13.0), &[run], None);
            let (pad_x, pad_y, border, gap) = (m.px(4.0), m.px(2.0), m.px(1.0), m.px(8.0));
            let text_h = m.px(17.0);
            let box_size = size(
                shaped.width() + pad_x * 2.0 + border * 2.0,
                text_h + pad_y * 2.0 + border * 2.0,
            );
            let caret_x = frame.origin.x + CodeEditor::x_for(doc, &frame, msg.at);
            let top = frame.top(msg.line);
            let left = caret_x - m.px(6.0);
            let below = top - gap - box_size.height < text.top();
            let origin = if below {
                point(left, top + line_height + gap)
            } else {
                point(left, top - gap - box_size.height)
            };
            let tip = if below {
                point(left + m.px(10.0), top + line_height)
            } else {
                point(left + m.px(10.0), top)
            };
            Some(MessageLayout {
                bounds: Bounds {
                    origin,
                    size: box_size,
                },
                text_origin: point(origin.x + border + pad_x, origin.y + border + pad_y),
                text: shaped,
                tip,
                below,
                opacity,
            })
        });
        let message_animating = message
            .as_ref()
            .is_some_and(|msg| msg.opacity > 0.0 && msg.opacity < 1.0);

        let blink_on =
            reduced || (((now - editor.blink_from).max(0.0) / BLINK_MS) as u64).is_multiple_of(2);
        if !(focused && blink_on) {
            carets.clear();
        }
        let dragging_bar = match &editor.drag {
            Some(Drag::Thumb { vertical, .. }) => Some(*vertical),
            _ => None,
        };
        let pointer = editor.pointer;
        // Wake-ups: the delayed highlights and the chevrons' fade.
        let mut wake: Option<f64> = None;
        if want_match && !match_ready {
            wake = Some(match_due);
        }
        if editor.focused
            && !frozen
            && let Some(due) = word_due
            && now < due
        {
            wake = Some(wake.map_or(due, |w| w.min(due)));
        }
        let chevrons_fading = chevron_opacity > 0.0 && chevron_opacity < 1.0
            || (editor.gutter_hover.0 && chevron_opacity < 1.0);
        frame.placeholders = placeholder_bounds;
        drop(shared);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let text_hitbox = window.insert_hitbox(text, HitboxBehavior::Normal);
        let gutter_hitbox = window.insert_hitbox(gutter, HitboxBehavior::Normal);
        let bar_hitboxes = frame
            .bars
            .iter()
            .map(|bar| window.insert_hitbox(bar.track, HitboxBehavior::Normal))
            .collect();
        let mouse = window.mouse_position();
        let hovered_bar = dragging_bar.or_else(|| {
            frame
                .bars
                .iter()
                .find(|bar| bar.track.contains(&mouse))
                .map(|bar| bar.vertical)
        });
        if autoscrolled || chevrons_fading || message_animating {
            window.request_animation_frame();
        }
        self.editor.update(cx, |e, cx| {
            e.scroll = (sx, sy);
            e.reveal = Reveal::None;
            e.frame = Some(frame.clone());
            if word_cache.is_some() {
                e.occurrences = word_cache;
            }
            if selection_cache.is_some() {
                e.selection_matches = selection_cache;
            }
            if message_gone {
                e.message = None;
            }
            if let Some(at) = wake {
                e.wake_at(at, cx);
            }
            if autoscrolled && let Some(pointer) = pointer {
                e.select_to(&frame, pointer, cx);
            }
        });
        Prepared {
            frame,
            colors,
            hitbox,
            text_hitbox,
            gutter_hitbox,
            bar_hitboxes,
            current_lines,
            selections,
            selection_corners,
            whitespace,
            find_scope,
            find_matches,
            find_current,
            range_lines,
            indent_guides,
            fold_backgrounds,
            placeholders,
            word_highlights,
            selection_highlights,
            selection_highlight,
            bracket_boxes,
            chevrons,
            ruler,
            message,
            carets,
            focused,
            hovered_bar,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        p: &mut Prepared,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.editor.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        let colors = p.colors;
        let frame = &p.frame;
        let m = frame.metrics;
        window.paint_quad(fill(bounds, colors.background));
        let text = frame.text;
        window.with_content_mask(Some(ContentMask { bounds: text }), |window| {
            for &line in &p.current_lines {
                window.paint_quad(fill(line, colors.current_line));
                if let Some(border) = colors.current_line_border {
                    let mut frame_quad = outline(line, border, BorderStyle::Solid);
                    frame_quad.border_widths = m.px(2.0).into();
                    window.paint_quad(frame_quad);
                }
            }
            for &line in &p.range_lines {
                window.paint_quad(fill(line, colors.range_highlight));
            }
            for &r in &p.find_scope {
                window.paint_quad(fill(r, colors.find_scope));
            }
            let selection = if p.focused {
                colors.selection
            } else {
                colors.inactive_selection
            };
            for (r, corners) in p.selections.iter().zip(&p.selection_corners) {
                let mut q = fill(*r, selection);
                q.corner_radii = *corners;
                window.paint_quad(q);
            }
            for &(r, color) in &p.indent_guides {
                window.paint_quad(fill(r, color));
            }
            for &r in &p.fold_backgrounds {
                window.paint_quad(fill(r, colors.fold_background));
            }
            for &r in &p.selection_highlights {
                window.paint_quad(fill(r, p.selection_highlight));
            }
            for &r in &p.word_highlights {
                window.paint_quad(fill(r, colors.word_highlight));
            }
            for &r in &p.find_matches {
                window.paint_quad(fill(r, colors.find_match_highlight));
            }
            for &r in &p.find_current {
                window.paint_quad(fill(r, colors.find_match));
            }
            for &r in &p.bracket_boxes {
                let mut q = fill(r, colors.bracket_match);
                q.border_widths = m.border(1.0).into();
                q.border_color = colors.bracket_match_border;
                window.paint_quad(q);
            }
            for row in &frame.rows {
                let origin = point(
                    frame.origin.x + row.x0,
                    frame.origin.y + frame.line_height * row.row as f32,
                );
                let _ =
                    row.shaped
                        .paint(origin, frame.line_height, TextAlign::Left, None, window, cx);
            }
            for (shaped, origin) in &p.whitespace {
                let _ = shaped.paint(
                    *origin,
                    frame.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            for (shaped, origin) in &p.placeholders {
                let _ = shaped.paint(
                    *origin,
                    frame.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            for caret in &p.carets {
                window.paint_quad(fill(*caret, colors.cursor));
            }
        });
        let gutter = frame.gutter;
        let after = self.editor.read(cx).style.gutter_after;
        window.with_content_mask(Some(ContentMask { bounds: gutter }), |window| {
            window.paint_quad(fill(gutter, colors.gutter_background));
            let right = gutter.right() - m.px(after);
            for row in &frame.rows {
                if let Some(number) = &row.number {
                    let origin = point(
                        right - number.width(),
                        frame.origin.y + frame.line_height * row.row as f32,
                    );
                    let _ =
                        number.paint(origin, frame.line_height, TextAlign::Left, None, window, cx);
                }
            }
            // Codicon chevrons (right: folded, down: unfolded) centred 10.3px left of the
            // text in a 19.6px box (`font-size: 140%`).
            let stroke = m.px(1.4).max(px(1.0));
            for &(origin, collapsed, opacity) in &p.chevrons {
                let color = colors.folding_control.opacity(opacity);
                let at = |x: f32, y: f32| point(origin.x + m.px(x), origin.y + m.px(y));
                let points = if collapsed {
                    [at(-13.1, 2.6), at(-6.7, 8.75), at(-13.1, 14.9)]
                } else {
                    [at(-16.4, 5.95), at(-10.3, 12.35), at(-4.2, 5.95)]
                };
                let mut path = PathBuilder::stroke(stroke);
                path.move_to(points[0]);
                path.line_to(points[1]);
                path.line_to(points[2]);
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        });
        // The overview ruler, then the scrollbar thumbs over it.
        let ruler = &p.ruler;
        for &(r, color) in &ruler.marks {
            window.paint_quad(fill(r, color));
        }
        let one = m.device_px(1.0);
        window.paint_quad(fill(
            Bounds {
                origin: ruler.bounds.origin,
                size: size(one, ruler.bounds.size.height),
            },
            ruler.border,
        ));
        window.paint_quad(fill(
            Bounds {
                origin: point(ruler.bounds.left() + one, ruler.bounds.top()),
                size: size(ruler.bounds.size.width - one, one),
            },
            ruler.border,
        ));
        for bar in &frame.bars {
            let color = if p.hovered_bar == Some(bar.vertical) {
                colors.scrollbar_thumb_hover
            } else {
                colors.scrollbar_thumb
            };
            window.paint_quad(fill(bar.thumb, color));
        }
        // The read-only message with its arrow toward the caret.
        if let Some(msg) = &p.message {
            let w = colors.widget;
            let fade = |c: gpui::Hsla| c.opacity(msg.opacity);
            let arrow = m.px(8.0);
            let tip = msg.tip;
            let (base, apex) = if msg.below {
                (tip.y + arrow, tip.y)
            } else {
                (tip.y - arrow, tip.y)
            };
            let mut path = PathBuilder::fill();
            path.move_to(point(tip.x - arrow, base));
            path.line_to(point(tip.x + arrow, base));
            path.line_to(point(tip.x, apex));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, fade(w.info_border));
            }
            let mut q = fill(msg.bounds, fade(w.background));
            q.corner_radii = m.px(3.0).into();
            q.border_widths = m.border(1.0).into();
            q.border_color = fade(w.info_border);
            window.paint_quad(q);
            let _ = msg.text.paint(
                msg.text_origin,
                m.px(17.0),
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        window.set_cursor_style(CursorStyle::IBeam, &p.text_hitbox);
        for bar in &p.bar_hitboxes {
            window.set_cursor_style(CursorStyle::Arrow, bar);
        }

        let editor = self.editor.clone();
        let hitbox = p.hitbox.clone();
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble
                && e.button == MouseButton::Left
                && hitbox.is_hovered(window)
            {
                editor.update(cx, |ed, cx| ed.mouse_down(e, window, cx));
                cx.stop_propagation();
            }
        });
        let editor = self.editor.clone();
        let gutter_hitbox = p.gutter_hitbox.clone();
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let gutter = gutter_hitbox.is_hovered(window);
            let (dragging, hover, message) = {
                let ed = editor.read(cx);
                (ed.drag.is_some(), ed.gutter_hover.0, ed.message.is_some())
            };
            if dragging {
                editor.update(cx, |ed, cx| ed.mouse_move(e, cx));
            }
            if gutter != hover || message {
                editor.update(cx, |ed, cx| ed.pointer_moved(e.position, gutter, cx));
            }
        });
        let editor = self.editor.clone();
        window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                editor.update(cx, |ed, cx| ed.mouse_up(e, cx));
            }
        });
        let editor = self.editor.clone();
        let hitbox = p.hitbox.clone();
        let frame = p.frame.clone();
        window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                editor.update(cx, |ed, cx| ed.wheel(e, &frame, cx));
                cx.stop_propagation();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_substitutes_map_both_ways() {
        let (shown, subs) = display_text("a\tb\u{0}c", 0..5, 4);
        assert_eq!(shown, "a   b\u{2400}c");
        assert_eq!(to_display(&subs, 0), 0);
        assert_eq!(to_display(&subs, 2), 4, "after the tab");
        assert_eq!(to_display(&subs, 4), 8, "after the control picture");
        assert_eq!(from_display(&subs, 4), 2);
        assert_eq!(from_display(&subs, 2), 1, "inside a tab: its nearer side");
        assert_eq!(from_display(&subs, 3), 2);
        assert_eq!(from_display(&subs, 8), 4);
        assert_eq!(from_display(&subs, 9), 5);
        // A window keeps the line's tab stops.
        let (shown, _) = display_text("ab\tc", 1..4, 4);
        assert_eq!(shown, "b  c");
        assert_eq!(utf8_in("a😀b", 1..3), 1..5);
    }

    #[test]
    fn read_only_keys_refuse_edits() {
        let k = |key: &str, control: bool, shift: bool, alt: bool| {
            read_only_key(key, control, shift, alt)
        };
        assert_eq!(k("backspace", false, false, false), ReadOnlyKey::Refuse);
        assert_eq!(k("backspace", false, true, false), ReadOnlyKey::Refuse);
        assert_eq!(k("delete", false, false, false), ReadOnlyKey::Refuse);
        assert_eq!(k("enter", false, false, false), ReadOnlyKey::Refuse);
        assert_eq!(k("v", true, false, false), ReadOnlyKey::Refuse);
        assert_eq!(k("x", true, false, false), ReadOnlyKey::CopyRefuse);
        assert_eq!(k("delete", false, true, false), ReadOnlyKey::CopyRefuse);
        // Navigation, copy and the writable-only commands pass silently.
        assert_eq!(k("backspace", true, false, false), ReadOnlyKey::Pass);
        assert_eq!(k("enter", true, false, false), ReadOnlyKey::Pass);
        assert_eq!(k("enter", false, false, true), ReadOnlyKey::Pass);
        assert_eq!(k("c", true, false, false), ReadOnlyKey::Pass);
        assert_eq!(k("up", false, false, true), ReadOnlyKey::Pass);
        assert_eq!(k("tab", false, false, false), ReadOnlyKey::Pass);
        assert_eq!(READ_ONLY_MESSAGE, "Cannot edit in read-only editor");
    }

    #[test]
    fn selection_corners_round_where_a_line_sticks_out() {
        let r = |x0: f32, y: f32, x1: f32| {
            Bounds::from_corners(point(px(x0), px(y)), point(px(x1), px(y + 19.0)))
        };
        let round = px(3.0);
        // Two lines with the same edges join flat; the outer corners round.
        let c = rounded_corners(&[r(0.0, 0.0, 62.0), r(0.0, 19.0, 62.0)], round);
        assert_eq!((c[0].top_left, c[0].bottom_left), (round, px(0.0)));
        assert_eq!((c[1].top_right, c[1].bottom_right), (px(0.0), round));
        // A longer second line rounds its top right; a shorter one keeps it square.
        let c = rounded_corners(&[r(10.0, 0.0, 40.0), r(0.0, 19.0, 80.0)], round);
        assert_eq!(c[1].top_right, round);
        assert_eq!(c[1].top_left, round);
        assert_eq!(c[0].bottom_left, px(0.0), "inside the longer line below");
        // Lines that do not touch (a folded gap) round fully.
        let c = rounded_corners(&[r(0.0, 0.0, 10.0), r(0.0, 57.0, 10.0)], round);
        assert_eq!(c[0].bottom_left, round);
    }

    #[test]
    fn ruler_spans_merge_touching_marks() {
        assert_eq!(
            ruler_spans(vec![(10, 16), (0, 6), (7, 9), (20, 26)]),
            vec![(0, 16), (20, 26)]
        );
    }

    #[test]
    fn row_segments_split_at_tokens_and_composition() {
        let t = |start: u32, end: u32, kind| Token { start, end, kind };
        let tokens = [t(0, 3, TokenKind::Keyword), t(4, 7, TokenKind::String)];
        let text = gpui::black();
        let color = |kind: TokenKind| match kind {
            TokenKind::Keyword => gpui::red(),
            _ => gpui::blue(),
        };
        let segments = row_segments(&(0..9), &tokens, &[], Some(5..6), color, text);
        let spans: Vec<(usize, usize, bool)> =
            segments.iter().map(|s| (s.0, s.1, s.2.underline)).collect();
        assert_eq!(
            spans,
            vec![
                (0, 3, false),
                (3, 4, false),
                (4, 5, false),
                (5, 6, true),
                (6, 7, false),
                (7, 9, false)
            ]
        );
        assert_eq!(segments[0].2.color, gpui::red());
        assert_eq!(segments[1].2.color, text);
        // A window of a long line keeps only its part, relative to the window.
        let segments = row_segments(&(2..6), &tokens, &[], None, color, text);
        let spans: Vec<(usize, usize)> = segments.iter().map(|s| (s.0, s.1)).collect();
        assert_eq!(spans, vec![(0, 1), (1, 2), (2, 4)]);
        // A bracket pair colour replaces its byte's token colour.
        let gold = gpui::yellow();
        let segments = row_segments(&(0..9), &tokens, &[(1, gold), (8, gold)], None, color, text);
        let spans: Vec<(usize, usize, bool)> = segments
            .iter()
            .map(|s| (s.0, s.1, s.2.color == gold))
            .collect();
        assert_eq!(
            spans,
            vec![
                (0, 1, false),
                (1, 2, true),
                (2, 3, false),
                (3, 4, false),
                (4, 7, false),
                (7, 8, false),
                (8, 9, true)
            ]
        );
    }
}
