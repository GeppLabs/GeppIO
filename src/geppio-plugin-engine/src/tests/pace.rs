//! The pace of a plugin's requests (`pacer` in the module's `prelude.js`), with the test as the
//! host ([`Desk`]). However much plugin code asks for, few requests await their answer at once and
//! one delivery sends no more than the host takes of one. The rest follows as the answers come, in
//! any delivery and by turns, each with the number of the delivery it was made in.

use geppio_plugin_api::ReplyError;
use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::limits;
use geppio_plugin_host::broker::{HELD_BUSY, OWED_ANSWERS, PROVIDER_CALLS};
use geppio_plugin_host::runtime::{MAX_TURN_FRAMES, TURN_BYTES, TURN_LOG_LINES};
use geppio_plugin_host::{Turn, TurnEnd};

use super::desk::{ASKED, CALLED, Desk, NOTHING, news, number, open_the_gate, timer};

/// What the next answer lets go.
fn next(desk: &mut Desk) -> Vec<String> {
    desk.answer_next().expect("something awaits its answer")
}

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
    assert_eq!(desk.open.len(), ASKED);
    assert_eq!(desk.start[ASKED..], ["held 1", "started"]);
    // One for each answer, until the last went out.
    for n in ASKED..999 {
        assert_eq!(next(&mut desk), ["k (1)"], "{n}");
        assert_eq!(desk.open.len(), ASKED);
    }
    assert_eq!(next(&mut desk), ["k (1)", "freed 1"]);
    assert_eq!(desk.settle(), ["log in order: true"]);
    assert_eq!(desk.last, 1_000);
}

/// What does not have to wait goes out as it is asked, and says nothing of a delivery.
#[test]
fn a_request_that_need_not_wait_names_no_delivery() {
    let mut desk = Desk::new(
        r"geppio.timer.on('ask', async () => {
          for (let i = 0; i < 3; i++) await geppio.storage.get('k' + i);
        });",
    );
    assert_eq!(desk.deliver(&timer("ask")), ["k0"]);
    assert_eq!(desk.answer_last(), ["k1"]);
    assert_eq!(desk.answer_last(), ["k2"]);
    assert_eq!(desk.answer_last(), NOTHING);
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
    let sets = |from: usize, to: usize| -> Vec<String> {
        (from..to).map(|i| format!("s{i} (1)")).collect()
    };
    assert_eq!(
        desk.start,
        ["s0", "s1", "s2", "s3", "s4", "held 1", "started"]
    );
    assert_eq!(next(&mut desk), sets(5, 10));
    let mut last = sets(10, 12);
    last.push("freed 1".to_owned());
    assert_eq!(next(&mut desk), last);
}

/// What waits of each thing (the start, a call, an event, a timer's event) stands in a line of its
/// own, and the lines take turns: however much one asks, another waits for one of its requests at a
/// time.
#[test]
fn what_waits_goes_out_by_turns_one_of_each_thing() {
    let mut desk = Desk::new(
        r"for (let i = 0; i < 400; i++) geppio.storage.get('start');
        const ask = () => { geppio.storage.get('first'); geppio.storage.get('second'); };
        const feed = { publisher: 'local', id: 'acme.feed' };
        geppio.timer.on('ask', ask);
        geppio.endpoints.handle({ kind: 'service', name: 'x.get', version: 1 },
          () => { ask(); return new Promise(() => {}); });
        geppio.endpoints.on({ provider: feed, name: 'feed.news', version: 1 }, ask);",
    );
    for (kind, n) in [
        ("a timer's event", 2),
        ("an endpoint's event", 3),
        ("a call", 4),
    ] {
        assert_eq!(desk.open.len(), ASKED, "{kind}");
        let begun = match kind {
            "a call" => desk.call(),
            "an endpoint's event" => desk.deliver(&news()),
            _ => desk.deliver(&timer("ask")),
        };
        assert_eq!(begun, [format!("held {n}")], "{kind}");
        assert_eq!(next(&mut desk), ["start (1)"], "{kind}");
        assert_eq!(next(&mut desk), [format!("first ({n})")], "{kind}");
        assert_eq!(next(&mut desk), ["start (1)"], "{kind}");
        let last = [format!("second ({n})"), format!("freed {n}")];
        assert_eq!(next(&mut desk), last, "{kind}");
    }
}

