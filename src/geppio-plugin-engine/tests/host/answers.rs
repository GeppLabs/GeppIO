//! The answer to a call, behind the real broker. While a call is not answered, its caller is in
//! the chain of whatever the plugin sends; once it is, no longer. So nothing a plugin asked for
//! its caller may go out after the answer, or the plugin would do it as if for itself. And a
//! caller that takes its call back: what each side hears.

use super::pace::{consumed, exposed, unhurried};
use super::*;

/// The plugin between a caller and the vault. As it starts it asks for its settings, and sets a
/// timer, so one more answer comes to its start. Its handler waits for the settings, sends what
/// fills a fifth of a delivery (a value its storage refuses as too large) and then does `ASK` for
/// its caller, with no wait. So of six calls at once the last two still have something to send
/// when their handlers end, and it goes out in the delivery of that other answer.
const BETWEEN: &str = r#"
const vault = { publisher: "local", id: "acme.vault" };
const quietly = (asked) => { asked.catch(() => {}); };
const settings = geppio.storage.get("settings");
quietly(geppio.timer.set("later", { afterMs: 60000 }));
geppio.endpoints.handle({ kind: "service", name: "note", version: 1 }, async (note) => {
  await settings;
  quietly(geppio.storage.set("k", "x".repeat(220000)));
  ASK
  return "noted";
});
"#;

/// What reads the vault with `note` and logs how that went.
const READ: &str = r#"
geppio.endpoints.call({ provider: vault, kind: "service", name: "vault.read", version: 1 }, note)
  .then(() => "told", (error) => `${error.code} ${error.reason}`)
  .then((outcome) => geppio.log.info(`${note}: ${outcome}`));
"#;

/// The caller: six notes at once, a second after it started.
const CALLER: &str = r#"
const between = { publisher: "local", id: "acme.between" };
const target = { provider: between, kind: "service", name: "note", version: 1 };
geppio.timer.on("tell", async () => {
  const notes = [];
  for (let i = 1; i <= 6; i++) notes.push(geppio.endpoints.call(target, `note ${i}`));
  geppio.log.info((await Promise.all(notes)).join(" "));
});
await geppio.timer.set("tell", { afterMs: 1000 });
"#;

/// A plugin that reads the vault for each event `noted` of the one between.
const FOLLOWER: &str = r#"
const vault = { publisher: "local", id: "acme.vault" };
const between = { publisher: "local", id: "acme.between" };
geppio.endpoints.on({ provider: between, name: "noted", version: 1 }, (note) => { READ });
"#;

