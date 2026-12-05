//! Tests of the editor model: positions, editing commands, multiple cursors, line commands,
//! the change contract and two views of one document.
use super::*;

fn state(text: &str, anchor: usize, head: usize) -> EditorState {
    let mut s = EditorState::new(text);
    s.set_selection(anchor, head);
    s
}

fn carets(s: &mut EditorState, at: &[usize]) {
    s.set_selections(at.iter().map(|&a| Selection::caret(a)).collect());
}

/// Applies a change's edits one after another to `text` (the host's way).
fn apply(text: &str, change: &EditorChange) -> String {
    let mut out = text.to_owned();
    for e in &change.edits {
        out.replace_range(e.range.clone(), &e.text);
    }
    out
}

/// Offsets, UTF-16 offsets and displayed Ln/Col on CRLF input with astral characters.
#[test]
fn offsets_and_positions_on_normalized_text() {
    let mut s = EditorState::new("a😀b\r\n\r\nx\rlast😀");
    assert_eq!(s.text(), "a😀b\n\nx\nlast😀");
    let b = s.buffer();
    assert_eq!(b.line_count(), 4);
    let at = |s: &EditorState, offset: usize| {
        let p = s.position_of(offset);
        (p.line, p.column)
    };
    assert_eq!(at(&s, 5), (1, 3), "after the emoji: 1 + 2 characters");
    assert_eq!(at(&s, 6), (1, 4));
    assert_eq!(at(&s, 7), (2, 1));
    assert_eq!(at(&s, 8), (3, 1));
    assert_eq!(at(&s, s.text().len()), (4, 6));
    // Offsets inside a character round down; UTF-16 round trips on boundaries.
    assert_eq!(at(&s, 3), (1, 2));
    for offset in [0, 1, 5, 6, 7, 8, 9, 10, 14, 18] {
        assert_eq!(b.from_utf16(b.to_utf16(offset)), offset, "{offset}");
    }
    assert_eq!(b.to_utf16(s.text().len()), 14);
    // After an edit the index still agrees with a fresh one.
    s.set_selection(7, 7);
    s.type_text("😀\r\n");
    assert_eq!(s.text(), "a😀b\n😀\n\nx\nlast😀");
    assert_eq!(s.position(), Position { line: 3, column: 1 });
    assert_eq!(s.buffer(), &TextBuffer::new(s.text()));
}

/// The column counts the caret's steps with the right arrow from the line start: one per
/// character (Unicode scalar value), whatever its UTF-8 or UTF-16 length; a combining mark
/// and each part of a joined emoji are steps of their own.
#[test]
fn the_column_counts_the_right_arrow_steps_from_the_line_start() {
    let line = "ae\u{301}中😀👨\u{200d}👩x";
    let mut s = EditorState::new(&format!("first\n{line}"));
    s.set_selection(6, 6);
    assert_eq!(s.position(), Position { line: 2, column: 1 });
    for steps in 1..=line.chars().count() {
        s.move_caret(Motion::Right, false);
        assert_eq!(
            s.position(),
            Position {
                line: 2,
                column: steps + 1
            },
            "{steps}"
        );
    }
    assert_eq!(s.selection().head, s.text().len());
    // Back to the line start, one step at a time.
    for steps in (0..line.chars().count()).rev() {
        s.move_caret(Motion::Left, false);
        assert_eq!(s.position().column, steps + 1);
    }
}

/// A 1 MiB document: edits, a long typing run and its undo stay exact (and quick).
#[test]
fn a_megabyte_document_edits_and_undoes() {
    let line = "    let value = compute(alpha, beta); // comment\n";
    let text = line.repeat(1024 * 1024 / line.len());
    let mut s = EditorState::new(&text);
    let started = std::time::Instant::now();
    let middle = text.len() / 2 / line.len() * line.len() + 20;
    s.set_selection(middle, middle);
    for _ in 0..500 {
        s.type_text("x");
    }
    // Enter adds the break and four spaces of indentation; Backspace takes the spaces.
    s.newline();
    s.backspace(false);
    s.move_caret(Motion::DocEnd, false);
    s.type_text("end");
    assert_eq!(s.text().len(), text.len() + 504);
    assert_eq!(
        s.history().undo_len(),
        3,
        "typing and Enter, the backspace, then 'end'"
    );
    while s.undo().is_some() {}
    assert_eq!(s.text(), text);
    assert_eq!(s.buffer(), &TextBuffer::new(&text));
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
}

