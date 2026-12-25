//! The answers a plugin gives to its calls, with the test as the host ([`Desk`]).
//!
//! When they go out: while a call is not answered, the host joins its caller to whatever the
//! plugin sends, and no longer once it is. So an answer waits (`pacer` in the module's
//! `prelude.js`) until no request waits that the plugin made since the call came and before its
//! handler ended, wherever it made it.
//!
//! And what they cost: a provider writes as many answers as others may ask for at once within the
//! time of one event, so what looks at all they hold is native.

use geppio_plugin_host::broker::PROVIDER_CALLS;

use super::desk::{Desk, LEFT, NOTHING, UNANSWERED, timer};

/// A plugin with as many requests unanswered as go out at once: whatever begins after it sends one
/// request, and what it asks besides waits. `code` goes on from there: `get` reads a key, `serve`
/// gives the handler of `x.get`.
fn busy(code: &str) -> Desk {
    let desk = Desk::new(&format!(
        "const get = (key) => geppio.storage.get(key);\n\
         const serve = (handler) =>\n\
           geppio.endpoints.handle({{ kind: 'service', name: 'x.get', version: 1 }}, handler);\n\
         geppio.timer.on('more', () => {{ get('more'); }});\n\
         for (let i = 0; i < 256; i++) get('start');\n\
         {code}"
    ));
    assert_eq!(desk.open.len(), UNANSWERED);
    desk
}

/// The same with so many unanswered that what a handler leaves as it ends waits as well.
fn crowded(code: &str) -> Desk {
    let mut desk = busy(code);
    while desk.open.len() < LEFT {
        assert_eq!(desk.deliver(&timer("more")), ["more"]);
    }
    desk
}

/// What a handler leaves waiting as it ends goes out there and then, and its caller has the answer
/// at once, however busy the plugin is. When that is too much, none of it goes before its turn:
/// the caller would wait all the same.
#[test]
fn what_a_handler_leaves_goes_out_with_its_answer() {
    let one_too_many = LEFT - UNANSWERED - 1;
    let the_rest = one_too_many - 2;
    let mut desk = busy(&format!(
        "const asks = [2, {one_too_many}, {the_rest}];
         serve(() => {{ for (let i = asks.shift(); i > 0; i--) get('k' + i); }});"
    ));
    assert_eq!(desk.call(), ["k2", "k1", "reply 1: null"]);
    assert_eq!(desk.call(), [format!("k{one_too_many}")]);
    let third = desk.call();
    assert_eq!(third.len(), the_rest + 1);
    assert_eq!(third.last().map(String::as_str), Some("reply 3: null"));
    assert_eq!(desk.open.len(), LEFT);
    let rest = desk.settle();
    assert_eq!(rest.len(), one_too_many);
    assert_eq!(rest.last().map(String::as_str), Some("reply 2: null"));
}

