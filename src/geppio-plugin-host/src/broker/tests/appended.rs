//! `ui.append`: a piece goes at the end of the text that the plugin has, or changes nothing. What it
//! makes is a value like any other of `surfaces.rs`'s.

use geppio_plugin_api::protocol::{InvalidReason, LogLevel, ReplyError, SourceValue};
use geppio_plugin_api::{Budget, FieldName, Pointer, limits};

use super::desk::*;
use super::*;
use crate::broker::{InterfaceChange, Placement, RESTART_WAITS_MS};

type Answer = Result<Value, ReplyError>;

fn done() -> Answer {
    Ok(json!(null))
}

/// Refused at the member `at` of the request.
fn wrong(at: &str) -> Answer {
    Err(ReplyError::Invalid {
        reason: InvalidReason::Params,
        field: Some(Pointer::root().key(at)),
    })
}

/// The value of `field` in what the interface takes, which is of one source: `None` when it takes
/// nothing.
fn given(desk: &mut Desk, field: &str, at: Now) -> Option<SourceValue> {
    match desk.changes(at).as_slice() {
        [] => None,
        [InterfaceChange::Values { values, .. }] => {
            values.get(&FieldName::parse(field).unwrap()).cloned()?
        }
        other => panic!("not one source: {} changes", other.len()),
    }
}

/// Everything that waits for `guest` at `at`, which is an answer each: what became of its requests.
fn answers(desk: &mut Desk, guest: &Guest, at: Now) -> Vec<Answer> {
    let frames = guest.frames_at(&mut desk.broker, at).into_iter();
    let answers = frames.map(|frame| match frame {
        ToGuest::Reply { outcome, .. } => outcome.map(|value| value.value().clone()),
        other => panic!("not an answer: {other:?}"),
    });
    answers.collect()
}

fn no_room() -> Answer {
    Err(ReplyError::BudgetExceeded(Budget::UiValues))
}

/// What the host wrote in the plugin's log.
fn log(desk: &Desk) -> Vec<(LogLevel, String)> {
    let lines = desk.broker.log(desk.agents);
    lines
        .map(|line| (line.level(), line.raw().to_owned()))
        .collect()
}

#[test]
fn a_piece_goes_at_the_end_and_the_interface_takes_one_value() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    // It begins a text where there is none, or a flag. An emoji is two units.
    let mut ask = |desk: &mut Desk, call| desk.ask(&mut guest, call, now());
    for (at, piece) in [
        (0, "One"),
        (3, ", "),
        (5, ""),
        (5, "\u{1f600}"),
        (7, "\u{e9}\n"),
        (9, "end"),
    ] {
        assert_eq!(ask(&mut desk, append("answer", at, piece)), done(), "{at}");
    }
    let whole = SourceValue::text("One, \u{1f600}\u{e9}\nend");
    assert_eq!(given(&mut desk, "answer", now()), whole);
    assert_eq!(ask(&mut desk, append("answer", 12, "")), done());
    assert_eq!(
        given(&mut desk, "answer", now()),
        None,
        "nothing came to it"
    );
    let flag = values_of(vec![("answer", Some(SourceValue::Flag(true)))]);
    assert_eq!(ask(&mut desk, flag), done());
    assert_eq!(ask(&mut desk, append("answer", 0, "")), done());
    assert_eq!(given(&mut desk, "answer", now()), SourceValue::text(""));
}