#[test]
fn caret_motions() {
    let mut s = state("  let x = 1;\nfoo\n\nlonger line", 6, 6);
    s.move_caret(Motion::LineStart, false);
    assert_eq!(s.selection().head, 2, "first non-blank");
    s.move_caret(Motion::LineStart, false);
    assert_eq!(s.selection().head, 0, "then column 0");
    s.move_caret(Motion::LineStart, false);
    assert_eq!(s.selection().head, 2);
    s.set_selection(10, 10);
    s.move_caret(Motion::Down, false);
    assert_eq!(s.selection().head, 16, "short line: its end");
    s.move_caret(Motion::Down, false);
    assert_eq!(s.selection().head, 17);
    s.move_caret(Motion::Down, false);
    assert_eq!(s.selection().head, 28, "the sticky column comes back");
    s.move_caret(Motion::Down, false);
    assert_eq!(s.selection().head, s.text().len(), "last line: its end");
    s.move_caret(Motion::DocStart, false);
    s.move_caret(Motion::Up, false);
    assert_eq!(s.selection().head, 0);
    s.move_caret(Motion::WordRight, true);
    assert_eq!(s.selection(), Selection::new(0, 5));
    s.move_caret(Motion::Left, false);
    assert_eq!(s.selection(), Selection::caret(0), "collapse to the start");
    s.move_caret(Motion::DocEnd, true);
    s.move_caret(Motion::Right, false);
    assert_eq!(s.selection().head, s.text().len());
    s.set_selection(13, 13);
    s.move_caret(Motion::WordLeft, false);
    assert_eq!(
        s.selection().head,
        10,
        "from a line start into the previous line"
    );
    s.move_caret(Motion::PageDown(2), false);
    assert_eq!(s.buffer().line_of(s.selection().head), 2);
}

#[test]
fn typing_newline_indent_and_undo_runs() {
    let mut s = state("    x", 5, 5);
    for c in ["a", "b", " ", "c"] {
        s.type_text(c);
    }
    assert_eq!(s.text(), "    xab c");
    s.newline();
    assert_eq!(s.text(), "    xab c\n    ");
    let first = s.alternative_version();
    s.type_text("y");
    s.undo();
    assert_eq!(s.text(), "    xab", "one step: ' c', the break and 'y'");
    assert_ne!(s.alternative_version(), first);
    s.undo();
    assert_eq!(s.text(), "    x");
    assert_eq!(s.alternative_version(), 1, "back to the loaded version id");
    let change = s.redo().unwrap();
    assert_eq!(change.kind, ChangeKind::Redo);
    assert_eq!(change.edits[0].range, 5..5);
    assert_eq!(s.text(), "    xab");
    s.set_selection(2, 2);
    s.type_text("z");
    assert!(!s.can_redo());
    s.move_caret(Motion::Right, false);
    s.type_text("w");
    s.undo();
    assert_eq!(s.text(), "  z  xab", "a caret move closes the run");
}

#[test]
fn tab_outdent_and_tab_stop_backspace() {
    let mut s = state("ab", 1, 1);
    s.tab();
    assert_eq!(s.text(), "a   b", "spaces to the next stop");
    s.backspace(false);
    assert_eq!(s.text(), "a  b", "outside indentation: one character");
    let mut s = state("x\n  y\n\nz", 0, 7);
    s.tab();
    assert_eq!(
        s.text(),
        "    x\n    y\n\nz",
        "empty lines skipped; the last line excluded"
    );
    assert_eq!(s.selection(), Selection::new(0, 13));
    s.outdent();
    assert_eq!(s.text(), "x\ny\n\nz");
    let mut s = state("      q", 6, 6);
    s.backspace(false);
    assert_eq!(s.text(), "    q", "back to the previous indent stop");
    s.set_indent(Indent {
        tabs: true,
        size: 4,
    });
    s.set_selection(0, s.text().len());
    s.tab();
    assert_eq!(s.text(), "\t\tq");
    let mut s = state("abc", 0, 3);
    s.tab();
    assert_eq!(s.text(), "    abc", "a whole line indents");
    let mut s = state("abc", 1, 2);
    s.tab();
    assert_eq!(s.text(), "a   c", "a partial line is replaced");
}