/// What came of the six notes of a caller that holds no grant for the vault's protected endpoint,
/// when the plugin between, which holds one, does `ask` for each: what that plugin and its
/// follower logged, sorted.
fn six_notes(ask: &str) -> [Vec<String>; 2] {
    let code = BETWEEN.replace("ASK", ask);
    on_host_thread(move || {
        let mut lab = Lab::new();
        let vault = lab.install(plugin!("vault"));
        let notes = consumed("acme.between", "service", "note");
        let caller = lab.install_sharing("acme.caller", "", &notes, CALLER);
        let read = consumed("acme.vault", "service", "vault.read");
        let follows = [consumed("acme.between", "event", "noted"), read.clone()].join(",");
        let follower = FOLLOWER.replace("READ", READ);
        let follower = lab.install_sharing("acme.follower", "", &follows, &follower);
        lab.start_up();
        // Installed after the others started, so the first of the calls starts it: all six wait
        // before its settings come.
        let shares = [exposed("service", "note"), exposed("event", "noted")].join(",");
        let between = lab.install_sharing("acme.between", &shares, &read, &code);
        lab.give_edge(caller, between, EndpointKind::Service, "note");
        lab.give_edge(follower, between, EndpointKind::Event, "noted");
        for holder in [between, follower] {
            lab.give_edge(holder, vault, EndpointKind::Service, "vault.read");
        }
        // The calls; then a tick, which hands the events over.
        for _ in 0..2 {
            lab.clock.pass(1_000, 0);
            lab.host.tick();
            unhurried(&mut lab);
        }
        assert_eq!(lab.lines(caller), [["noted"; 6].join(" ")]);
        assert_eq!(lab.lines(vault), [] as [String; 0], "it was never asked");
        // What the test is about did happen: something waited for a later delivery, and every
        // answer waited for it.
        let turns = |text: &str| -> Vec<u64> {
            let frames = lab.seen.frames_of("acme.between").into_iter();
            let with = frames.filter(|frame| frame.text().contains(text));
            with.map(|frame| frame.turn).collect()
        };
        let sent = turns(r#""method":"endpoints."#);
        let last = sent.last().copied().unwrap_or_default();
        assert_eq!(sent.len(), 6);
        assert_eq!(sent.iter().filter(|turn| **turn < last).count(), 4);
        assert_eq!(turns(r#""result":"noted""#), [last; 6]);
        [between, follower].map(|plugin| {
            let mut lines = lab.lines(plugin);
            lines.sort();
            lines
        })
    })
}

/// How each of the six went, as `outcome`.
fn each(outcome: &str) -> Vec<String> {
    (1..=6).map(|n| format!("note {n}: {outcome}")).collect()
}

/// The caller stays in the chain of every question its call led to, the ones that had to wait
/// included, so the vault's protected endpoint is asked none.
#[test]
fn what_waited_is_asked_in_the_callers_name_though_its_handler_ended() {
    let [between, follower] = six_notes(READ);
    assert_eq!(between, each("denied chain"));
    assert_eq!(follower, [] as [String; 0]);
}

/// An event carries the caller too, whom its follower then acts for: it may not read the vault
/// either.
#[test]
fn what_waited_is_told_in_the_callers_name_though_its_handler_ended() {
    let tell = r#"quietly(geppio.endpoints.emit({ name: "noted", version: 1 }, note));"#;
    let [between, follower] = six_notes(tell);
    assert_eq!(between, [] as [String; 0]);
    assert_eq!(follower, each("denied chain"));
}

/// Its handler answers when its timer says so, and logs whether its caller still waited.
const WORKER: &str = r#"
let finish;
geppio.endpoints.handle({ kind: "service", name: "work", version: 1 }, (input, info) =>
  new Promise((resolve) => {
    finish = () => { geppio.log.info(`cancelled: ${info.cancelled}`); resolve("done"); };
  }));
geppio.timer.on("finish", () => finish());
await geppio.timer.set("finish", { afterMs: 2000 });
"#;

/// It calls the worker as it starts and takes the call back a second later.
const HASTY: &str = r#"
const worker = { publisher: "local", id: "acme.worker" };
const target = { provider: worker, kind: "service", name: "work", version: 1 };
const work = geppio.endpoints.call(target, null);
work.then(() => geppio.log.info("answered"), (error) => geppio.log.info(error.code));
geppio.timer.on("enough", () => {
  geppio.log.info(`${geppio.cancel(work)}, then ${geppio.cancel(work)}`);
});
await geppio.timer.set("enough", { afterMs: 1000 });
"#;

/// The caller's promise rejects there and then, and the late answer never comes; the handler goes
/// on, and may learn that nobody waits for it.
#[test]
fn a_call_that_is_taken_back_is_known_on_both_sides() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let worker = lab.install_sharing("acme.worker", &exposed("service", "work"), "", WORKER);
        let work = consumed("acme.worker", "service", "work");
        let hasty = lab.install_sharing("acme.hasty", "", &work, HASTY);
        lab.give_edge(hasty, worker, EndpointKind::Service, "work");
        lab.start_up();
        lab.later(1_000);
        assert_eq!(lab.lines(hasty), ["true, then false", "cancelled"]);
        assert_eq!(lab.lines(worker), [] as [String; 0]);
        lab.later(1_000);
        assert_eq!(lab.lines(worker), ["cancelled: true"]);
        assert_eq!(lab.lines(hasty).len(), 2);
        assert_eq!([lab.failures(worker), lab.failures(hasty)], [0, 0]);
    });
}