/// Of two that begin at one place the second is refused, and so is one of a run that does not know
/// what an earlier one left.
#[test]
fn a_piece_that_does_not_go_on_from_the_end_changes_nothing() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    let begin = values(&[("answer", Some("One \u{1f600}"))]);
    assert_eq!(desk.ask(&mut guest, begin, now()), done());
    assert_eq!(
        given(&mut desk, "answer", now()),
        SourceValue::text("One \u{1f600}")
    );
    // As bytes it has 8, and as characters 5.
    for at in [0, 4, 5, 7, 8, limits::UI_TEXT_UNITS] {
        let answer = desk.ask(&mut guest, append("answer", at, "x"), now());
        assert_eq!(answer, wrong("at"), "{at}");
    }
    let other = desk.ask(&mut guest, append("other", 1, "x"), now());
    assert_eq!(other, wrong("at"), "a field without a text");
    assert_eq!(desk.changes(now()), []);
    let line = (LogLevel::Warn, "ui.append /at: Length".to_owned());
    assert_eq!(log(&desk), vec![line; 7]);
    for (at, expected) in [(6, done()), (6, wrong("at")), (9, done())] {
        let answer = desk.ask(&mut guest, append("answer", at, " by"), now());
        assert_eq!(answer, expected);
    }
    assert_eq!(
        given(&mut desk, "answer", now()),
        SourceValue::text("One \u{1f600} by by")
    );
    // The values outlive a run that failed.
    guest.raw(&mut desk.broker, "{}");
    let later = at(RESTART_WAITS_MS[0]);
    desk.broker.tick(later);
    let mut again = Guest::start(&mut desk.broker, desk.agents);
    desk.takes(&again, later);
    for (at, expected) in [(0, wrong("at")), (12, done())] {
        let answer = desk.ask(&mut again, append("answer", at, "New"), later);
        assert_eq!(answer, expected, "{at}");
    }
}

/// The place is a length, so a piece for a text that is no longer there goes at the end of another
/// one that is as long. Whoever gives the field another text has the pieces before it answered.
#[test]
fn a_piece_goes_at_the_end_of_any_text_that_is_as_long() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    let mut ask = |desk: &mut Desk, call| desk.ask(&mut guest, call, now());
    let set = |text: &str| values(&[("answer", Some(text))]);
    assert_eq!(ask(&mut desk, set("The first")), done());
    assert_eq!(ask(&mut desk, set("The other")), done());
    assert_eq!(ask(&mut desk, append("answer", 9, " one")), done());
    let whole = SourceValue::text("The other one");
    assert_eq!(given(&mut desk, "answer", now()), whole);
    assert_eq!(ask(&mut desk, set("The third one is longer")), done());
    assert_eq!(ask(&mut desk, append("answer", 13, "!")), wrong("at"));
}

/// With its surface out of view or closed a text grows as well, as a value is set then: what comes
/// into view has the whole.
#[test]
fn a_text_grows_where_nobody_sees_it() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    let mut there = 0;
    for placement in [Placement::Hidden, Placement::Closed, Placement::Shown] {
        desk.place("agents", placement, now());
        desk.takes(&guest, now());
        let piece = format!("{placement:?} ");
        let answer = desk.ask(&mut guest, append("answer", there, &piece), now());
        assert_eq!(answer, done(), "{placement:?}");
        there += piece.len();
    }
    let whole = SourceValue::text("Hidden Closed Shown ");
    assert_eq!(given(&mut desk, "answer", now()), whole);
}

/// Each piece makes the whole anew, so what those of one delivery make has an end: a script that
/// sends letter after letter to a long text would keep the host copying. An empty one makes
/// nothing, and the next delivery has all of it again.
#[test]
fn what_the_pieces_of_a_delivery_make_has_an_end() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    let (units, step) = (240_000, 80_000);
    for at in (0..units).step_by(step) {
        let piece = append("a", at, &"\u{4e00}".repeat(step));
        assert_eq!(desk.ask(&mut guest, piece, now()), done(), "{at}");
    }
    let fit = limits::UI_APPENDED_BYTES / (3 * units);
    assert_eq!(fit, 23);
    let mut request = |desk: &mut Desk, field: &str, at: usize, piece: &str| {
        guest.request(&mut desk.broker, append(field, at, piece));
    };
    for _ in 0..40 {
        request(&mut desk, "a", units, "");
    }
    for n in 0..fit {
        request(&mut desk, "a", units + n, "x");
    }
    // The text is judged before the room, and a small one still finds some.
    request(&mut desk, "a", units + fit, "x");
    request(&mut desk, "a", units, "x");
    request(&mut desk, "a", units + fit, "");
    request(&mut desk, "b", 0, "x");
    let answers = answers(&mut desk, &guest, now());
    let (made, past) = answers.split_at(40 + fit);
    assert_eq!(made, vec![done(); 40 + fit]);
    assert_eq!(past, [no_room(), wrong("at"), done(), done()]);
    let next = append("a", units + fit, "y");
    assert_eq!(desk.ask(&mut guest, next, now()), done());
    let whole = format!("{}{}y", "\u{4e00}".repeat(units), "x".repeat(fit));
    assert_eq!(given(&mut desk, "a", now()), SourceValue::text(&whole));
}