#[test]
fn deletions_clipboard_and_read_only() {
    let mut s = state("foo bar\n  baz", 7, 7);
    s.backspace(true);
    assert_eq!(s.text(), "foo \n  baz");
    s.delete(true);
    assert_eq!(s.text(), "foo baz", "break and indentation");
    s.move_caret(Motion::DocStart, false);
    s.delete(false);
    assert_eq!(s.text(), "oo baz");
    let mut s = state("one\ntwo", 5, 5);
    let clip = s.copy();
    assert_eq!(
        clip,
        Clip {
            text: "two\n".into(),
            whole_line: true,
            parts: Vec::new(),
        }
    );
    s.set_selection(1, 1);
    s.paste(&clip);
    assert_eq!(s.text(), "two\none\ntwo");
    assert_eq!(s.selection().head, 5, "the caret stays with its text");
    s.set_selection(9, 9);
    let (cut, _) = s.cut();
    assert_eq!(cut.text, "two\n");
    assert_eq!(s.text(), "two\none");
    s.set_editing(Editing::ReadOnly);
    assert!(s.type_text("x").is_none() && s.undo().is_none());
    s.set_editing(Editing::HistoryOnly);
    assert!(s.type_text("x").is_none());
    assert!(s.undo().is_some(), "history stays available");
}

#[test]
fn composition_is_one_step() {
    let mut s = state("ab", 1, 1);
    s.compose(None, "n", None);
    s.compose(None, "ni", Some(2..2));
    assert_eq!(s.marked(), Some(1..3));
    let change = s.commit(None, "你").unwrap();
    assert_eq!(change.edits[0].range, 1..3);
    assert_eq!(s.text(), "a你b");
    assert_eq!(s.selection(), Selection::caret(4));
    s.undo();
    assert_eq!(s.text(), "ab");
    assert_eq!(s.alternative_version(), 1);
    s.redo();
    assert_eq!(s.text(), "a你b");
    let mut s = state("xy", 0, 2);
    s.compose(None, "k", None);
    s.finish_composition();
    assert_eq!(s.text(), "k");
    s.undo();
    assert_eq!(s.text(), "xy");
    // With several carets the composition goes to the primary one; the others follow.
    let mut s = EditorState::new("ab\ncd");
    carets(&mut s, &[1, 4]);
    s.compose(None, "x", None);
    s.commit(None, "é");
    assert_eq!(s.text(), "aéb\ncd");
    assert_eq!(s.selections(), &[Selection::caret(3), Selection::caret(6)]);
}

#[test]
fn positions_and_detection() {
    // After "b😀": two characters, column 3.
    let s = state("a\nb😀c", 7, 7);
    assert_eq!(s.position(), Position { line: 2, column: 3 });
    let spaces = "a\n  b\n    c\n  d\n";
    assert_eq!(
        detect_indent(spaces, Indent::default()),
        Indent {
            tabs: false,
            size: 2
        }
    );
    assert!(detect_indent("a\n\tb\n\tc\n", Indent::default()).tabs);
    assert_eq!(detect_indent("plain", Indent::default()), Indent::default());
}

#[test]
fn several_cursors_type_delete_and_undo_as_one_step() {
    let mut s = EditorState::new("one\ntwo\nthree");
    carets(&mut s, &[3, 7, 13]);
    let before = s.text().to_owned();
    let change = s.type_text("!").unwrap();
    assert_eq!(s.text(), "one!\ntwo!\nthree!");
    let ranges: Vec<_> = change.edits.iter().map(|e| e.range.clone()).collect();
    assert_eq!(
        ranges,
        vec![13..13, 7..7, 3..3],
        "descending, read before the change"
    );
    assert_eq!(
        apply(&before, &change),
        s.text(),
        "applied one after another"
    );
    s.type_text("?");
    assert_eq!(s.text(), "one!?\ntwo!?\nthree!?");
    assert_eq!(s.history().undo_len(), 1, "one typing run");
    s.backspace(false);
    assert_eq!(s.text(), "one!\ntwo!\nthree!");
    let undo = s.undo().unwrap();
    assert_eq!(undo.edits.len(), 3);
    assert_eq!(s.text(), "one!?\ntwo!?\nthree!?");
    let text = s.text().to_owned();
    let undo = s.undo().unwrap();
    assert_eq!(apply(&text, &undo), "one\ntwo\nthree");
    assert_eq!(s.text(), "one\ntwo\nthree");
    assert_eq!(
        s.selections(),
        &[
            Selection::caret(3),
            Selection::caret(7),
            Selection::caret(13)
        ],
        "undo restores every caret, the primary first"
    );
    // Enter and motions apply to every caret; carets that meet merge.
    s.newline();
    assert_eq!(s.text(), "one\n\ntwo\n\nthree\n");
    s.move_caret(Motion::DocStart, false);
    assert_eq!(s.selections(), &[Selection::caret(0)]);
}

