//! The pace of a plugin's requests (`pacer` in the module's `prelude.js`), with the test as the
//! host ([`Desk`]). However much plugin code asks for, one delivery sends no more than the host
//! takes of one, and the rest follows, in order, as the answers come, each request only in a
//! delivery of the thing it was made for.

use geppio_plugin_api::ReplyError;
use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::limits;
use geppio_plugin_host::TurnEnd;
use geppio_plugin_host::broker::{OWED_ANSWERS, PROVIDER_CALLS};
use geppio_plugin_host::runtime::{MAX_TURN_FRAMES, TURN_BYTES, TURN_LOG_LINES};

use super::desk::{Desk, LEFT, NOTHING, UNANSWERED, news, number, open_the_gate, timer};

#[test]
fn a_thousand_requests_at_once_go_out_at_a_pace_and_settle_in_order() {
    let mut desk = Desk::new(
        r"const settled = [];
        for (let i = 0; i < 1000; i++) {
          geppio.storage.get('k').then(() => {
            settled.push(i);
            if (i === 999) geppio.log.info('in order: ' + settled.every((n, at) => n === at));
          });
        }",
    );
    assert_eq!(desk.open.len(), UNANSWERED);
    // One for each answer, until the last went out.
    for n in UNANSWERED..1_000 {
        assert_eq!(desk.answer_next(), Some(vec!["k".to_owned()]), "{n}");
        assert_eq!(desk.open.len(), UNANSWERED);
    }
    assert_eq!(desk.settle(), ["log in order: true"]);
    assert_eq!(desk.last, 1_000);
}

/// What one delivery sends has a size too: with about a mebiunit of requests sent, the others
/// wait for the next one. (Each character of the value takes six as JSON, so a request is large
/// and the plugin has few of them to look at.)
#[test]
fn large_requests_wait_for_the_next_delivery() {
    let mut desk = Desk::new(
        r"const large = '\u0001'.repeat(41000);
        for (let i = 0; i < 12; i++) geppio.storage.set('s' + i, large);",
    );
    let sets =
        |from: usize, to: usize| -> Vec<String> { (from..to).map(|i| format!("s{i}")).collect() };
    assert_eq!(desk.start[..5], sets(0, 5));
    assert_eq!(desk.start[5..], ["started"]);
    assert_eq!(desk.answer_next(), Some(sets(5, 10)));
    assert_eq!(desk.answer_next(), Some(sets(10, 12)));
}

/// The host judges a request by the delivery it comes in, so each goes out only in a delivery of
/// the thing it was made for: a call, an event or a timer's event, then the answers to what was
/// asked for it. The first goes out however many others wait; the second only as the first is
/// answered, whatever the start's answers let go meanwhile.
#[test]
fn a_request_goes_out_only_in_a_delivery_of_its_own_thing() {
    let mut desk = Desk::new(
        r"for (let i = 0; i < 400; i++) geppio.storage.get('start');
        const ask = () => { geppio.storage.get('first'); geppio.storage.get('second'); };
        const feed = { publisher: 'local', id: 'acme.feed' };
        geppio.timer.on('ask', ask);
        geppio.endpoints.handle({ kind: 'service', name: 'x.get', version: 1 },
          () => { ask(); return new Promise(() => {}); });
        geppio.endpoints.on({ provider: feed, name: 'feed.news', version: 1 }, ask);",
    );
    for kind in ["a timer's event", "an endpoint's event", "a call"] {
        assert_eq!(desk.open.len(), UNANSWERED, "{kind}");
        let begun = match kind {
            "a call" => desk.call(),
            "an endpoint's event" => desk.deliver(&news()),
            _ => desk.deliver(&timer("ask")),
        };
        assert_eq!(begun, ["first"], "{kind}");
        let first = desk.last;
        // One more than may is unanswered, so the start's next answer lets nothing go, and the
        // one after it lets one of the start's own go.
        assert_eq!(desk.answer_next(), Some(vec![]), "{kind}");
        assert_eq!(desk.answer_next(), Some(vec!["start".to_owned()]), "{kind}");
        assert_eq!(desk.answer(first), ["second"], "{kind}");
        assert_eq!(desk.answer_last(), NOTHING, "{kind}");
        assert_eq!(desk.answer_next().map(|said| said.len()), Some(2), "{kind}");
    }
}