/// It goes in the delivery in which the last of them goes, after it. A call that came while they
/// waited, and asked nothing, is answered at once.
#[test]
fn a_call_is_answered_once_what_was_asked_for_it_went_out() {
    let mut desk = crowded(
        "let asks = ['a', 'b', 'c'];
         serve(() => { for (const key of asks) get(key); asks = []; return 'done'; });",
    );
    assert_eq!(desk.call(), ["a"]);
    let first = desk.last;
    assert_eq!(desk.call(), [r#"reply 2: "done""#]);
    assert_eq!(desk.answer(first), ["b"]);
    assert_eq!(desk.answer_last(), ["c", r#"reply 1: "done""#]);
}

/// A handler that waited for something the plugin asked for elsewhere goes on in the delivery of
/// that answer, and what it asks there waits in that thing's line.
#[test]
fn what_a_handler_asks_in_another_things_delivery_holds_its_answer() {
    let mut desk = crowded(
        "let settings;
         geppio.timer.on('ask', () => { settings = get('settings'); });
         serve(async () => { await settings; get('a'); get('b'); });",
    );
    assert_eq!(desk.deliver(&timer("ask")), ["settings"]);
    let settings = desk.last;
    assert_eq!(desk.call(), NOTHING);
    assert_eq!(desk.call(), NOTHING);
    assert_eq!(desk.answer(settings), ["a"]);
    assert_eq!(desk.answer_last(), ["b"]);
    assert_eq!(desk.answer_last(), ["a"]);
    assert_eq!(desk.answer_last(), ["b", "reply 1: null", "reply 2: null"]);
}

/// It holds the answer wherever the handler ends: here in the delivery of what the handler asked
/// for itself, while the last of what it asked for waits in the line of the other thing.
#[test]
fn what_waits_in_another_things_line_holds_the_answer_too() {
    let mut desk = crowded(
        "let settings;
         geppio.timer.on('ask', () => { settings = get('settings'); });
         serve(async () => {
           const own = get('own');
           await settings;
           get('a');
           get('b');
           await own;
         });",
    );
    assert_eq!(desk.deliver(&timer("ask")), ["settings"]);
    let settings = desk.last;
    assert_eq!(desk.call(), ["own"]);
    let own = desk.last;
    assert_eq!(desk.answer(settings), ["a"]);
    let a = desk.last;
    assert_eq!(desk.answer(own), NOTHING);
    assert_eq!(desk.answer(a), ["b", "reply 1: null"]);
}

/// So does one that a `cancel` in another thing's delivery wakes.
#[test]
fn what_a_handler_asks_once_a_cancel_wakes_it_holds_its_answer() {
    let mut desk = crowded(
        "let settings;
         geppio.timer.on('ask', () => { settings = get('settings'); });
         geppio.timer.on('drop', () => { get('own'); geppio.cancel(settings); });
         serve(async () => { try { await settings; } catch {} get('a'); get('b'); });",
    );
    assert_eq!(desk.deliver(&timer("ask")), ["settings"]);
    let cancel = format!("cancel {}", desk.last);
    assert_eq!(desk.call(), NOTHING);
    assert_eq!(desk.deliver(&timer("drop")), ["own", cancel.as_str()]);
    assert_eq!(desk.answer_last(), ["a"]);
    assert_eq!(desk.answer_last(), ["b", "reply 1: null"]);
}

/// What the plugin asked for before the call came is not for it: a job with much to ask holds no
/// caller's answer, however its requests and the handler's go out meanwhile.
#[test]
fn what_was_asked_before_a_call_came_does_not_hold_its_answer() {
    let mut desk = crowded(
        "geppio.timer.on('job', () => { for (let i = 1; i <= 4; i++) get('job ' + i); });
         let calls = 0;
         serve(async () => {
           if (++calls === 2) return 'at once';
           await get('a');
           get('b');
           get('c');
         });",
    );
    assert_eq!(desk.deliver(&timer("job")), ["job 1"]);
    let job = desk.last;
    assert_eq!(desk.call(), ["a"]);
    let handler = desk.last;
    assert_eq!(desk.call(), [r#"reply 2: "at once""#]);
    // One of the job's goes out while the handler works, and one after it ended.
    assert_eq!(desk.answer(job), ["job 2"]);
    let job = desk.last;
    assert_eq!(desk.answer(handler), ["b"]);
    let handler = desk.last;
    assert_eq!(desk.answer(job), ["job 3"]);
    assert_eq!(desk.answer(handler), ["c", "reply 1: null"]);
}

/// Nor is what it asks for after the handler ended: that neither holds the answer nor, as it goes
/// out, lets it go.
#[test]
fn what_is_asked_after_a_handler_ended_does_not_hold_its_answer() {
    let mut desk = crowded(
        "geppio.timer.on('job', () => { get('job'); });
         serve(() => { get('a').then(() => get('late')); get('b'); get('c'); });",
    );
    assert_eq!(desk.call(), ["a"]);
    let first = desk.last;
    assert_eq!(desk.deliver(&timer("job")), ["job"]);
    assert_eq!(desk.answer(first), ["b"]);
    assert_eq!(desk.answer_last(), ["c", "reply 1: null"]);
    assert_eq!(desk.answer_last(), ["late"]);
}

/// One that waits and is given up, or that turns out too large, never goes out.
#[test]
fn a_request_that_never_goes_out_holds_no_answer() {
    let mut desk = crowded(
        "let last;
         let large = false;
         geppio.timer.on('drop', () => { geppio.cancel(last); });
         serve(() => {
           get('a');
           last = large ? geppio.storage.set('large', 'x'.repeat(300000)) : get('b');
           last.catch(() => {});
           large = true;
         });",
    );
    assert_eq!(desk.call(), ["a"]);
    assert_eq!(desk.deliver(&timer("drop")), ["reply 1: null"]);
    assert_eq!(desk.call(), ["a"]);
    assert_eq!(desk.answer_last(), ["reply 2: null"]);
}

/// The answer is written as the handler ends, though it goes out later: what the plugin does to
/// its value afterwards changes nothing. An error waits as a value does, and so does what is told
/// of a value too large to send; and what a value asks for as it is written is waited for too.
#[test]
fn an_answer_that_waits_is_the_one_its_handler_gave() {
    let mut desk = crowded(
        "const value = { n: 1 };
         geppio.timer.on('later', () => { value.n = 2; });
         const give = [
           () => value,
           () => { throw new Error('no'); },
           () => 'x'.repeat(300000),
           () => ({ toJSON() { get('of the value'); return 'written'; } }),
         ];
         serve(() => { get('a'); get('b'); return give.shift()(); });",
    );
    for (call, answer) in [
        r#"{"n":1}"#,
        "failed, Error: no",
        "failed, GeppioError: budgetExceeded: messageSize",
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(desk.call(), ["a"]);
        let first = desk.last;
        assert_eq!(desk.deliver(&timer("later")), NOTHING);
        let answer = format!("reply {}: {answer}", call + 1);
        assert_eq!(desk.answer(first), ["b", answer.as_str()]);
    }
    assert_eq!(desk.call(), ["a"]);
    assert_eq!(desk.answer_last(), ["b"]);
    assert_eq!(
        desk.answer_last(),
        ["of the value", r#"reply 4: "written""#]
    );
}

/// An answer that waits is its text and no more: the input of its call, which may be as large, is
/// let go once the handler ended.
#[test]
fn an_answer_that_waits_keeps_nothing_of_its_call() {
    let mut desk = crowded(
        "let input;
         geppio.timer.on('look', () => geppio.log.info(typeof input.deref()));
         serve((given) => { input = new WeakRef(given); get('a'); get('b'); });",
    );
    assert_eq!(desk.call_with(r#"{"a":[]}"#), ["a"]);
    let first = desk.last;
    assert_eq!(desk.deliver(&timer("look")), ["log undefined"]);
    assert_eq!(desk.answer(first), ["b", "reply 1: null"]);
}

/// As many calls as a provider may have, each with requests of its own that wait and some that
/// are given up meanwhile: every one is answered, once, and nothing is left to wait for.
#[test]
fn every_call_is_answered_once_however_its_requests_leave() {
    let mut desk = crowded(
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
    let mut said = Vec::new();
    for _ in 0..PROVIDER_CALLS {
        said.extend(desk.call());
    }
    said.extend(desk.settle());
    let mut answers: Vec<String> = said
        .into_iter()
        .filter(|said| said.starts_with("reply"))
        .collect();
    let mut wanted: Vec<String> = (1..=PROVIDER_CALLS)
        .map(|call| format!("reply {call}: null"))
        .collect();
    answers.sort();
    wanted.sort();
    assert_eq!(answers, wanted);
    let last = format!("reply {}: null", PROVIDER_CALLS + 1);
    assert_eq!(desk.call().last(), Some(&last), "none waits any more");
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

/// What an answer holds is looked at member by member and character by character, and all that
/// callers ask for at once within the time of one delivery. The looks are native, so answers
/// take a few times as long as writing their texts alone; made by the prelude's own code, the
/// looks would take many times as long as that.
#[test]
fn answers_take_only_a_few_times_as_long_as_their_texts_alone() {
    let ratio = joined("records(1000)").ratio("answer", "write", call_it);
    assert!(ratio < 5.5, "{ratio:.2} times as long as writing them");
}

/// How long a delivery of such answers takes, and how many times as long as writing the same texts
/// without a look, by what each answer holds: up to the most records, and the most values, that
/// one may.
#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_the_time_of_a_plugins_answers() {
    const TIMES: usize = 5;
    for (what, value) in [
        ("3,000 small records", "records(3000)"),
        ("6,400 small records", "records(6400)"),
        ("65,519 numbers", "Array(65519).fill(7)"),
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
