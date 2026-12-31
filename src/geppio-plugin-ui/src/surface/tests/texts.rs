//! What a text with a format keeps, and what it costs, as its plugin sets another value: how much of what
//! stands there is gone over or laid out again, and which control a person's next key is for.

use std::sync::Arc;

use geppui::rich_text::limits::BLOCK_LINES;
use geppui::testing::{ViewTest, counted};
use gpui::{
    InputEvent, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext,
};

use super::in_view::{before_lines, wheel};
use super::places::rect;
use super::written::with;
use super::{Host, fill, give, on_surface, show, told};
use crate::flat::rows_of;
use crate::testkit::{a_text, column, of_field, piece, set};
use crate::values::Values;
use crate::written::{As, Read, Readers};

/// A code with this alone in it.
fn a_code(says: &str) -> String {
    format!("```\n{says}\n```")
}

/// What is on the clipboard.
fn copied(host: &mut ViewTest<Host>) -> Option<String> {
    let own = host.cx().read_from_clipboard();
    own.and_then(|own| own.text())
}

/// How often the library asked how high a part is since the area laid its parts out last, and how many
/// they are.
fn asked(host: &mut ViewTest<Host>) -> (usize, usize) {
    host.update(|host, _, cx| {
        let laid = host.area(cx).bar.as_flat().expect("it is laid flat").1;
        (laid.asked.take(), laid.count())
    })
}