/// Calls to other plugins may take as long as their deadline, so they are counted apart: with as
/// many under way as there may be, what the plugin asks the host goes on.
#[test]
fn calls_that_wait_hold_up_no_other_request() {
    let mut desk = Desk::new(
        r"const target = { provider: { publisher: 'local', id: 'acme.feed' }, kind: 'service',
          name: 'feed.get', version: 1 };
        for (let i = 0; i < 33; i++) geppio.endpoints.call(target, i);
        geppio.timer.on('ask', () => { geppio.storage.get('k'); });",
    );
    assert_eq!(desk.start[CALLED..], ["held 1", "started"]);
    for _ in 0..ASKED {
        assert_eq!(desk.deliver(&timer("ask")), ["k"]);
    }
    assert_eq!(desk.deliver(&timer("ask")), ["held 2"]);
    assert_eq!(desk.open.len(), ASKED + CALLED);
    // An answer to a call makes room for the next call, one to another request for the other.
    assert_eq!(next(&mut desk), ["EndpointsCall (1)", "freed 1"]);
    let read = CALLED as u64 + 1;
    assert_eq!(desk.answer(read), ["k (2)", "freed 2"]);
}

/// Each delivery whose requests wait has a number of its own while few are open, so what is asked
/// for one caller is not judged by another; a job that goes on for long and always asks for more
/// keeps to its last one then.
#[test]
fn a_job_that_asks_for_more_and_more_keeps_to_few_numbers() {
    let mut desk = Desk::new(
        r"let left = 100;
        const more = () => {
          if (left-- > 0) for (let i = 0; i < 3; i++) geppio.storage.get('k').then(more);
        };
        for (let i = 0; i < 20; i++) geppio.storage.get('k').then(more);",
    );
    let of = |said: &str, what: &str| -> Option<u64> { said.strip_prefix(what)?.parse().ok() };
    let (mut numbers, mut most, mut again) = (vec![1], 1, 0);
    while let Some(said) = desk.answer_next() {
        for one in said {
            if let Some(n) = of(&one, "freed ") {
                numbers.retain(|open| *open != n);
            } else if let Some(n) = of(&one, "held ") {
                if numbers.contains(&n) {
                    assert_eq!(numbers.last(), Some(&n), "its last one");
                    again += 1;
                } else {
                    numbers.push(n);
                }
            }
            most = most.max(numbers.len());
        }
    }
    assert_eq!((most, numbers.len()), (number("OWN_NUMBER"), 0));
    assert!(again > 0, "it never went on with one");
    assert_eq!(desk.last, 20 + 300);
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
        ["held 2", "log true, then false", "log second: cancelled"]
    );
    assert_eq!(next(&mut desk), ["start (1)"]);
    assert_eq!(next(&mut desk), ["first (2)"]);
    assert_eq!(next(&mut desk), ["start (1)"]);
    assert_eq!(next(&mut desk), ["third (2)", "freed 2"]);
}