#[test]
fn overlapping_selections_merge_keeping_the_primary() {
    let mut s = EditorState::new("abcdefgh");
    s.set_selections(vec![
        Selection::new(4, 6),
        Selection::new(0, 3),
        Selection::new(2, 5),
    ]);
    assert_eq!(s.selections(), &[Selection::new(0, 6)]);
    s.set_selections(vec![Selection::new(3, 1), Selection::new(5, 7)]);
    s.move_caret(Motion::Right, true);
    assert_eq!(
        s.selections(),
        &[Selection::new(3, 2), Selection::new(5, 8)],
        "the primary keeps its direction and stays first"
    );
    // Touching non-empty selections stay apart; a caret touching one merges.
    s.set_selections(vec![Selection::new(0, 2), Selection::new(2, 4)]);
    assert_eq!(s.cursors.len(), 2);
    s.set_selections(vec![Selection::new(0, 2), Selection::caret(2)]);
    assert_eq!(s.cursors.len(), 1);
}

#[test]
fn several_cursors_copy_cut_and_paste_per_cursor() {
    let mut s = EditorState::new("alpha beta\ngamma delta");
    s.set_selections(vec![Selection::new(0, 5), Selection::new(11, 16)]);
    let clip = s.copy();
    assert_eq!(clip.text, "alpha\ngamma");
    assert_eq!(clip.parts, vec!["alpha", "gamma"]);
    carets(&mut s, &[10, 22]);
    s.paste(&clip);
    assert_eq!(
        s.text(),
        "alpha betaalpha\ngamma deltagamma",
        "one part per cursor"
    );
    // Lines of a plain clip spread over as many cursors.
    let mut s = EditorState::new("a\nb");
    carets(&mut s, &[1, 3]);
    s.paste(&Clip::text("1\n2\n"));
    assert_eq!(s.text(), "a1\nb2");
    // Empty selections copy and cut their lines.
    let mut s = EditorState::new("x\ny\nz");
    carets(&mut s, &[0, 4]);
    let (clip, _) = s.cut();
    assert_eq!(clip.text, "x\nz\n");
    assert!(clip.whole_line);
    assert_eq!(s.text(), "y");
}

#[test]
fn line_commands_edit_every_selected_line() {
    // Delete lines: the caret takes the next line at its column.
    let mut s = state("one\ntwo\nthree", 5, 5);
    s.delete_lines();
    assert_eq!(s.text(), "one\nthree");
    assert_eq!(s.selection(), Selection::caret(5));
    let mut s = state("one\ntwo", 6, 6);
    s.delete_lines();
    assert_eq!(s.text(), "one", "the last line takes its break before");
    assert_eq!(s.selection(), Selection::caret(2));
    // Move lines with the selection.
    let mut s = state("a\nb\nc", 2, 3);
    s.move_lines(false);
    assert_eq!(s.text(), "b\na\nc");
    assert_eq!(s.selection(), Selection::new(0, 1));
    s.move_lines(true);
    s.move_lines(true);
    assert_eq!(s.text(), "a\nc\nb");
    assert_eq!(s.selection(), Selection::new(4, 5));
    assert!(
        s.move_lines(true).is_none(),
        "the last line cannot move down"
    );
    s.undo();
    assert_eq!(s.text(), "a\nb\nc", "each move is one step");
    // Copy lines down (the selection follows the copy) and up (it stays on the upper one).
    let mut s = state("x\ny", 0, 1);
    s.copy_lines(true);
    assert_eq!(s.text(), "x\nx\ny");
    assert_eq!(s.selection(), Selection::new(2, 3));
    s.copy_lines(false);
    assert_eq!(s.text(), "x\nx\nx\ny");
    assert_eq!(s.selection(), Selection::new(2, 3));
    // Insert a line below and above with the indentation.
    let mut s = state("  ab\ncd", 3, 3);
    s.insert_line(true);
    assert_eq!(s.text(), "  ab\n  \ncd");
    assert_eq!(s.selection(), Selection::caret(7));
    s.set_selection(1, 1);
    s.insert_line(false);
    assert_eq!(s.text(), "  \n  ab\n  \ncd");
    assert_eq!(s.selection(), Selection::caret(2));
    // Ctrl+L selects the line with its break, then the next one too.
    let mut s = state("a\nb\nc", 0, 0);
    s.expand_line_selection();
    assert_eq!(s.selection(), Selection::new(0, 2));
    s.expand_line_selection();
    assert_eq!(s.selection(), Selection::new(0, 4));
    // Indent and outdent lines whatever the selection.
    let mut s = state("a\n  b", 1, 1);
    s.indent_lines();
    assert_eq!(s.text(), "    a\n  b");
    assert_eq!(s.selection(), Selection::caret(5));
    s.set_selection(0, s.text().len());
    s.outdent_lines();
    assert_eq!(s.text(), "a\nb");
}

