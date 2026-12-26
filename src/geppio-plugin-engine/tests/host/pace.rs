//! The pace the prelude gives a plugin's requests, behind the real broker. However many handlers
//! wait for one answer, and whatever each asks for once it came, the plugin goes on, and nothing it
//! asked for is refused for coming too soon; a request that had to wait is judged as what it was
//! made for, not as what the plugin does meanwhile; and a caller that gives up and calls again uses
//! up its own places, never another's.

use geppio_plugin_host::broker::START_MS;

use super::*;

/// An endpoint as a manifest exposes it.
pub(super) fn exposed(kind: &str, name: &str) -> String {
    format!(
        r#"{{"kind": "{kind}", "name": "{name}", "version": 1, "protected": false,
            "purpose": {{"en": "Works for a test."}}}}"#
    )
}

/// An endpoint of `provider` as another plugin's manifest consumes it.
pub(super) fn consumed(provider: &str, kind: &str, name: &str) -> String {
    format!(
        r#"{{"provider": {{"publisher": "local", "id": "{provider}"}}, "kind": "{kind}",
            "name": "{name}", "version": 1, "purpose": {{"en": "Works for a test."}}}}"#
    )
}

/// Pumps until two pumps in a row find nothing to run, two seconds passing between any two: a
/// plugin that asked past its pace may have nothing now and go on by the next one. No tick: no
/// timer fires and no call times out meanwhile.
#[expect(clippy::panic, reason = "a test helper fails the test it runs")]
pub(super) fn unhurried(lab: &mut Lab) {
    let mut quiet = false;
    for _ in 0..1_000 {
        let runs = lab.seen.runs.get();
        let done = lab.host.pump(PUMP_MS) == Pumped::Done;
        let still = done && lab.seen.runs.get() == runs;
        if still && quiet {
            return;
        }
        quiet = still;
        lab.clock.pass(2_000, 0);
    }
    panic!("the pumps never ran out of work");
}

/// Its handlers wait for the answer its timer asks for; then each reads `READS` times and waits
/// for all of them. With the last it logs how many handlers ended and how many reads were done.
const BUSY: &str = r#"
let open;
const gate = new Promise((resolve) => { open = resolve; });
let begun = 0;
let ended = 0;
let done = 0;
async function work() {
  begun++;
  await gate;
  const reads = [];
  for (let i = 0; i < READS; i++) reads.push(geppio.storage.get("k"));
  for (const read of await Promise.allSettled(reads)) {
    if (read.status === "fulfilled") done++;
  }
  if (++ended === begun) geppio.log.info(`${ended} handlers: ${done} read`);
}
const feed = { publisher: "local", id: "acme.feed" };
geppio.endpoints.handle({ kind: "service", name: "work", version: 1 }, work);
geppio.endpoints.on({ provider: feed, name: "feed.news", version: 1 }, work);
geppio.timer.on("open", async () => {
  await geppio.storage.get("k");
  open();
});
await geppio.timer.set("open", { afterMs: 3000 });
"#;

/// It calls the busy plugin `CALLS` times as it starts and logs how many were answered.
const CALLER: &str = r#"
const busy = { publisher: "local", id: "acme.busy" };
const calls = [];
for (let i = 0; i < CALLS; i++) {
  calls.push(geppio.endpoints.call({ provider: busy, kind: "service", name: "work", version: 1 }, null));
}
Promise.allSettled(calls).then((all) => {
  geppio.log.info(`${all.filter((one) => one.status === "fulfilled").length} answered`);
});
"#;

/// It tells `FIRST` news as it starts and `MORE` a second later.
const FEED: &str = r#"
const tell = (news) => {
  for (let i = 0; i < news; i++) geppio.endpoints.emit({ name: "feed.news", version: 1 }, null);
};
geppio.timer.on("more", () => tell(MORE));
await geppio.timer.set("more", { afterMs: 1000 });
tell(FIRST);
"#;