#[test]
fn a_request_that_waits_and_is_given_up_just_leaves() {
    let mut desk = Desk::new(
        r"for (let i = 0; i < 300; i++) geppio.storage.get('start');
        geppio.timer.on('ask', () => {
          geppio.storage.get('first');
          const second = geppio.storage.get('second');
          geppio.storage.get('third');
          second.catch((error) => geppio.log.info('second: ' + error.code));
          geppio.log.info(geppio.cancel(second) + ', then ' + geppio.cancel(second));
        });",
    );
    assert_eq!(
        desk.deliver(&timer("ask")),
        ["first", "log true, then false", "log second: cancelled"]
    );
    let first = desk.last;
    assert_eq!(desk.answer(first), ["third"]);
}

/// One that waits may leave from any place of its line, also in another thing's delivery, and
/// those beside it go on in order, one that joins the line afterwards too.
#[test]
fn one_given_up_leaves_from_any_place_of_its_line() {
    for (given_up, rest) in [
        ("[1]", vec!["k2", "k3", "more"]),
        ("[2]", vec!["k1", "k3", "more"]),
        ("[3]", vec!["k1", "k2", "more"]),
        ("[2, 3]", vec!["k1", "more"]),
        ("[1, 2, 3]", vec!["more"]),
    ] {
        let mut desk = Desk::new(&format!(
            r"for (let i = 0; i < 256; i++) geppio.storage.get('start');
            const asked = [];
            geppio.timer.on('ask', () => {{
              for (let i = 0; i < 4; i++) asked.push(geppio.storage.get('k' + i));
              asked[0].then(() => geppio.storage.get('more'));
            }});
            geppio.timer.on('drop', () => {{
              for (const at of {given_up}) {{
                asked[at].catch(() => {{}});
                geppio.cancel(asked[at]);
              }}
            }});"
        ));
        assert_eq!(desk.deliver(&timer("ask")), ["k0"]);
        assert_eq!(desk.deliver(&timer("drop")), NOTHING, "{given_up}");
        for next in rest {
            assert_eq!(desk.answer_last(), [next], "{given_up}");
        }
        assert_eq!(desk.answer_last(), NOTHING, "{given_up}");
    }
}

/// The host is told of one that went out, and the next takes its place at once.
#[test]
fn giving_up_a_request_makes_room_for_the_next() {
    let mut desk = Desk::new(
        r"const all = [];
        for (let i = 0; i < 258; i++) all.push(geppio.storage.get('k' + i));
        all[0].catch(() => {});
        geppio.cancel(all[0]);",
    );
    assert_eq!(desk.start[255..], ["k255", "cancel 1", "k256", "started"]);
    assert_eq!(desk.answer_next(), Some(vec!["k257".to_owned()]));
}

/// Also when it is the only one of its thing that awaits an answer: given up in a delivery of
/// that thing, the next needs no answer to go.
#[test]
fn giving_up_the_only_request_of_this_delivery_lets_the_next_go() {
    let mut desk = Desk::new(
        r"for (let i = 0; i < 300; i++) geppio.storage.get('start');
        geppio.timer.on('ask', () => {
          const first = geppio.storage.get('first');
          first.catch(() => {});
          geppio.storage.get('second');
          geppio.cancel(first);
        });",
    );
    let cancel = format!("cancel {}", desk.last + 1);
    assert_eq!(
        desk.deliver(&timer("ask")),
        ["first", cancel.as_str(), "second"]
    );
}

