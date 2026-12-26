//! The answers a plugin gives to its calls, with the test as the host ([`Desk`]).
//!
//! When they go out: as the handler ends, whatever the plugin still has to ask. What it asked for
//! the caller and could not send yet names the delivery it was made in (`pacer` in the module's
//! `prelude.js`), so the host knows whose it is without the answer waiting for it.
//!
//! And what they cost: a provider writes as many answers as others may ask for at once, all of them
//! in one delivery when they waited for the same. What looks at all they hold is native, and when
//! they are very large the delivery takes several turns, each within the time of an event.

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_host::broker::PROVIDER_CALLS;
use geppio_plugin_host::runtime::Breach;
use geppio_plugin_host::{Turn, TurnEnd};

use super::desk::{ASKED, Desk, NOTHING, open_the_gate, timer};

/// A plugin with as many requests unanswered as there may be and more that wait, which its start
/// made. `code` goes on from there: `get` reads a key, `serve` gives the handler of `x.get`.
fn busy(code: &str) -> Desk {
    let desk = Desk::new(&format!(
        "const get = (key) => geppio.storage.get(key);\n\
         const serve = (handler) =>\n\
           geppio.endpoints.handle({{ kind: 'service', name: 'x.get', version: 1 }}, handler);\n\
         for (let i = 0; i < {}; i++) get('start');\n\
         {code}",
        ASKED + 10
    ));
    assert_eq!(desk.open.len(), ASKED);
    desk
}