#[test]
fn comment_toggles_use_the_language_tokens() {
    let mut s = EditorState::new("  let a;\n\n    b();");
    s.doc.set_language(Language::TypeScript);
    s.set_selection(0, s.text().len());
    s.toggle_line_comment();
    assert_eq!(
        s.text(),
        "  // let a;\n\n  //   b();",
        "at the smallest indentation"
    );
    s.toggle_line_comment();
    assert_eq!(s.text(), "  let a;\n\n    b();");
    let mut s = state("key: 1", 0, 0);
    s.doc.set_language(Language::Yaml);
    s.toggle_line_comment();
    assert_eq!(s.text(), "# key: 1");
    assert_eq!(
        s.selection(),
        Selection::caret(2),
        "the caret stays with its text"
    );
    // CSS has block comments only: Ctrl+/ wraps the caret's line.
    let mut s = state("  color: red;", 4, 4);
    s.doc.set_language(Language::Css);
    s.toggle_line_comment();
    assert_eq!(s.text(), "  /* color: red; */");
    s.toggle_line_comment();
    assert_eq!(s.text(), "  color: red;");
    // Shift+Alt+A wraps a selection, and unwraps it again.
    let mut s = state("a = b + c;", 4, 9);
    s.doc.set_language(Language::Rust);
    s.toggle_block_comment();
    assert_eq!(s.text(), "a = /* b + c */;");
    assert_eq!(s.selection(), Selection::new(7, 12));
    s.toggle_block_comment();
    assert_eq!(s.text(), "a = b + c;");
    let mut s = state("<p>", 3, 3);
    s.doc.set_language(Language::Html);
    s.toggle_block_comment();
    assert_eq!(s.text(), "<p><!--  -->");
    assert_eq!(s.selection(), Selection::caret(8));
    let mut s = state("plain", 0, 5);
    assert!(
        s.toggle_line_comment().is_none(),
        "plain text has no comments"
    );
}

#[test]
fn occurrences_and_vertical_carets() {
    let mut s = state("foo bar foo foo.x Foo", 1, 1);
    // Ctrl+D on a caret selects its word, then adds the next whole-word matches.
    assert_eq!(s.add_next_occurrence(true, true), Some(0..3));
    assert_eq!(s.selections(), &[Selection::new(0, 3)]);
    assert_eq!(s.add_next_occurrence(true, true), Some(8..11));
    assert_eq!(s.add_next_occurrence(true, true), Some(12..15));
    assert_eq!(
        s.add_next_occurrence(true, true),
        None,
        "Foo differs in case"
    );
    assert_eq!(s.cursors.len(), 3);
    assert_eq!(s.selection(), Selection::new(0, 3), "the primary stays");
    s.type_text("baz");
    assert_eq!(s.text(), "baz bar baz baz.x Foo");
    // Ctrl+Shift+L on a selection, ignoring case, the primary's match first.
    let mut s = state("Foo foo xfoo", 4, 7);
    assert!(s.select_all_occurrences(false, false));
    assert_eq!(
        s.selections(),
        &[
            Selection::new(4, 7),
            Selection::new(0, 3),
            Selection::new(9, 12)
        ]
    );
    // Ctrl+Alt+Down adds carets below at the same column; Escape keeps the primary.
    let mut s = state("abcd\nab\nabcd", 3, 3);
    assert_eq!(s.add_cursor_vertical(true), Some(7));
    assert_eq!(s.selections(), &[Selection::caret(3), Selection::caret(7)]);
    s.add_cursor_vertical(true);
    assert_eq!(s.cursors.len(), 3);
    assert_eq!(
        s.selections()[2],
        Selection::caret(11),
        "the sticky column holds"
    );
    assert!(s.keep_primary());
    assert_eq!(s.selections(), &[Selection::caret(3)]);
    // Alt+Click adds a caret, and removes it again.
    assert!(s.toggle_caret(8));
    assert_eq!(s.cursors.len(), 2);
    assert!(s.toggle_caret(8));
    assert_eq!(s.selections(), &[Selection::caret(3)]);
}