/// The last request of a thing that is unanswered, given up from elsewhere while others wait
/// behind it: only a delivery about that thing lets them go, and nothing but this answer would
/// bring one. So the host is not told, the promise rejects at once, and the answer lets them go.
#[test]
fn the_requests_behind_one_given_up_elsewhere_still_go_out() {
    let mut desk = Desk::new(
        r"for (let i = 0; i < 300; i++) geppio.storage.get('start');
        let first;
        geppio.timer.on('ask', () => {
          first = geppio.storage.get('first');
          first.then(() => geppio.log.info('answered'), (error) => geppio.log.info(error.code));
          geppio.storage.get('second').then(() => geppio.log.info('second'));
          geppio.storage.get('third');
        });
        geppio.timer.on('drop', () => { geppio.cancel(first); });",
    );
    assert_eq!(desk.deliver(&timer("ask")), ["first"]);
    let first = desk.last;
    assert_eq!(desk.deliver(&timer("drop")), ["log cancelled"]);
    assert_eq!(desk.answer(first), ["second"]);
    let second = desk.last;
    assert_eq!(desk.answer(second), ["third", "log second"]);
    // With another one unanswered beside it the host is told: that one's answer comes.
    let third = desk.last;
    assert_eq!(desk.answer(third), NOTHING);
    while desk.open.len() + 2 > UNANSWERED {
        desk.answer_next();
    }
    assert_eq!(desk.deliver(&timer("ask")), ["first", "second"]);
    let cancel = format!("cancel {}", desk.last - 1);
    assert_eq!(
        desk.deliver(&timer("drop")),
        [cancel, "log cancelled".to_owned()]
    );
    let second = desk.last;
    assert_eq!(desk.answer(second), ["third", "log second"]);
}

/// The answer that still comes for a request given up so is nobody's, whatever it says.
#[test]
fn an_error_for_a_request_given_up_elsewhere_lets_the_next_go_too() {
    let mut desk = Desk::new(
        r"for (let i = 0; i < 300; i++) geppio.storage.get('start');
        let first;
        geppio.timer.on('ask', () => {
          first = geppio.storage.get('first');
          first.catch((error) => geppio.log.info(error.code));
          geppio.storage.get('second');
        });
        geppio.timer.on('drop', () => { geppio.cancel(first); });",
    );
    assert_eq!(desk.deliver(&timer("ask")), ["first"]);
    let first = desk.last;
    assert_eq!(desk.deliver(&timer("drop")), ["log cancelled"]);
    let refused = desk.answer_with(first, Err(ReplyError::Unavailable));
    assert_eq!(refused, ["second"]);
}

/// A value may run plugin code as it is written: what that code asks for was made first.
#[test]
fn a_request_made_while_another_is_written_goes_before_it() {
    let mut desk = Desk::new(
        r"for (let i = 0; i < 300; i++) geppio.storage.get('start');
        geppio.timer.on('ask', () => {
          geppio.storage.set('outer', { toJSON() { geppio.storage.get('inner'); return 1; } });
          geppio.storage.get('next');
        });",
    );
    assert_eq!(desk.deliver(&timer("ask")), ["inner"]);
    assert_eq!(desk.answer_last(), ["outer"]);
    assert_eq!(desk.answer_last(), ["next"]);
}

/// Asking and giving up again and again in one delivery sends what a delivery may: past that a
/// request is only dropped here, and keeps its place until its answer came. The next delivery
/// may send as much again.
#[test]
fn asking_and_giving_up_without_an_end_stays_within_a_turn() {
    for (value, rounds, requests, cancels) in [
        ("1", 1_500, 2 * UNANSWERED, UNANSWERED),
        (r"'\u0001'.repeat(41000)", 12, 5, 4),
    ] {
        let mut desk = Desk::new(&format!(
            "const value = {value};\n\
             geppio.timer.on('ask', () => {{\n\
               for (let i = 0; i < {rounds}; i++) {{\n\
                 const asked = geppio.storage.set('k', value);\n\
                 asked.catch(() => {{}});\n\
                 geppio.cancel(asked);\n\
               }}\n\
             }});"
        ));
        for delivery in 1..=2 {
            let turn = desk.turn(&timer("ask"));
            let bytes: usize = turn.frames().iter().map(<[u8]>::len).sum();
            assert!(bytes < TURN_BYTES / 4, "{bytes}");
            let said = desk.read(&turn);
            let told = said.iter().filter(|s| s.starts_with("cancel")).count();
            let sent = (said.len() - told, told);
            assert_eq!(sent, (requests, cancels), "{value}, delivery {delivery}");
            assert_eq!(desk.open.len(), requests - cancels, "{value}");
            assert_eq!(desk.settle(), NOTHING, "nothing waited: {value}");
        }
    }
}