/// What the busy plugin and its callers logged, and how the busy one's instances ended, when the
/// handlers of so many `calls` of each caller and of `news` events went on in one delivery and read
/// `reads` times each.
fn joined<const CALLERS: usize>(
    calls: [usize; CALLERS],
    news: usize,
    reads: usize,
) -> (Vec<String>, Vec<String>, Vec<EndCause>) {
    on_host_thread(move || {
        let mut lab = Lab::new();
        let news_at_once = news.min(10);
        let feed = FEED
            .replace("FIRST", &news_at_once.to_string())
            .replace("MORE", &(news - news_at_once).to_string());
        let tells = exposed("event", "feed.news");
        let feed = lab.install_sharing("acme.feed", &tells, "", &feed);
        let busy = lab.install_sharing(
            "acme.busy",
            &exposed("service", "work"),
            &consumed("acme.feed", "event", "feed.news"),
            &BUSY.replace("READS", &reads.to_string()),
        );
        lab.give_edge(busy, feed, EndpointKind::Event, "feed.news");
        let mut number = 0;
        let callers = calls.map(|calls| {
            number += 1;
            let id = format!("acme.caller{number}");
            let code = CALLER.replace("CALLS", &calls.to_string());
            let work = consumed("acme.busy", "service", "work");
            let caller = lab.install_sharing(&id, "", &work, &code);
            lab.give_edge(caller, busy, EndpointKind::Service, "work");
            caller
        });
        lab.start_up();
        lab.later(1_000);
        lab.later(1_000);
        assert!(lab.lines(busy).is_empty(), "every handler waits");
        lab.clock.pass(1_000, 0);
        lab.host.tick();
        unhurried(&mut lab);
        let answered = callers.iter().flat_map(|caller| lab.lines(*caller));
        (lab.lines(busy), answered.collect(), lab.ends(busy))
    })
}

/// An ordinary plugin: eleven handlers wait for one thing they share, and each then wants a
/// hundred values. Together they ask for more than a turn may hold, and far more than the plugin
/// has at once: it takes longer, and has them all.
#[test]
fn handlers_that_wait_for_one_answer_are_no_flood() {
    let (busy, answered, ends) = joined([5, 6], 0, 100);
    assert_eq!(busy, ["11 handlers: 1100 read"]);
    assert_eq!(answered, ["5 answered", "6 answered"]);
    assert_eq!(ends, []);
}

/// The calls a provider may have, the last of them from callers with few, and handlers of events
/// beside them. (That no plugin is owed too much by what others bring it is a sum:
/// `the_numbers_of_the_pace_fit_what_the_host_takes`.)
#[test]
fn eighty_two_handlers_that_wait_for_one_answer_are_no_flood_either() {
    let (busy, answered, ends) = joined([24, 24, 4, 4, 4, 4], 18, 100);
    assert_eq!(busy, ["82 handlers: 8200 read"]);
    let [many, few] = ["24 answered", "4 answered"];
    assert_eq!(answered, [many, many, few, few, few, few]);
    assert_eq!(ends, []);
}

/// The busy plugin of the chain: its timer's job and its handler both read the vault. `JOB` is
/// what the job asks for first, so its question has to wait.
const ASKING: &str = r#"
const vault = { publisher: "local", id: "acme.vault" };
const read = (who) => {
  geppio.endpoints.call({ provider: vault, kind: "service", name: "vault.read", version: 1 }, null)
    .then((value) => value, (error) => `${error.code} ${error.reason}`)
    .then((outcome) => geppio.log.info(`${who}: ${outcome}`));
};
const quietly = (asked) => { asked.catch(() => {}); };
geppio.timer.on("job", () => {
  JOB
  read("job");
});
geppio.endpoints.handle({ kind: "service", name: "poke", version: 1 }, () => {
  quietly(geppio.storage.get("k"));
  read("handler");
  return "poked";
});
await geppio.timer.set("job", { afterMs: 1000 });
"#;

const POKER: &str = r#"
const busy = { publisher: "local", id: "acme.busy" };
geppio.timer.on("poke", async () => {
  geppio.log.info(await geppio.endpoints.call(
    { provider: busy, kind: "service", name: "poke", version: 1 }, null));
});
await geppio.timer.set("poke", { afterMs: AFTER });
"#;