/// Its caller has the answer in the delivery in which the handler ends; what the handler asked for
/// follows by turns, each with the number of the delivery of its call.
#[test]
fn an_answer_waits_for_nothing_the_plugin_asked() {
    let mut desk = busy("serve(() => { get('a'); get('b'); return 'done'; });");
    assert_eq!(desk.call(), ["held 2", r#"reply 1: "done""#]);
    assert_eq!(desk.call(), ["held 3", r#"reply 2: "done""#]);
    let rest = desk.settle();
    let of_the_calls: Vec<&str> = rest
        .iter()
        .map(String::as_str)
        .filter(|said| !said.ends_with("(1)") && *said != "freed 1")
        .collect();
    assert_eq!(
        of_the_calls,
        ["a (2)", "a (3)", "b (2)", "freed 2", "b (3)", "freed 3"]
    );
}

/// So does an error, and so does what is told of a value too large to send. What a value asks for
/// as it is written is of its call as well.
#[test]
fn whatever_a_handler_gives_is_its_answer_at_once() {
    let mut desk = busy(
        "const give = [
           () => ({ n: 1 }),
           () => { throw new Error('no'); },
           () => 'x'.repeat(300000),
           () => ({ toJSON() { get('of the value'); return 'written'; } }),
         ];
         serve(() => give.shift()());",
    );
    assert_eq!(desk.call(), [r#"reply 1: {"n":1}"#]);
    assert_eq!(desk.call(), ["reply 2: failed, Error: no"]);
    assert_eq!(desk.call(), ["reply 3: too large"]);
    assert_eq!(desk.call(), ["held 2", r#"reply 4: "written""#]);
    assert!(desk.settle().contains(&"of the value (2)".to_owned()));
}

/// As many calls as a provider may have, each with requests that wait and some that are given up:
/// every one is answered in its own delivery, and all that was not given up goes out.
#[test]
fn every_call_is_answered_once_however_much_waits() {
    let mut desk = busy(
        "let calls = 0;
         serve(() => {
           const turn = calls++;
           for (let i = 0; i < 6; i++) {
             const asked = get('k');
             asked.catch(() => {});
             if (i % 3 === turn % 3) geppio.cancel(asked);
           }
         });",
    );
    for call in 1..=PROVIDER_CALLS {
        let said = desk.call();
        let answers: Vec<&String> = said.iter().filter(|s| s.starts_with("reply")).collect();
        assert_eq!(answers, [&format!("reply {call}: null")]);
    }
    let rest = desk.settle();
    let sent = rest.iter().filter(|said| said.starts_with("k (")).count();
    assert_eq!(sent, 4 * PROVIDER_CALLS);
    assert!(!rest.iter().any(|said| said.starts_with("reply")));
}

/// A plugin whose handlers of `x.get` all wait for one gate. Its timer `answer` opens it for them
/// to answer `value`, a JavaScript expression (`records(count)` makes small ones); its timer
/// `write`, for them to write the same text themselves and answer `null`.
fn joined(value: &str) -> Desk {
    Desk::patient(&format!(
        "const records = (length) =>\n\
           Array.from({{ length }}, (_, i) => ({{ id: i, name: 'n' + i, done: i % 2 === 0 }}));\n\
         const value = {value};\n\
         let gate, open;\n\
         const shut = () => {{ gate = new Promise((resolve) => {{ open = resolve; }}); }};\n\
         shut();\n\
         const opens = (name, give) => geppio.timer.on(name, () => {{ open(give); shut(); }});\n\
         opens('answer', () => value);\n\
         opens('write', () => {{ JSON.stringify(value); return null; }});\n\
         geppio.endpoints.handle({{ kind: 'service', name: 'x.get', version: 1 }},\n\
           () => gate.then((give) => give()));"
    ))
}

/// Calls it as often as a provider may be called at once; every handler waits.
fn call_it(desk: &mut Desk) {
    for _ in 0..PROVIDER_CALLS {
        assert_eq!(desk.call(), NOTHING);
    }
}

/// A plugin whose handlers of `x.get` all wait for its timer `open`, to answer a list of nearly the
/// most that a value for another plugin may weigh. `then` is what the timer goes on with, once the
/// jobs that write them all have come.
fn laden(then: &str) -> Desk {
    let mut desk = Desk::new(&format!(
        "let open;
         const gate = new Promise((resolve) => {{ open = resolve; }});
         geppio.endpoints.handle({{ kind: 'service', name: 'x.get', version: 1 }},
           () => gate.then(() => Array(4500).fill([])));
         geppio.timer.on('open', async () => {{
           open();
           for (let i = 0; i < 20; i++) await null;
           {then}
         }});"
    ));
    call_it(&mut desk);
    desk
}

/// The answers of a delivery that weigh more than one turn writes: the turn ends between two of
/// them, and the host goes on with the delivery until each went out, once and in order. What the
/// plugin asks for in a later turn is still of that delivery, so it says no number.
#[test]
fn the_heaviest_answers_go_out_over_several_turns() {
    let mut desk = laden("geppio.storage.get('after');");
    let turns = desk.turns(&open_the_gate());
    let said: Vec<Vec<String>> = turns.iter().map(|turn| desk.read(turn)).collect();
    // Seventeen weigh more than a turn writes, sixteen do not.
    let sizes: Vec<usize> = said.iter().map(Vec::len).collect();
    assert_eq!(sizes, [17, 17, 17, PROVIDER_CALLS - 3 * 17 + 1]);
    let mut said = said.iter().flatten();
    for id in 1..=PROVIDER_CALLS {
        let answer = format!("reply {id}: [[],[],");
        assert!(said.next().is_some_and(|one| one.starts_with(&answer)));
    }
    assert_eq!(said.collect::<Vec<_>>(), ["after"]);
    // The next delivery is like any.
    assert_eq!(desk.answer_last(), NOTHING);
}

/// Each of those turns has the time of an event, and no more: code that does not end in the last of
/// them is ended there, and what the turns before it sent went out.
#[test]
fn a_turn_that_goes_on_has_the_time_of_an_event() {
    let mut desk = laden("for (;;);");
    let turns = desk.turns(&open_the_gate());
    let ends: Vec<TurnEnd> = turns.iter().map(Turn::end).collect();
    let [first @ .., last] = ends.as_slice() else {
        panic!("no turn");
    };
    assert_eq!(first.len(), 3);
    assert_eq!(*last, TurnEnd::Breach(Breach::Time));
    let spent = DEFAULTS.event_ms() * 1_000;
    for end in first {
        assert!(matches!(end, TurnEnd::More { used_us } if *used_us < spent));
    }
    assert!(desk.plugin.instance.memory_bytes().is_none(), "disposed");
}

/// What a plugin sends that is no answer goes out at its own pace, and does not end a turn however
/// much it weighs; nor do small answers, however many.
#[test]
fn only_much_to_answer_takes_more_turns_than_one() {
    let mut desk = Desk::new(
        "let open;
         const gate = new Promise((resolve) => { open = resolve; });
         geppio.endpoints.handle({ kind: 'service', name: 'x.get', version: 1 }, () => gate);
         const heavy = Array(4500).fill([]);
         geppio.timer.on('tell', async () => {
           for (let i = 0; i < 40; i++) {
             geppio.endpoints.emit({ name: 'x.news', version: 1 }, heavy);
             await null;
           }
           open('done');
         });",
    );
    call_it(&mut desk);
    let said = desk.deliver(&timer("tell"));
    let answers = said.iter().filter(|one| one.ends_with(r#": "done""#));
    assert_eq!(answers.count(), PROVIDER_CALLS);
}

/// What an answer holds is looked at member by member and character by character, and all that
/// callers ask for at once within one delivery. The looks are native, so answers
/// take a few times as long as writing their texts alone; made by the prelude's own code, the
/// looks would take many times as long as that.
#[test]
fn answers_take_only_a_few_times_as_long_as_their_texts_alone() {
    let ratio = joined("records(1000)").ratio("answer", "write", call_it);
    assert!(ratio < 5.5, "{ratio:.2} times as long as writing them");
}

/// How long a delivery of such answers takes, and how many times as long as writing the same texts
/// without a look, by what each answer holds: up to nearly as many records, and as many values, as
/// one may.
#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_the_time_of_a_plugins_answers() {
    const TIMES: usize = 5;
    for (what, value) in [
        ("1,000 small records", "records(1000)"),
        ("1,680 small records", "records(1680)"),
        ("20,000 numbers", "Array(20000).fill(7)"),
        ("250,000 characters", "'x'.repeat(250000)"),
        (
            "80,000 characters of three bytes",
            r"'\u20ac'.repeat(80000)",
        ),
    ] {
        let mut desk = joined(value);
        let ratio = desk.ratio("answer", "write", call_it);
        let mut size = 0;
        let mut times = [0.0; TIMES];
        for time in &mut times {
            call_it(&mut desk);
            (*time, size) = desk.timed("answer");
        }
        times.sort_by(f64::total_cmp);
        println!(
            "measured: {PROVIDER_CALLS} answers of {what}, {} bytes each: {:.0} ms, at most {:.0} \
             ms; {ratio:.2} times as long as writing them",
            size / PROVIDER_CALLS,
            times[TIMES / 2] * 1_000.0,
            times[TIMES - 1] * 1_000.0
        );
    }
}
