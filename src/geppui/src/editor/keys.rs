//! The code editor's keyboard commands: the actions of [`crate::keymap::editor`], each
//! handled on the editor's element. A command of the text acts only while the text holds
//! the focus and no input-method composition runs; one that cannot act (a writing command
//! of a read-only editor, Escape with nothing to close) lets the key go on, except the
//! writing commands a read-only editor refuses with its notice. While a Ctrl+K chord waits,
//! any other key ends it and is swallowed.
use gpui::{Context, Div, InteractiveElement, KeyContext, KeyDownEvent, Stateful, Window};

use super::find_widget::FindToggle;
use super::{CodeEditor, ColumnStep, FoldAction, Motion, Reveal};
use crate::keymap::editor::{self as keys, *};

impl CodeEditor {
    /// The key context of the editor's element: [`keys::CONTEXT`], with [`keys::CHORD`]
    /// while a chord waits for its second key.
    pub(super) fn key_context(&self) -> KeyContext {
        let mut context = KeyContext::default();
        context.add(keys::CONTEXT);
        if self.chord {
            context.add(keys::CHORD);
        }
        context
    }

    /// Runs a command of the text (see the module documentation); `f` returns whether it
    /// acted.
    fn text_command(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> bool,
    ) {
        if !self.focus.is_focused(window) || self.model.borrow().doc.composing() {
            cx.propagate();
            return;
        }
        if self.chord {
            self.chord = false;
            cx.notify();
            return;
        }
        if !f(self, window, cx) {
            cx.propagate();
        }
    }

    /// Runs a command of the find widget's search, which acts with the focus in the text or
    /// in the widget.
    fn find_command(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> bool,
    ) {
        if self.focus.is_focused(window) {
            self.text_command(window, cx, f);
        } else if !self.focus.contains_focused(window, cx) || !f(self, window, cx) {
            cx.propagate();
        }
    }