/// With as many unanswered as an instance may be owed, which only handlers that the plugin itself
/// heaps up can bring about, one more is refused here and ends nothing.
#[test]
fn with_as_many_unanswered_as_may_be_a_request_is_refused_here() {
    let mut desk = Desk::new(
        r"for (let i = 0; i < 256; i++) geppio.storage.get('start');
        geppio.timer.on('ask', () => {
          const asked = geppio.storage.get('ask');
          asked.catch((error) => geppio.log.info(error.code + ' ' + error.budget));
        });",
    );
    for n in UNANSWERED..OWED_ANSWERS {
        assert_eq!(desk.deliver(&timer("ask")), ["ask"], "{n}");
    }
    assert_eq!(desk.open.len(), OWED_ANSWERS);
    let refused = ["log budgetExceeded pendingRequests"];
    assert_eq!(desk.deliver(&timer("ask")), refused);
    assert_eq!(desk.answer_next(), Some(vec![]));
    assert_eq!(desk.deliver(&timer("ask")), ["ask"]);
    assert_eq!(desk.deliver(&timer("ask")), refused);
}

#[test]
fn a_request_too_large_is_refused_in_its_place_and_the_next_goes() {
    let mut desk = Desk::new(
        r"for (let i = 0; i < 300; i++) geppio.storage.get('start');
        geppio.timer.on('ask', () => {
          geppio.storage.get('first');
          const large = geppio.storage.set('large', 'x'.repeat(300000));
          large.catch((error) => geppio.log.info(error.code + ' ' + error.budget));
          geppio.storage.get('third');
        });",
    );
    assert_eq!(desk.deliver(&timer("ask")), ["first"]);
    let first = desk.last;
    assert_eq!(
        desk.answer(first),
        ["third", "log budgetExceeded messageSize"]
    );
}