#[test]
fn two_views_share_text_history_and_follow_edits() {
    let mut doc = Document::new("hello world");
    let (mut left, mut right) = (Cursors::default(), Cursors::default());
    // The right view selects "world"; the left one types at the start.
    Commands {
        doc: &mut doc,
        cur: &mut right,
    }
    .set_selection(6, 11);
    let change = Commands {
        doc: &mut doc,
        cur: &mut left,
    }
    .type_text("¡")
    .unwrap();
    right.transform(&change.edits, doc.buffer());
    assert_eq!(doc.text(), "¡hello world");
    assert_eq!(
        right.primary(),
        Selection::new(8, 13),
        "shifted by the edit"
    );
    assert_eq!(left.primary(), Selection::caret(2));
    // The right view replaces its selection; the left caret before it stays.
    let change = Commands {
        doc: &mut doc,
        cur: &mut right,
    }
    .type_text("mundo")
    .unwrap();
    left.transform(&change.edits, doc.buffer());
    assert_eq!(doc.text(), "¡hello mundo");
    assert_eq!(left.primary(), Selection::caret(2));
    let version = doc.version();
    // Undo from the left view undoes the right view's step: the history is shared.
    let undo = Commands {
        doc: &mut doc,
        cur: &mut left,
    }
    .undo()
    .unwrap();
    assert_eq!(undo.kind, ChangeKind::Undo);
    assert_eq!(doc.text(), "¡hello world");
    assert_eq!(doc.version(), version + 1, "one change, one version");
    right.transform(&undo.edits, doc.buffer());
    assert_eq!(
        right.primary(),
        Selection::caret(13),
        "a caret in the edit goes after it"
    );
    assert_eq!(
        left.primary(),
        Selection::new(8, 13),
        "the undoing view gets the step's selection"
    );
    // A caret at an insertion point in the other view moves after the new text.
    let mut other = Cursors::default();
    other.set(vec![Selection::caret(2)], doc.buffer());
    let change = Commands {
        doc: &mut doc,
        cur: &mut left,
    }
    .replace(2..2, "¿")
    .unwrap();
    other.transform(&change.edits, doc.buffer());
    assert_eq!(other.primary(), Selection::caret(4));
}

#[test]
fn edits_keep_the_highlighting_cache_in_step() {
    let mut s = EditorState::new("a\n/* x\ny */ b\nc");
    s.doc.set_language(Language::Rust);
    let mut tokens = Vec::new();
    s.doc.highlight_line(3, &mut tokens);
    assert!(tokens.is_empty(), "after the comment: plain code");
    // Opening a comment above turns every later line into comment text.
    s.set_selection(0, 0);
    s.type_text("/*");
    s.doc.highlight_line(3, &mut tokens);
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::Comment);
    s.undo();
    s.doc.highlight_line(3, &mut tokens);
    assert!(tokens.is_empty());
}