/// The busy plugin's questions to the vault, in the order they went out: whether in the turn that
/// answered the poke (`0`), in an earlier one (`-1`) or in a later one (`1`), and the number of the
/// delivery it says each was made in, if any. Then what it logged, sorted. The poke comes `pumps`
/// pumps after the job began, a second passing after each.
///
/// The poker holds no grant for the vault's protected endpoint and the busy plugin does: what its
/// handler asks for the poker is refused, what its own job asks is not.
fn poked_during(job: &str, pumps: u32) -> (Vec<(i64, Option<u64>)>, Vec<String>) {
    let code = ASKING.replace("JOB", job);
    let poker = POKER.replace("AFTER", &(1_000 * (pumps + 1)).to_string());
    on_host_thread(move || {
        let mut lab = Lab::new();
        let vault = lab.install(plugin!("vault"));
        // The poker starts first, so when both timers fire at one tick its call reaches the busy
        // plugin as the job begins, before any answer the job waits for.
        let pokes = consumed("acme.busy", "service", "poke");
        let poker = lab.install_sharing("acme.poker", "", &pokes, &poker);
        let busy = lab.install_sharing(
            "acme.busy",
            &exposed("service", "poke"),
            &consumed("acme.vault", "service", "vault.read"),
            &code,
        );
        lab.give_edge(busy, vault, EndpointKind::Service, "vault.read");
        lab.give_edge(poker, busy, EndpointKind::Service, "poke");
        lab.start_up();
        lab.clock.pass(1_000, 0);
        lab.host.tick();
        for _ in 0..pumps {
            lab.host.pump(PUMP_MS);
            lab.clock.pass(1_000, 0);
            lab.host.tick();
        }
        unhurried(&mut lab);
        assert_eq!(lab.lines(poker), ["poked"]);
        assert_eq!(lab.ends(busy), []);
        let turns = |text: &str| -> Vec<(i64, Option<u64>)> {
            let frames = lab.seen.frames_of("acme.busy").into_iter();
            let with = frames.filter(|frame| frame.text().contains(text));
            with.map(|frame| {
                let turn = i64::try_from(frame.turn).expect("a small number");
                let made_in = frame.text().split_once(r#""held":"#).map(|(_, after)| {
                    let (number, _) = after.split_once(',').expect("another member");
                    number.parse().expect("a number")
                });
                (turn, made_in)
            })
            .collect()
        };
        let [(answered, None)] = turns(r#""result":"poked""#)[..] else {
            return (Vec::new(), lab.lines(busy));
        };
        let questions = turns("vault.read").into_iter();
        let sent = questions.map(|(turn, made_in)| ((turn - answered).signum(), made_in));
        let mut said = lab.lines(busy);
        said.sort();
        (sent.collect(), said)
    })
}

/// With as many requests of the job unanswered as may be, both questions wait. The poker has its
/// answer all the same, and each question goes out afterwards as what it was made for: the
/// handler's first, by turns, under the chain of the poker's call, which was answered long before;
/// then the job's, under none.
#[test]
fn a_request_that_waited_for_the_pace_is_judged_as_what_it_was_made_for() {
    let job = r#"for (let i = 0; i < 600; i++) quietly(geppio.storage.get("k"));"#;
    let (sent, said) = poked_during(job, 1);
    assert_eq!(
        sent,
        [(1, Some(2)), (1, Some(1))],
        "the handler's, then the job's, both after the answer"
    );
    assert_eq!(said, ["handler: denied chain", "job: the treasure"]);
}

/// The job's question, which the size of what went before it held back, goes out in the very
/// delivery of the poker's call. It names its own delivery, and that takes nobody out of its chain:
/// as it comes the poker has no answer yet, so it is refused as the handler's own beside it is.
/// (Each character of those values takes six as JSON: large requests, and little to compute.)
#[test]
fn a_request_that_goes_out_before_a_caller_is_answered_carries_that_caller() {
    let job =
        r#"for (let i = 0; i < 5; i++) quietly(geppio.storage.set("k", "\u0001".repeat(41000)));"#;
    let (sent, said) = poked_during(job, 0);
    assert_eq!(
        sent,
        [(0, Some(1)), (0, None)],
        "the job's, then the handler's"
    );
    assert_eq!(said, ["handler: denied chain", "job: denied chain"]);
}

/// More than a turn may hold, asked for in one: it all goes out, over many, and settles in the
/// order it was asked for, however far past the pace.
#[test]
fn a_thousand_reads_at_once_all_settle_in_order() {
    let (lines, ends) = on_host_thread(|| {
        let mut lab = Lab::new();
        let reader = lab.install_code(
            "acme.reader",
            r#"const settled = [];
            for (let i = 0; i < 1000; i++) {
              geppio.storage.get("k").then(() => {
                settled.push(i);
                if (i === 999) {
                  geppio.log.info(`in order: ${settled.every((n, at) => n === at)}`);
                }
              });
            }"#,
        );
        lab.start_up();
        assert!(lab.lines(reader).is_empty(), "it waits for its pace");
        unhurried(&mut lab);
        (lab.lines(reader), lab.ends(reader))
    });
    assert_eq!(lines, ["in order: true"]);
    assert_eq!(ends, []);
}