/// One that waits may leave from any place of its line, also in another thing's delivery, and
/// those beside it go on in order, one that joins the line afterwards too.
#[test]
fn one_given_up_leaves_from_any_place_of_its_line() {
    for (given_up, rest) in [
        ("[1]", vec!["k2", "k3"]),
        ("[2]", vec!["k1", "k3"]),
        ("[3]", vec!["k1", "k2"]),
        ("[2, 3]", vec!["k1"]),
        ("[1, 2, 3]", vec![]),
    ] {
        let mut desk = Desk::new(&format!(
            r"for (let i = 0; i < {ASKED}; i++) geppio.storage.get('start');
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
        assert_eq!(desk.deliver(&timer("ask")), ["held 1"]);
        assert_eq!(next(&mut desk), ["k0 (1)"]);
        let none_left = rest.is_empty();
        let dropped = desk.deliver(&timer("drop"));
        assert_eq!(dropped.is_empty(), !none_left, "{given_up}: {dropped:?}");
        // Each time the request that went out last is answered: `k0` first, which asks for more.
        for (at, key) in rest.iter().enumerate() {
            let mut said = vec![format!("{key} (1)")];
            if at + 1 == rest.len() {
                said.push("freed 1".to_owned());
            }
            if at == 0 {
                said.push("held 2".to_owned());
            }
            assert_eq!(desk.answer_last(), said, "{given_up}");
        }
        let more = if none_left {
            vec!["more"]
        } else {
            vec!["more (2)", "freed 2"]
        };
        assert_eq!(desk.answer_last(), more, "{given_up}");
        assert_eq!(desk.answer_last(), NOTHING, "{given_up}");
    }
}

/// The host is told of one that went out, and the next takes its place at once.
#[test]
fn giving_up_a_request_makes_room_for_the_next() {
    let mut desk = Desk::new(&format!(
        r"const all = [];
        for (let i = 0; i < {}; i++) all.push(geppio.storage.get('k' + i));
        all[0].catch(() => {{}});
        geppio.cancel(all[0]);",
        ASKED + 2
    ));
    assert_eq!(
        desk.start[ASKED - 1..],
        ["k15", "held 1", "cancel 1", "k16 (1)", "started"]
    );
    assert_eq!(next(&mut desk), ["k17 (1)", "freed 1"]);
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
    assert_eq!(desk.deliver(&timer("ask")), ["held 2"]);
    let of_the_job: Vec<String> = (0..6)
        .flat_map(|_| next(&mut desk))
        .filter(|said| said != "start (1)")
        .collect();
    assert_eq!(
        of_the_job,
        ["inner (2)", "outer (2)", "next (2)", "freed 2"]
    );
}

/// Asking and giving up again and again in one delivery sends what a delivery may: past that a
/// request is only dropped here, and keeps its place until its answer came. The number it takes for
/// those that wait is one, however often none is left of them. The next delivery may send as much
/// again.
#[test]
fn asking_and_giving_up_without_an_end_stays_within_a_turn() {
    let told = number("TURN_CANCELS");
    for (value, rounds, requests, cancels) in [
        ("1", 1_500, told + ASKED, told),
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
            let count = |what: &str| said.iter().filter(|s| s.starts_with(what)).count();
            let held = said.iter().filter(|s| **s == format!("held {delivery}"));
            assert_eq!(
                (count("k"), count("cancel"), held.count(), said.len()),
                (requests, cancels, 1, requests + cancels + 1),
                "{value}, delivery {delivery}"
            );
            assert_eq!(desk.open.len(), requests - cancels, "{value}");
            // Nothing waited: the next delivery only says that none of that one is left.
            assert_eq!(desk.settle(), [format!("freed {delivery}")], "{value}");
        }
    }
}

/// The answer that still comes for one given up so is nobody's, whatever it says, and lets the next
/// go.
#[test]
fn an_answer_for_a_request_given_up_too_late_lets_the_next_go() {
    let told = number("TURN_CANCELS");
    let mut desk = Desk::new(&format!(
        r"for (let i = 0; i <= {told}; i++) {{
          const asked = geppio.storage.get('dropped');
          asked.catch(() => {{}});
          geppio.cancel(asked);
        }}
        for (let i = 0; i < {ASKED}; i++) geppio.storage.get('k');"
    ));
    assert_eq!(desk.open.len(), ASKED);
    let (first, _) = desk.open.first_key_value().expect("one given up too late");
    let first = *first;
    assert_eq!(desk.open[&first], "dropped");
    let refused = desk.answer_with(first, Err(ReplyError::Unavailable));
    assert_eq!(refused, ["k (1)", "freed 1"]);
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
    assert_eq!(desk.deliver(&timer("ask")), ["held 2"]);
    assert_eq!(next(&mut desk), ["start (1)"]);
    assert_eq!(next(&mut desk), ["first (2)"]);
    assert_eq!(next(&mut desk), ["start (1)"]);
    let refused = "log budgetExceeded messageSize";
    assert_eq!(next(&mut desk), ["start (1)", refused]);
    assert_eq!(next(&mut desk), ["third (2)", "freed 2"]);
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
        assert!(desk.open.len() <= ASKED, "{}", desk.open.len());
    }
    assert_eq!(desk.last, 700, "all went out");
}