/// Folding in one view: the fold commands, caret motions over a folded region, opening a
/// fold when a caret lands inside it, and folds following edits.
#[test]
fn folds_hide_lines_from_caret_motions() {
    let text = "function f() {\n  a()\n  b()\n}\nlast\n";
    let mut s = EditorState::new(text);
    s.doc.set_language(Language::TypeScript);
    // Ctrl+Shift+[ on line 0 folds lines 1..2; the caret stays on line 0.
    s.set_selection(3, 3);
    assert!(s.commands().fold_action(FoldAction::Fold));
    assert_eq!(s.cursors.folds().lines(s.buffer()), vec![(0, 2)]);
    let b = s.buffer().clone();
    // Down from line 0 skips the hidden lines to "}" on line 3, keeping the column.
    s.move_caret(Motion::Down, false);
    assert_eq!(b.point(s.selection().head).line, 3);
    s.move_caret(Motion::Up, false);
    assert_eq!(
        b.point(s.selection().head).line,
        0,
        "up lands on the fold's line"
    );
    // Right at the folded line's end goes to the line after the fold; Left comes back.
    s.set_selection(b.line_end(0), b.line_end(0));
    s.move_caret(Motion::Right, false);
    assert_eq!(s.selection().head, b.line_start(3));
    s.move_caret(Motion::Left, false);
    assert_eq!(s.selection().head, b.line_end(0));
    // A fold with the caret inside moves the caret to the fold's first line end.
    s.commands().fold_action(FoldAction::UnfoldAll);
    s.set_selection(20, 20);
    assert_eq!(b.point(20).line, 1);
    assert!(s.commands().fold_action(FoldAction::Fold));
    assert_eq!(s.selection().head, b.line_end(0));
    // A selection set inside the fold opens it.
    s.set_selection(b.line_start(2), b.line_start(2));
    assert!(s.commands().reveal_folds());
    assert!(s.cursors.folds().is_empty());
    // Typing above a fold moves it; Ctrl+K Ctrl+0 folds every region, Ctrl+K Ctrl+J opens.
    s.set_selection(b.line_start(1), b.line_start(1));
    assert!(s.commands().fold_action(FoldAction::Fold));
    s.set_selection(0, 0);
    s.type_text("// top\n");
    assert_eq!(s.cursors.folds().lines(s.buffer()), vec![(1, 3)]);
    s.commands().sync_folds();
    assert_eq!(
        s.cursors.folds().lines(s.buffer()),
        vec![(1, 3)],
        "the range survived"
    );
    s.undo();
    assert_eq!(s.cursors.folds().lines(s.buffer()), vec![(0, 2)]);
    assert!(s.commands().fold_action(FoldAction::UnfoldAll));
    assert!(
        !s.commands().fold_action(FoldAction::UnfoldAll),
        "nothing left to open"
    );
    // Page Down counts displayed rows; a box selection skips the folded lines.
    s.set_selection(0, 0);
    assert!(s.commands().fold_action(FoldAction::FoldAll));
    s.move_caret(Motion::PageDown(2), false);
    assert_eq!(b.point(s.selection().head).line, 4);
}

/// Box selection then typing: one caret per line types on every line as one step.
#[test]
fn column_selection_types_on_every_line() {
    use super::column::{ColumnSelect, column_select};
    let mut s = EditorState::new("alpha\n\nbeta\ngamma");
    let data = ColumnSelect {
        from_line: 0,
        from_column: 2,
        to_line: 3,
        to_column: 4,
    };
    let sels = column_select(s.buffer(), &super::folding::Hidden::default(), 4, data);
    s.set_selections(sels);
    // Line 1 is empty: it ends before the box and gets no selection.
    assert_eq!(s.selections().len(), 3);
    let change = s.type_text("X").unwrap();
    assert_eq!(s.text(), "alXa\n\nbeX\ngaXa");
    assert_eq!(change.edits.len(), 3);
    s.backspace(false);
    assert_eq!(s.text(), "ala\n\nbe\ngaa");
    s.undo();
    s.undo();
    assert_eq!(s.text(), "alpha\n\nbeta\ngamma");
}

/// A read-only document refuses every edit command but keeps navigation and copy; a
/// history-only one still undoes.
#[test]
fn read_only_refuses_edits() {
    let mut s = EditorState::new("abc");
    s.set_selection(1, 1);
    s.type_text("x");
    s.set_editing(Editing::ReadOnly);
    assert!(s.type_text("y").is_none());
    assert!(s.backspace(false).is_none());
    assert!(s.paste(&Clip::text("z")).is_none());
    assert!(s.cut().1.is_none());
    assert!(s.undo().is_none(), "read-only: no undo either");
    assert!(s.move_caret(Motion::Right, false));
    assert_eq!(s.copy().text, "axbc\n");
    s.set_editing(Editing::HistoryOnly);
    assert!(s.type_text("y").is_none());
    assert!(s.undo().is_some(), "history-only keeps undo");
    assert_eq!(s.text(), "abc");
}