/// A module may ask for all it needs before it has started: what comes past its pace makes the start
/// longer than one may take, and the host, which owes the plugin its answers meanwhile, does not end
/// it for that.
#[test]
fn a_module_that_awaits_hundreds_of_requests_starts_later_and_starts() {
    let (ms, ends) = on_host_thread(|| {
        let mut lab = Lab::new();
        let slow = lab.install_code(
            "acme.slow",
            r#"for (let i = 0; i < 600; i++) await geppio.storage.get("k");
            geppio.log.info("it started");"#,
        );
        lab.start_up();
        let mut ms = 0;
        let started = |lab: &Lab| lab.lines(slow).iter().any(|line| line == "it started");
        while !started(&lab) && ms < 20_000 {
            lab.later(100);
            ms += 100;
        }
        (ms, lab.ends(slow))
    });
    assert_eq!(ends, []);
    assert!(ms > START_MS, "{ms}");
    // 120 at once, and 60 a second for the others.
    assert!((7_900..=8_100).contains(&ms), "{ms}");
}

/// As many calls as a plugin may have go out at once, and one more for each answer: none is refused
/// for how many there are.
#[test]
fn calls_past_the_most_there_may_be_wait_for_an_answer() {
    const EAGER: &str = r#"
const sink = { publisher: "local", id: "acme.sink" };
const calls = [];
for (let i = 0; i < 40; i++) {
  calls.push(geppio.endpoints.call(
    { provider: sink, kind: "service", name: "take", version: 1 }, i));
}
Promise.all(calls).then((all) => geppio.log.info(`${all.at(0)}, ${all.at(-1)}`));
"#;
    let (lines, ends) = on_host_thread(|| {
        let mut lab = Lab::new();
        let sink = lab.install_sharing("acme.sink", &exposed("service", "take"), "", SINK);
        let take = consumed("acme.sink", "service", "take");
        let eager = lab.install_sharing("acme.eager", "", &take, EAGER);
        lab.give_edge(eager, sink, EndpointKind::Service, "take");
        lab.start_up();
        (lab.lines(eager), lab.ends(eager))
    });
    assert_eq!(lines, ["took 0, took 39"]);
    assert_eq!(ends, []);
}

/// A provider that never answers `hang`, and answers anything else.
const SINK: &str = r#"
geppio.endpoints.handle({ kind: "service", name: "take", version: 1 }, (what) =>
  what === "hang" ? new Promise(() => {}) : `took ${what}`);
"#;

/// A caller that makes as many calls as it may, gives each up after a second and calls again.
const IMPATIENT: &str = r#"
const sink = { publisher: "local", id: "acme.sink" };
const hang = () => geppio.endpoints.call(
  { provider: sink, kind: "service", name: "take", version: 1 }, "hang", { timeoutMs: 1000 });
const why = (error) => error.budget ?? error.code;
const tries = [];
for (let i = 0; i < 32; i++) {
  tries.push(hang().catch((first) => hang().catch((second) => `${why(first)}, ${why(second)}`)));
}
Promise.all(tries).then((all) => geppio.log.info([...new Set(all)].join("; ")));
"#;

/// A caller with something to bring every second.
const PATIENT: &str = r#"
const sink = { publisher: "local", id: "acme.sink" };
geppio.timer.on("bring", async () => {
  geppio.log.info(await geppio.endpoints.call(
    { provider: sink, kind: "service", name: "take", version: 1 }, "a note"));
});
await geppio.timer.set("bring", { afterMs: 1000, everyMs: 1000 });
"#;

/// The calls it gave up still have handlers at work, so they keep their places: the next one is
/// refused, for its next instance as well, and the other caller is served all along.
#[test]
fn a_caller_that_gives_up_and_calls_again_uses_up_its_own_places() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let sink = lab.install_sharing("acme.sink", &exposed("service", "take"), "", SINK);
        let take = consumed("acme.sink", "service", "take");
        let impatient = lab.install_sharing("acme.impatient", "", &take, IMPATIENT);
        let patient = lab.install_sharing("acme.patient", "", &take, PATIENT);
        for caller in [impatient, patient] {
            lab.give_edge(caller, sink, EndpointKind::Service, "take");
        }
        lab.start_up();
        lab.later(1_000);
        assert_eq!(lab.lines(impatient), ["timeout, pendingCalls"]);
        lab.restart(impatient);
        assert_eq!(lab.lines(impatient)[1..], ["pendingCalls, pendingCalls"]);
        lab.later(1_000);
        assert_eq!(lab.lines(patient), ["took a note"; 2]);
        for plugin in [sink, impatient, patient] {
            assert_eq!(lab.failures(plugin), 0);
        }
    });
}