/// Settling a request may run plugin code there and then, a `then` it gave every object: what
/// that code asks for keeps to the pace as well.
#[test]
fn code_that_runs_as_a_request_settles_keeps_to_the_pace() {
    let mut desk = Desk::new(
        r"let more = 400;
        Object.defineProperty(Object.prototype, 'then', { get() {
          if (more > 0) { more--; geppio.storage.get('more'); }
        } });
        for (let i = 0; i < 300; i++) geppio.storage.get('k');",
    );
    while let Some((id, _)) = desk.open.pop_first() {
        let turn = desk.raw(format!(r#"{{"type":"reply","id":{id},"result":{{}}}}"#).as_bytes());
        desk.read(&turn);
        assert!(desk.open.len() <= UNANSWERED, "{}", desk.open.len());
    }
    assert_eq!(desk.last, 700, "all went out");
}

#[test]
fn tampering_with_built_ins_leaves_the_pace_as_it_is() {
    let mut desk = Desk::new(
        r"const no = () => { throw new Error('no'); };
        for (const name of ['first', 'last', 'before', 'after', 'thing', 'text', 'id', 'voided',
          'number', 'since', 'earlier', 'until', 'waits', 'reply']) {
          Object.defineProperty(Object.prototype, name, { get: no, set: no });
        }
        Map.prototype.get = () => undefined;
        Map.prototype.set = no;
        Map.prototype.delete = no;
        Reflect.apply = no;
        const asked = [];
        for (let i = 0; i < 300; i++) asked.push(geppio.storage.get('k' + i));
        asked[298].catch(() => {});
        geppio.cancel(asked[298]);",
    );
    assert_eq!(desk.open.len(), UNANSWERED);
    let rest = desk.settle();
    assert_eq!(rest.len(), 300 - UNANSWERED - 1);
    assert_eq!(rest.last().map(String::as_str), Some("k299"));
}

/// The largest delivery there can be: every call a provider may have, all waiting for one event
/// and each answering the largest value, beside as much as may go out of the longest characters
/// and of log lines. It is no flood.
#[test]
fn the_largest_delivery_fits_in_a_turn() {
    // Each line break takes two bytes as JSON, a control character of the log six, and the long one
    // three. The job asks for no more than goes out at once, since what waits would hold the
    // answers back.
    let value = (limits::VALUE_BYTES - 2) / 2;
    let source = format!(
        r"let open;
        const gate = new Promise((resolve) => {{ open = resolve; }});
        const handle = () => gate.then(() => '\n'.repeat({value}));
        geppio.endpoints.handle({{ kind: 'service', name: 'x.get', version: 1 }}, handle);
        const long = '\u20ac'.repeat(84000);
        geppio.timer.on('open', () => {{
          open();
          for (let i = 0; i < 13; i++) geppio.storage.set('k', long);
          for (let i = 0; i < 150; i++) geppio.log.info('\u0001'.repeat(2000));
        }});"
    );
    let mut desk = Desk::patient(&source);
    for _ in 0..PROVIDER_CALLS {
        assert_eq!(desk.call(), NOTHING);
    }
    let turn = desk.turn(&open_the_gate());
    assert!(
        matches!(turn.end(), TurnEnd::Settled { .. }),
        "{:?}",
        turn.end()
    );
    assert!(!turn.frames().flooded());
    let bytes: usize = turn.frames().iter().map(<[u8]>::len).sum();
    assert!((19 * 1_048_576..TURN_BYTES).contains(&bytes), "{bytes}");
    let of = |kind: &str| {
        let start = format!(r#"{{"type":"{kind}""#);
        let frames = turn.frames().iter();
        frames
            .filter(|bytes| bytes.starts_with(start.as_bytes()))
            .count()
    };
    assert_eq!(
        [of("reply"), of("request"), of("log")],
        [PROVIDER_CALLS, 13, TURN_LOG_LINES]
    );
}

/// The numbers of the pace, as the prelude has them, against what the host takes: what may be
/// unanswered at most, and the most one delivery sends.
#[test]
fn the_numbers_of_the_pace_fit_what_the_host_takes() {
    let [at_once, left, owed, units, lines, line] = [
        "UNANSWERED",
        "LEFT",
        "OWED",
        "TURN_UNITS",
        "TURN_LOG_LINES",
        "LOG_UNITS",
    ]
    .map(number);
    assert_eq!((at_once, left, owed), (UNANSWERED, LEFT, OWED_ANSWERS));

    // Beside them one for each thing under way: the start, the calls not answered, a handler of
    // each timer, and the handlers of events, all but the last waiting for calls.
    let [calls, timers] = [DEFAULTS.pending_calls(), DEFAULTS.timers()]
        .map(|n| usize::try_from(n).expect("a small number"));
    let unanswered = left + 1 + PROVIDER_CALLS + timers + calls + 1;
    assert_eq!(unanswered, 498);
    assert!(unanswered < OWED_ANSWERS);

    // As many requests as may be unanswered, one for each `cancel` and one whatever the pace;
    // the cancels; an answer to each call; and `started`.
    let frames = (left + at_once + 1) + at_once + PROVIDER_CALLS + 1;
    assert!(frames <= MAX_TURN_FRAMES, "{frames}");
    let short = 100;
    let requests = 3 * units + limits::FRAME_BYTES;
    let bytes = requests
        + at_once * short
        + PROVIDER_CALLS * limits::FRAME_BYTES
        + lines * (6 * line + short);
    assert!(bytes <= TURN_BYTES, "{bytes}");
}