#[test]
fn a_text_grows_to_its_length_and_to_the_room_of_the_plugin() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    // Three bytes and one unit each, so three requests bring what one text may have.
    let han = |units: usize| "\u{4e00}".repeat(units);
    let max = limits::UI_TEXT_UNITS;
    let step = 80_000;
    let mut second = 0;
    let mut ask = |desk: &mut Desk, call: MethodCall| {
        second += 1;
        desk.ask(&mut guest, call, at(second * 1_000))
    };
    for at in (0..max).step_by(step) {
        let piece = han(step.min(max - at));
        assert_eq!(ask(&mut desk, append("a", at, &piece)), done(), "{at}");
    }
    assert_eq!(ask(&mut desk, append("a", max, "x")), wrong("text"));
    assert_eq!(ask(&mut desk, append("a", max, "")), done());
    let long = (LogLevel::Warn, "ui.append /text: TooLong".to_owned());
    assert_eq!(log(&desk), [long]);
    let whole = SourceValue::text(&han(max));
    assert_eq!(given(&mut desk, "a", at(60_000)), whole);
    // Its names count too, and what is refused leaves the text as it was.
    let held = "agentsa".len() + 3 * max;
    let room = limits::UI_VALUES_BYTES - held - "agentsb".len();
    let mut there = 0;
    while there < room {
        let piece = "x".repeat(200_000.min(room - there));
        assert_eq!(ask(&mut desk, append("b", there, &piece)), done());
        there += piece.len();
    }
    assert_eq!(ask(&mut desk, append("b", there, "x")), no_room());
    let whole = SourceValue::text(&"x".repeat(room));
    assert_eq!(given(&mut desk, "b", at(60_000)), whole);
    // What finds no room is not made, so it takes nothing of what a delivery may make.
    let more = limits::UI_APPENDED_BYTES / room + 1;
    let piece = append("b", room, "x");
    let mut calls = vec![piece.clone(); more];
    calls.extend([values(&[("a", None)]), piece]);
    for call in calls {
        guest.request_at(&mut desk.broker, call, at(60_000));
    }
    let answers = answers(&mut desk, &guest, at(60_000));
    assert_eq!(answers[..more], vec![no_room(); more]);
    assert_eq!(answers[more..], [done(), done()]);
}

/// The whole text stands in the status item, so the whole keeps the rule of a label.
#[test]
fn a_piece_keeps_the_rule_of_the_status_items_text() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    let mut ask = |desk: &mut Desk, call| desk.ask(&mut guest, call, now());
    assert_eq!(ask(&mut desk, append("state", 0, "3")), done());
    assert_eq!(ask(&mut desk, append("state", 1, " running")), done());
    let running = SourceValue::text("3 running");
    assert_eq!(given(&mut desk, "state", now()), running);
    let long = "x".repeat(limits::NAME_UNITS - 8);
    for piece in ["\n", " ", &long] {
        assert_eq!(ask(&mut desk, append("state", 9, piece)), wrong("text"));
    }
    assert_eq!(desk.changes(now()), [], "the last good one stays");
    let line = |why: &str| (LogLevel::Warn, format!("ui.append /text: {why}"));
    assert_eq!(log(&desk), ["Character", "Edge", "TooLong"].map(line));
    assert_eq!(ask(&mut desk, append("note", 0, "\n")), done(), "elsewhere");
    // Two pieces that are nothing by themselves do not make the host's name there.
    assert_eq!(ask(&mut desk, values(&[("state", None)])), done());
    assert_eq!(ask(&mut desk, append("state", 0, "Gepp")), done());
    assert_eq!(ask(&mut desk, append("state", 4, "IO")), wrong("text"));
    let last = log(&desk).pop().map(|(_, line)| line);
    assert_eq!(last.as_deref(), Some("ui.append /text: Reserved"));
    assert_eq!(given(&mut desk, "state", now()), SourceValue::text("Gepp"));
}