    /// The chord's second key: ends the chord and runs `action`.
    fn chord_command(&mut self, action: FoldAction, window: &Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) {
            cx.propagate();
            return;
        }
        self.chord = false;
        self.fold(action, cx);
        cx.notify();
    }

    /// A key no action took while a chord waits: it ends the chord and goes no further.
    fn chord_key(&mut self, _: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.chord && self.focus.is_focused(window) {
            self.chord = false;
            cx.notify();
            cx.stop_propagation();
        }
    }

    /// Moves every caret by `motion`; `select` extends the selections.
    fn caret(&mut self, motion: Motion, select: bool, cx: &mut Context<Self>) -> bool {
        self.select(cx, true, |c| c.move_caret(motion, select));
        true
    }

    /// A page up or (`down`) down: the view scrolls one page, then the carets follow.
    fn page(&mut self, down: bool, select: bool, cx: &mut Context<Self>) -> bool {
        let page = self.frame.as_ref().map_or(1, |f| f.page_rows);
        let by = page as f32 * self.style.line_height;
        if down {
            self.scroll.1 += by;
            self.caret(Motion::PageDown(page), select, cx)
        } else {
            self.scroll.1 = (self.scroll.1 - by).max(0.0);
            self.caret(Motion::PageUp(page), select, cx)
        }
    }

    /// One box-selection step; a page step moves by the visible rows.
    fn column(&mut self, step: fn(usize) -> ColumnStep, cx: &mut Context<Self>) -> bool {
        let page = self.frame.as_ref().map_or(1, |f| f.page_rows);
        self.column_step(step(page), cx);
        true
    }

    /// Escape: the read-only notice, the find widget, the extra carets, then the selection.
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.is_read_only_message_shown() {
            self.close_message(crate::appearance(cx).clock.now());
            cx.notify();
        } else if self.find.visible {
            self.close_find(window, cx);
        } else if self.cursors.is_multiple() {
            self.select(cx, true, |c| c.keep_primary());
        } else if !self.cursors.primary().is_empty() {
            let head = self.cursors.primary().head;
            self.select(cx, false, |c| c.set_selection(head, head));
        } else {
            return false;
        }
        true
    }

    /// A writing command: refused with the read-only notice (`refuse`) or left to others
    /// when the editor does not take writing.
    fn write(
        &mut self,
        refuse: bool,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Context<Self>),
    ) -> bool {
        if self.writable() {
            f(self, cx);
            true
        } else if refuse {
            self.refuse_edit(cx);
            true
        } else {
            false
        }
    }

    /// Copies, then deletes the selections; a read-only editor copies and shows its notice.
    fn cut(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.writable() {
            self.copy(cx);
            self.refuse_edit(cx);
            return true;
        }
        let (clip, change) = self.run(|c| c.cut());
        self.write_clip(clip, cx);
        self.edit(cx, |_| change);
        true
    }

    /// A find option toggle, while the find widget is open.
    fn toggle(&mut self, toggle: FindToggle, cx: &mut Context<Self>) -> bool {
        if self.find.visible {
            self.toggle_find(toggle, cx);
        }
        self.find.visible
    }

    /// The editor's element with a handler for each of its actions.
    pub(super) fn editor_actions(el: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        macro_rules! text {
            ($el:expr, $action:ty, |$e:ident, $w:ident, $cx:ident| $body:expr) => {
                $el.on_action(cx.listener(|e: &mut Self, _: &$action, w, cx| {
                    e.text_command(w, cx, |$e, $w, $cx| {
                        let _ = &$w;
                        $body
                    })
                }))
            };
        }
        macro_rules! find {
            ($el:expr, $action:ty, |$e:ident, $w:ident, $cx:ident| $body:expr) => {
                $el.on_action(cx.listener(|e: &mut Self, _: &$action, w, cx| {
                    e.find_command(w, cx, |$e, $w, $cx| {
                        let _ = &$w;
                        $body
                    })
                }))
            };
        }
        macro_rules! chord {
            ($el:expr, $action:ty, $fold:expr) => {
                $el.on_action(
                    cx.listener(|e: &mut Self, _: &$action, w, cx| e.chord_command($fold, w, cx)),
                )
            };
        }
        let el = el.on_key_down(cx.listener(Self::chord_key));
        let el = text!(el, FoldChord, |e, w, cx| {
            e.chord = true;
            cx.notify();
            true
        });
        let el = chord!(el, FoldAll, FoldAction::FoldAll);
        let el = chord!(el, UnfoldAll, FoldAction::UnfoldAll);
        let el = chord!(el, ToggleFold, FoldAction::Toggle);
        let el = chord!(el, FoldRecursively, FoldAction::FoldRecursively);
        let el = chord!(el, UnfoldRecursively, FoldAction::UnfoldRecursively);
        let el = text!(el, Fold, |e, w, cx| {
            e.fold(FoldAction::Fold, cx);
            true
        });
        let el = text!(el, Unfold, |e, w, cx| {
            e.fold(FoldAction::Unfold, cx);
            true
        });
        let el = text!(el, Cancel, |e, w, cx| e.cancel(w, cx));
        let el = text!(el, ColumnLeft, |e, w, cx| e
            .column(|_| ColumnStep::Left, cx));
        let el = text!(el, ColumnRight, |e, w, cx| e
            .column(|_| ColumnStep::Right, cx));
        let el = text!(el, ColumnUp, |e, w, cx| e.column(|_| ColumnStep::Up(1), cx));
        let el = text!(el, ColumnDown, |e, w, cx| e
            .column(|_| ColumnStep::Down(1), cx));
        let el = text!(el, ColumnPageUp, |e, w, cx| e.column(ColumnStep::Up, cx));
        let el = text!(el, ColumnPageDown, |e, w, cx| e
            .column(ColumnStep::Down, cx));
        let el = text!(el, MoveLeft, |e, w, cx| e.caret(Motion::Left, false, cx));
        let el = text!(el, SelectLeft, |e, w, cx| e.caret(Motion::Left, true, cx));
        let el = text!(el, MoveWordLeft, |e, w, cx| e.caret(
            Motion::WordLeft,
            false,
            cx
        ));
        let el = text!(el, SelectWordLeft, |e, w, cx| e.caret(
            Motion::WordLeft,
            true,
            cx
        ));
        let el = text!(el, MoveRight, |e, w, cx| e.caret(Motion::Right, false, cx));
        let el = text!(el, SelectRight, |e, w, cx| e.caret(Motion::Right, true, cx));
        let el = text!(el, MoveWordRight, |e, w, cx| e.caret(
            Motion::WordRight,
            false,
            cx
        ));
        let el = text!(el, SelectWordRight, |e, w, cx| e.caret(
            Motion::WordRight,
            true,
            cx
        ));
        let el = text!(el, MoveUp, |e, w, cx| e.caret(Motion::Up, false, cx));
        let el = text!(el, SelectUp, |e, w, cx| e.caret(Motion::Up, true, cx));
        let el = text!(el, MoveDown, |e, w, cx| e.caret(Motion::Down, false, cx));
        let el = text!(el, SelectDown, |e, w, cx| e.caret(Motion::Down, true, cx));
        let el = text!(el, AddCursorAbove, |e, w, cx| e.add_cursor(false, cx));
        let el = text!(el, AddCursorBelow, |e, w, cx| e.add_cursor(true, cx));
        let el = text!(el, MoveLinesUp, |e, w, cx| e
            .write(false, cx, |e, cx| e.edit(cx, |c| c.move_lines(false))));
        let el = text!(el, MoveLinesDown, |e, w, cx| e
            .write(false, cx, |e, cx| e.edit(cx, |c| c.move_lines(true))));
        let el = text!(el, CopyLinesUp, |e, w, cx| e
            .write(false, cx, |e, cx| e.edit(cx, |c| c.copy_lines(false))));
        let el = text!(el, CopyLinesDown, |e, w, cx| e
            .write(false, cx, |e, cx| e.edit(cx, |c| c.copy_lines(true))));
        let el = text!(el, ScrollLineUp, |e, w, cx| {
            e.scroll_lines(-1.0, cx);
            true
        });
        let el = text!(el, ScrollLineDown, |e, w, cx| {
            e.scroll_lines(1.0, cx);
            true
        });
        let el = text!(el, MoveLineStart, |e, w, cx| e.caret(
            Motion::LineStart,
            false,
            cx
        ));
        let el = text!(el, SelectLineStart, |e, w, cx| e.caret(
            Motion::LineStart,
            true,
            cx
        ));
        let el = text!(el, MoveLineEnd, |e, w, cx| e.caret(
            Motion::LineEnd,
            false,
            cx
        ));
        let el = text!(el, SelectLineEnd, |e, w, cx| e.caret(
            Motion::LineEnd,
            true,
            cx
        ));
        let el = text!(el, MoveDocStart, |e, w, cx| e.caret(
            Motion::DocStart,
            false,
            cx
        ));
        let el = text!(el, SelectDocStart, |e, w, cx| e.caret(
            Motion::DocStart,
            true,
            cx
        ));
        let el = text!(el, MoveDocEnd, |e, w, cx| e.caret(
            Motion::DocEnd,
            false,
            cx
        ));
        let el = text!(el, SelectDocEnd, |e, w, cx| e.caret(
            Motion::DocEnd,
            true,
            cx
        ));
        let el = text!(el, PageUp, |e, w, cx| e.page(false, false, cx));
        let el = text!(el, SelectPageUp, |e, w, cx| e.page(false, true, cx));
        let el = text!(el, PageDown, |e, w, cx| e.page(true, false, cx));
        let el = text!(el, SelectPageDown, |e, w, cx| e.page(true, true, cx));
        let el = text!(el, SelectAll, |e, w, cx| {
            e.select(cx, false, |c| c.select_all());
            true
        });
        let el = text!(el, ToggleBlockComment, |e, w, cx| {
            e.write(false, cx, |e, cx| e.edit(cx, |c| c.toggle_block_comment()));
            true
        });
        let el = text!(el, Copy, |e, w, cx| {
            e.copy(cx);
            true
        });
        let el = text!(el, Cut, |e, w, cx| e.cut(cx));
        let el = text!(el, Paste, |e, w, cx| e.write(true, cx, |e, cx| e.paste(cx)));
        let el = text!(el, Undo, |e, w, cx| e.can_history() && {
            e.undo(cx);
            true
        });
        let el = text!(el, Redo, |e, w, cx| e.can_history() && {
            e.redo(cx);
            true
        });
        let el = text!(el, DeleteLeft, |e, w, cx| e
            .write(true, cx, |e, cx| e.edit(cx, |c| c.backspace(false))));
        let el = text!(el, DeleteWordLeft, |e, w, cx| e.write(
            false,
            cx,
            |e, cx| e.edit(cx, |c| c.backspace(true))
        ));
        let el = text!(el, DeleteRight, |e, w, cx| e
            .write(true, cx, |e, cx| e.edit(cx, |c| c.delete(false))));
        let el = text!(el, DeleteWordRight, |e, w, cx| e.write(
            false,
            cx,
            |e, cx| e.edit(cx, |c| c.delete(true))
        ));
        let el = text!(el, InsertLineBelow, |e, w, cx| e.write(
            false,
            cx,
            |e, cx| e.edit(cx, |c| c.insert_line(true))
        ));
        let el = text!(el, InsertLineAbove, |e, w, cx| e.write(
            false,
            cx,
            |e, cx| e.edit(cx, |c| c.insert_line(false))
        ));
        let el = text!(el, Newline, |e, w, cx| e
            .write(true, cx, |e, cx| e.edit(cx, |c| c.newline())));
        let el = text!(el, Tab, |e, w, cx| e
            .write(false, cx, |e, cx| e.edit(cx, |c| c.tab())));
        let el = text!(el, Outdent, |e, w, cx| e
            .write(false, cx, |e, cx| e.edit(cx, |c| c.outdent())));
        let el = text!(el, DeleteLines, |e, w, cx| e
            .write(false, cx, |e, cx| e.edit(cx, |c| c.delete_lines())));
        let el = text!(el, ExpandLineSelection, |e, w, cx| {
            e.select(cx, true, |c| c.expand_line_selection());
            true
        });
        let el = text!(el, SelectAllOccurrences, |e, w, cx| {
            let options = e.find.options;
            e.select(cx, true, |c| {
                c.select_all_occurrences(options.match_case, options.whole_word)
            });
            true
        });
        let el = text!(el, OpenFind, |e, w, cx| {
            e.open_find(false, true, w, cx);
            true
        });
        let el = text!(el, OpenReplace, |e, w, cx| {
            e.open_find(true, true, w, cx);
            true
        });
        let el = find!(el, FindNext, |e, w, cx| e.find_next(true, w, cx));
        let el = find!(el, FindPrevious, |e, w, cx| e.find_next(false, w, cx));
        let el = find!(el, SelectAllMatches, |e, w, cx| e.find.visible && {
            e.select_all_matches(w, cx);
            true
        });
        let el = find!(el, ToggleMatchCase, |e, w, cx| e
            .toggle(FindToggle::MatchCase, cx));
        let el = find!(el, ToggleWholeWord, |e, w, cx| e
            .toggle(FindToggle::WholeWord, cx));
        let el = find!(el, ToggleRegex, |e, w, cx| e.toggle(FindToggle::Regex, cx));
        let el = find!(el, TogglePreserveCase, |e, w, cx| e
            .toggle(FindToggle::PreserveCase, cx));
        let el = find!(el, ToggleInSelection, |e, w, cx| e
            .toggle(FindToggle::InSelection, cx));
        let el = text!(el, IndentLines, |e, w, cx| e
            .write(false, cx, |e, cx| e.edit(cx, |c| c.indent_lines())));
        let el = text!(el, OutdentLines, |e, w, cx| e
            .write(false, cx, |e, cx| e.edit(cx, |c| c.outdent_lines())));
        let el = text!(el, ToggleLineComment, |e, w, cx| e.write(
            false,
            cx,
            |e, cx| e.edit(cx, |c| c.toggle_line_comment())
        ));
        let el = text!(el, AddNextOccurrence, |e, w, cx| {
            e.add_next_occurrence(cx);
            true
        });
        text!(el, CursorUndo, |e, w, cx| {
            e.cursor_undo(cx);
            true
        })
    }

    /// A caret on the line above or (`below`) below each caret.
    fn add_cursor(&mut self, below: bool, cx: &mut Context<Self>) -> bool {
        if let Some(offset) = self.run(|c| c.add_cursor_vertical(below)) {
            self.moved(false, cx);
            self.reveal = Reveal::Offset(offset);
        }
        true
    }

    /// F3: opens the find widget when it is closed, then steps to the next (`forward`) or
    /// previous match.
    fn find_next(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.find.visible {
            self.open_find(false, false, window, cx);
        }
        self.find_step(forward, cx);
        true
    }
}