#[test]
fn tampering_with_built_ins_leaves_the_pace_as_it_is() {
    let mut desk = Desk::new(
        r"const no = () => { throw new Error('no'); };
        for (const name of ['first', 'last', 'before', 'after', 'thing', 'text', 'id', 'voided',
          'number', 'call', 'waits']) {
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
    assert_eq!(desk.open.len(), ASKED);
    let rest = desk.settle();
    assert_eq!(rest.len(), 300 - ASKED - 1 + 1);
    assert_eq!(rest[rest.len() - 2..], ["k299 (1)", "freed 1"]);
}

/// The largest delivery there can be: every call a provider may have, all waiting for one event
/// and each answering the largest value, beside as much as may go out of the longest characters
/// and of log lines. It takes a turn more than one, and none of them is a flood.
#[test]
fn the_largest_delivery_is_no_flood() {
    // Each line break takes two bytes as JSON, a control character of the log six, and the long one
    // three.
    let value = (limits::VALUE_BYTES - 2) / 2;
    let source = format!(
        r"let open;
        const gate = new Promise((resolve) => {{ open = resolve; }});
        const handle = () => gate.then(() => '\n'.repeat({value}));
        geppio.endpoints.handle({{ kind: 'service', name: 'x.get', version: 1 }}, handle);
        const long = '\u20ac'.repeat(84000);
        geppio.timer.on('open', () => {{
          open();
          for (let i = 0; i < 20; i++) geppio.storage.set('k', long);
          for (let i = 0; i < 150; i++) geppio.log.info('\u0001'.repeat(2000));
        }});"
    );
    let mut desk = Desk::patient(&source);
    for _ in 0..PROVIDER_CALLS {
        assert_eq!(desk.call(), NOTHING);
    }
    let turns = desk.turns(&open_the_gate());
    let end = turns.last().map(Turn::end);
    assert!(matches!(end, Some(TurnEnd::Settled { .. })), "{end:?}");
    assert_eq!(turns.len(), 2);
    assert!(!turns.iter().any(|turn| turn.frames().flooded()));
    let frames = || turns.iter().flat_map(|turn| turn.frames().iter());
    // All of it would fit in one turn.
    let bytes: usize = frames().map(<[u8]>::len).sum();
    assert!((19 * 1_048_576..TURN_BYTES).contains(&bytes), "{bytes}");
    let of = |kind: &str| {
        let start = format!(r#"{{"type":"{kind}""#);
        let of_it = frames().filter(|bytes| bytes.starts_with(start.as_bytes()));
        of_it.count()
    };
    assert_eq!(
        [of("reply"), of("request"), of("held"), of("log")],
        [PROVIDER_CALLS, 13, 1, TURN_LOG_LINES]
    );
}

/// The numbers of the pace, as the prelude has them, against what the host takes: what may be
/// unanswered and open at most, and the most one delivery sends.
#[test]
fn the_numbers_of_the_pace_fit_what_the_host_takes() {
    let [asked, called, own, units, cancels, lines, line] = [
        "ASKED",
        "CALLED",
        "OWN_NUMBER",
        "TURN_UNITS",
        "TURN_CANCELS",
        "TURN_LOG_LINES",
        "LOG_UNITS",
    ]
    .map(number);
    assert_eq!((asked, called), (ASKED, CALLED));
    let most = usize::try_from(DEFAULTS.pending_calls()).expect("a small number");
    assert_eq!(called, most, "no call is refused for how many there are");
    let unanswered = asked + called;
    assert!(unanswered < OWED_ANSWERS);

    // With so many numbers open, nothing more begins; and each answer that comes then may be of a
    // thing of which nothing waited.
    assert!(own <= HELD_BUSY);
    let open = HELD_BUSY + unanswered + 1;
    assert!(open <= limits::HELD_OPEN, "{open}");

    // As many requests as may be unanswered, and one for each `cancel`; the cancels; what is said
    // of the numbers; an answer to each call; and `started`.
    let frames = (unanswered + cancels) + cancels + (1 + open) + PROVIDER_CALLS + 1;
    assert!(frames <= MAX_TURN_FRAMES, "{frames}");
    let short = 100;
    let bytes = 3 * units
        + limits::FRAME_BYTES
        + frames * short
        + PROVIDER_CALLS * limits::FRAME_BYTES
        + lines * (6 * line + short);
    assert!(bytes <= TURN_BYTES, "{bytes}");
}