/// So many messages, the last of which is the field `a`; and what each of the others says.
fn messages(count: usize) -> (String, Vec<(String, String)>) {
    let own = |n: usize| match n + 1 {
        last if last == count => ("a".to_owned(), "The last.".to_owned()),
        _ => (format!("m{n}"), format!("Message {n}.\n\n- one\n- two")),
    };
    let fields: Vec<_> = (0..count).map(own).collect();
    let rows: Vec<String> = fields
        .iter()
        .map(|(field, _)| of_field("richText", field, field, ""))
        .collect();
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    (column(r#""gap":8"#, &rows), fields)
}

/// The last of 200 messages goes on: nobody goes over the others for that, in view or out of it. Only when
/// it has a block more is each part asked for that was not drawn yet.
#[gpui::test]
fn a_message_that_goes_on_costs_no_other(cx: &mut TestAppContext) {
    let (view, fields) = messages(200);
    let fields: Vec<_> = fields
        .iter()
        .map(|(field, says)| (field.as_str(), says.as_str()))
        .collect();
    let parts = 199 * 3 + 1;
    for at_the_end in [false, true] {
        let (mut host, mut sets, tree) = with(cx, &view, &fields);
        if at_the_end {
            // How high the last ones are is known when they are near.
            for _ in 0..5 {
                wheel(&mut host, -1_000_000.0);
                fill(&mut host);
            }
        }
        assert_eq!(host.exists("area-a-text-0"), at_the_end);
        let mut said = "The last.".to_owned();
        asked(&mut host);
        for word in 0..20 {
            said += &format!(" And {word}.");
            let values = sets.set(&tree, &[("a", a_text(&said))]);
            give(&mut host, &values);
            fill(&mut host);
            assert_eq!(asked(&mut host), (0, parts), "{at_the_end}, {word}");
        }
        let more = said.clone() + "\n\nAnother block.";
        let values = sets.set(&tree, &[("a", a_text(&more))]);
        give(&mut host, &values);
        fill(&mut host);
        let (own, all) = asked(&mut host);
        assert_eq!(all, parts + 1);
        assert!(own > all / 2 && own <= all, "{own}");
    }
}

/// A code that the person opened is as high as it would be if it were laid out for the first time, also
/// where another part follows the one that was its last.
#[gpui::test]
fn an_opened_code_that_goes_on_has_its_height(cx: &mut TestAppContext) {
    let of = |count: usize| format!("```\n{}", "x\n".repeat(count));
    let own = of_field("richText", "t", "a", r#""growing":true"#);
    let view = before_lines(&[&own], 0);
    let (mut host, mut sets, tree) = with(cx, &view, &[("a", &of(60))]);
    // The control below the first lines is not in view until the wheel brings it.
    wheel(&mut host, -300.0);
    host.click("area-t-text-fold-0");
    for count in 60..70 {
        let values = sets.set(&tree, &[("a", a_text(&of(count)))]);
        give(&mut host, &values);
        fill(&mut host);
        let text = host.read(|host, cx| {
            let area = host.area(cx);
            area.kept.text_of(piece(&tree, "area-t"), &values)
        });
        let text = text.expect("it shows");
        assert_eq!(*text.rows, rows_of(&text, 0), "{count}");
        assert_eq!(text.rows.len(), count.div_ceil(BLOCK_LINES));
    }
}

/// The same where the text goes on in the frame in which the person opens the code: what was new of the
/// text comes after it.
#[gpui::test]
fn a_code_opened_as_its_text_goes_on_has_its_height(cx: &mut TestAppContext) {
    let code = a_code("x\n".repeat(100).trim_end());
    let view = before_lines(&[&of_field("richText", "t", "a", "")], 0);
    let (mut host, mut sets, tree) = with(cx, &view, &[("a", &code)]);
    wheel(&mut host, -400.0);
    let values = sets.set(&tree, &[("a", a_text(&(code + "\n\nWords.")))]);
    let (down, up) = a_press(&mut host, "area-t-text-fold-0");
    let next = Arc::new(values.clone());
    host.update(|host, window, cx| {
        window.dispatch_event(down.to_platform_input(), cx);
        window.dispatch_event(up.to_platform_input(), cx);
        host.surface.set(next, cx);
    });
    fill(&mut host);
    let text = host.read(|host, cx| {
        let area = host.area(cx);
        area.kept.text_of(piece(&tree, "area-t"), &values)
    });
    let text = text.expect("it shows");
    assert_eq!(text.rows.len(), 3, "two parts of the code, and the words");
    assert_eq!(*text.rows, rows_of(&text, 0));
}

/// Nobody copies the code at the end of a text while there is more of it to read: it would be a part of it,
/// and nothing would say so.
#[gpui::test]
fn a_code_is_copied_once_all_of_it_was_read(cx: &mut TestAppContext) {
    let view = before_lines(&[&of_field("richText", "t", "a", "")], 0);
    let (mut host, _, tree) = with(cx, &view, &[("a", "Words.")]);
    let long = a_code("x\n".repeat(20_000).trim_end());
    let mut values = set(&Values::default(), &[("a", a_text(&long))]);
    let (mut readers, mut turns) = (Readers::default(), 0);
    while turns == 0 || readers.is_behind() {
        let shown = std::slice::from_ref(tree.written());
        values = readers.read(&values, shown).expect("a turn reads some");
        give(&mut host, &values);
        fill(&mut host);
        turns += 1;
        assert!(host.exists("area-t-text-lines-0"), "{turns}");
        let copies = host.exists("area-t-text-copy-0");
        assert_eq!(copies, !readers.is_behind(), "{turns}");
    }
    assert!(turns > 1);
}

/// A person is at the control that copies a code when another text takes its place. Their next key copies
/// nothing of that: the area has the focus.
#[gpui::test]
fn a_key_for_one_text_copies_no_other(cx: &mut TestAppContext) {
    let own = of_field("richText", "t", "a", "");
    for after in [0, 100] {
        let view = before_lines(&[&own], after);
        let (mut host, mut sets, tree) = with(cx, &view, &[("a", &a_code("first"))]);
        host.click("area-t-text-copy-0");
        assert_eq!(copied(&mut host).as_deref(), Some("first"));
        // What comes after it leaves it as it is, and so the control is the same one.
        for more in ["More.", "More.|", "More of it.|"] {
            let more = format!("{}\n\n{more}", a_code("first"));
            let values = sets.set(&tree, &[("a", a_text(&more))]);
            give(&mut host, &values);
            fill(&mut host);
            let focused = host.focused_control();
            assert_eq!(focused.as_deref(), Some("area-t-text-copy-0"));
        }
        let values = sets.set(&tree, &[("a", a_text(&a_code("second")))]);
        give(&mut host, &values);
        fill(&mut host);
        assert!(host.exists("area-t-text-2-copy-0") && !host.exists("area-t-text-copy-0"));
        assert!(on_surface(&mut host), "{after}");
        host.press("enter");
        assert_eq!(copied(&mut host).as_deref(), Some("first"));
        // Nor does one for a text copy a code of the same key.
        host.click("area-t-text-2-copy-0");
        assert_eq!(copied(&mut host).as_deref(), Some("second"));
        let code = of_field("codeBlock", "t", "b", "");
        let view = before_lines(&[&code], after);
        let values = sets.set(&crate::testkit::prepared(&view), &[("b", a_text("third"))]);
        give(&mut host, &values);
        show(&mut host, &view);
        fill(&mut host);
        assert!(host.exists("area-t-code-copy-0"));
        assert!(on_surface(&mut host), "{after}");
        host.press("enter");
        assert_eq!(copied(&mut host).as_deref(), Some("second"));
    }
}

/// A code that could be copied gets longer while a person is at its control: their next key was for what they
/// saw, and copies nothing of the longer one.
#[gpui::test]
fn a_key_for_a_code_copies_no_longer_one(cx: &mut TestAppContext) {
    for (kind, name) in [("codeBlock", "code"), ("richText", "text")] {
        let says = |code: &str| match kind {
            "codeBlock" => code.to_owned(),
            _ => a_code(code),
        };
        for (after, longer) in [(0, "first && other"), (100, "first\nother")] {
            let view = before_lines(&[&of_field(kind, "t", "a", "")], after);
            let (mut host, mut sets, tree) = with(cx, &view, &[("a", &says("first"))]);
            host.click(&format!("area-t-{name}-copy-0"));
            assert_eq!(copied(&mut host).as_deref(), Some("first"));
            let values = sets.set(&tree, &[("a", a_text(&says(longer)))]);
            give(&mut host, &values);
            fill(&mut host);
            assert!(on_surface(&mut host), "{kind}, {after}");
            host.press("enter");
            assert_eq!(copied(&mut host).as_deref(), Some("first"));
            assert!(host.exists(&format!("area-t-{name}-2-copy-0")));
        }
    }
}

/// An answer that ends in a sign for more to come is another text each time: the lines of its last block are
/// laid out for it, and none of the codes above. Where a code that could be copied changes, all that is laid
/// out again is paid for.
#[gpui::test]
fn a_changed_end_lays_out_no_code(cx: &mut TestAppContext) {
    let cx = &mut counted(cx);
    let own = of_field("richText", "t", "a", "");
    let view = before_lines(&[&own, &of_field("text", "b", "b", "")], 0);
    let codes = format!("{0}\n\n{0}\n\n", a_code("one\ntwo\nthree"));
    let mut lines = Vec::new();
    for begins in ["", &codes] {
        let says = |words: usize| format!("{begins}And {}|", "word ".repeat(words));
        let (mut host, mut sets, tree) = with(cx, &view, &[("a", &says(0)), ("b", "x")]);
        let mut own = Vec::new();
        for words in 1..=10 {
            let before = host.shaped_lines();
            let values = sets.set(&tree, &[("a", a_text(&says(words)))]);
            give(&mut host, &values);
            fill(&mut host);
            own.push(host.shaped_lines() - before);
            // The framework holds the lines that the last frame laid out, so there is one without them.
            let values = sets.set(&tree, &[("b", a_text(&format!("{words}")))]);
            give(&mut host, &values);
            fill(&mut host);
        }
        assert!(own.iter().all(|lines| *lines > 0), "{own:?}");
        lines.push(own);
    }
    assert_eq!(lines[0], lines[1]);

    let says = |sign: &str| codes.clone() + &a_code(sign);
    let (mut host, mut sets, tree) = with(cx, &view, &[("a", &says("four"))]);
    told(&mut host);
    let values = sets.set(&tree, &[("a", a_text(&says("five")))]);
    give(&mut host, &values);
    fill(&mut host);
    let read = Read::whole(&says("five"), As::Formatted);
    let codes: usize = read.from(0).map(|own| own.worth.fresh).sum();
    let paid: usize = told(&mut host).iter().map(|frame| frame.new).sum();
    assert_eq!((read.count(), paid), (3, codes));
}

/// The two halves of a press in the middle of the element `id`.
fn a_press(host: &mut ViewTest<Host>, id: &str) -> (MouseDownEvent, MouseUpEvent) {
    let (left, top, width, height) = rect(host, id);
    let position: Point<Pixels> =
        gpui::point(gpui::px(left + width / 2.0), gpui::px(top + height / 2.0));
    let (button, modifiers) = (MouseButton::Left, Modifiers::none());
    let down = MouseDownEvent {
        button,
        position,
        modifiers,
        click_count: 1,
        first_mouse: false,
    };
    let up = MouseUpEvent {
        button,
        position,
        modifiers,
        click_count: 1,
    };
    (down, up)
}

/// The same of the pointer: a press that began on the control of one text and ends on that of another is
/// for none of the two.
#[gpui::test]
fn a_press_for_one_text_copies_no_other(cx: &mut TestAppContext) {
    let view = before_lines(&[&of_field("richText", "t", "a", "")], 0);
    let (mut host, mut sets, tree) = with(cx, &view, &[("a", &a_code("first"))]);
    let (down, up) = a_press(&mut host, "area-t-text-copy-0");
    for (text, copies) in [("first", Some("first")), ("second", Some("first"))] {
        host.update(|_, window, cx| {
            window.dispatch_event(down.clone().to_platform_input(), cx);
        });
        let values = sets.set(&tree, &[("a", a_text(&a_code(text)))]);
        give(&mut host, &values);
        fill(&mut host);
        host.update(|_, window, cx| {
            window.dispatch_event(up.clone().to_platform_input(), cx);
        });
        assert_eq!(copied(&mut host).as_deref(), copies, "{text}");
    }
}
