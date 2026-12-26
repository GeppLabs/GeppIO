//! What the callers of one plugin cost one another in it, behind the real broker: a caller whose
//! calls ask much of it leaves the others an answer in time, and so many deliveries of it have
//! requests waiting that no plugin of the shipped prelude ever opens one number too many; but one
//! whose calls take all that it may have at other plugins makes the next that needs one wait.

use std::collections::BTreeSet;

use geppio_plugin_host::broker::HELD_BUSY;

use super::pace::{consumed, exposed};
use super::*;

/// It reads as often as each call says, all at once.
const READER: &str = r#"
geppio.endpoints.handle({ kind: "service", name: "read", version: 1 }, async (times) => {
  const reads = [];
  for (let n = 0; n < times; n++) reads.push(geppio.storage.get("k"));
  await Promise.all(reads);
  return times;
});
"#;

/// It calls the reader `CALLS` times at once after a second, for `TIMES` reads each, and logs what
/// came of them, each outcome once.
const CALLER: &str = r#"
const provider = { publisher: "local", id: "acme.reader" };
geppio.timer.on("ask", async () => {
  const calls = [];
  for (let i = 0; i < CALLS; i++) {
    calls.push(geppio.endpoints.call({ provider, kind: "service", name: "read", version: 1 }, TIMES)
      .catch((error) => error.code));
  }
  geppio.log.info([...new Set(await Promise.all(calls))].join(", "));
});
await geppio.timer.set("ask", { afterMs: 1000 });
"#;

/// Installs a plugin `id` that calls `reader` so many times, for so many reads each.
fn caller(
    lab: &mut Lab,
    id: &str,
    reader: InstallationId,
    (calls, times): (u32, u32),
) -> InstallationId {
    let code = CALLER.replace("CALLS", &calls.to_string());
    let code = code.replace("TIMES", &times.to_string());
    let reads = consumed("acme.reader", "service", "read");
    let caller = lab.install_sharing(id, "", &reads, &code);
    lab.give_edge(caller, reader, EndpointKind::Service, "read");
    caller
}

/// Lets so many tenths of a second pass, one at a time.
fn pass(lab: &mut Lab, tenths: u32) {
    for _ in 0..tenths {
        lab.later(100);
    }
}

/// The most numbers of `plugin` (its id) that were open at one time.
fn most_open(lab: &Lab, plugin: &str) -> usize {
    let number = |text: &str, what: &str| -> Option<u64> {
        let rest = text.strip_prefix(&format!(r#"{{"type":"{what}","id":"#))?;
        rest.strip_suffix('}')?.parse().ok()
    };
    let mut open = BTreeSet::new();
    let mut most = 0;
    for frame in lab.seen.frames_of(plugin) {
        let text = frame.text();
        if let Some(id) = number(&text, "held") {
            open.insert(id);
        } else if let Some(id) = number(&text, "freed") {
            open.remove(&id);
        }
        most = most.max(open.len());
    }
    most
}

/// One caller has all the calls at work that it may, and each makes the plugin read forty times,
/// far past its pace: they come to nothing in time. Another, with one call, has its answer: the
/// plugin takes it up although so many deliveries of it have requests waiting, and what it asks for
/// it goes out by turns.
#[test]
fn one_caller_with_much_to_ask_closes_a_plugin_to_nobody() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let reads = exposed("service", "read");
        let reader = lab.install_sharing("acme.reader", &reads, "", READER);
        let greedy = caller(&mut lab, "acme.greedy", reader, (32, 40));
        let modest = caller(&mut lab, "acme.modest", reader, (1, 1));
        lab.start_up();
        pass(&mut lab, 70);
        assert_eq!(lab.lines(greedy), ["timeout"]);
        assert_eq!(lab.lines(modest), ["1"]);
        let most = most_open(&lab, "acme.reader");
        assert!((33..HELD_BUSY).contains(&most), "{most}");
        // It goes on with what it was asked, and nothing of it is a failure.
        pass(&mut lab, 200);
        assert_eq!(lab.ends(reader), []);
    });
}

/// For each call it asks the slow plugin for one thing, and then for three more at once; for each
/// news, for three at once.
const ASKS_ON: &str = r#"
const provider = { publisher: "local", id: "acme.slow" };
const ask = () =>
  geppio.endpoints.call({ provider, kind: "service", name: "take", version: 1 }, null);
const three = () => Promise.all([ask(), ask(), ask()]);
geppio.endpoints.handle({ kind: "service", name: "read", version: 1 }, async () => {
  await ask();
  await three();
  return "read";
});
const feed = { publisher: "local", id: "acme.feed" };
geppio.endpoints.on({ provider: feed, name: "feed.news", version: 1 }, three);
"#;

/// It answers nothing before the fourth second, and then every call it got, and each new one at
/// once.
const OPENS: &str = r#"
let open;
const opened = new Promise((resolve) => { open = resolve; });
geppio.endpoints.handle({ kind: "service", name: "take", version: 1 }, () => opened);
geppio.timer.on("open", () => open("taken"));
await geppio.timer.set("open", { afterMs: 4000 });
"#;

/// It tells eighty news from the second second on, sixteen each tenth of one: no more can wait for
/// a plugin.
const FEED: &str = r#"
for (let i = 0; i < 5; i++) {
  geppio.timer.on("tell" + i, () => {
    for (let n = 0; n < 16; n++) geppio.endpoints.emit({ name: "feed.news", version: 1 }, null);
  });
  await geppio.timer.set("tell" + i, { afterMs: 2000 + i * 100 });
}
"#;

/// A plugin whose 32 calls are all unanswered takes up news, each with calls that wait, until 64
/// numbers are open, and no more while an answer is to come. Each of the 32 answers then lets its
/// handler ask for more, which waits too and brings one number more: 96 in all, and the channel
/// ends the plugin past 128. The other requests, of which 16 may be unanswered, could bring as many
/// again; a host answers them at once, so they are not among these.
#[test]
fn a_plugin_with_the_most_at_work_never_opens_a_number_too_many() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let take = exposed("service", "take");
        let slow = lab.install_sharing("acme.slow", &take, "", OPENS);
        let news = exposed("event", "feed.news");
        let feed = lab.install_sharing("acme.feed", &news, "", FEED);
        let uses = [
            consumed("acme.slow", "service", "take"),
            consumed("acme.feed", "event", "feed.news"),
        ];
        let reads = exposed("service", "read");
        let reader = lab.install_sharing("acme.reader", &reads, &uses.join(","), ASKS_ON);
        lab.give_edge(reader, slow, EndpointKind::Service, "take");
        lab.give_edge(reader, feed, EndpointKind::Event, "feed.news");
        caller(&mut lab, "acme.caller", reader, (32, 0));
        lab.start_up();
        pass(&mut lab, 35);
        assert_eq!(most_open(&lab, "acme.reader"), HELD_BUSY);
        pass(&mut lab, 200);
        assert_eq!(most_open(&lab, "acme.reader"), HELD_BUSY + 32);
        assert_eq!(lab.ends(reader), []);
    });
}

/// It hands each call on to the plugin that the call names, and answers another by itself.
const BETWEEN: &str = r#"
geppio.endpoints.handle({ kind: "service", name: "relay", version: 1 }, (id) =>
  geppio.endpoints.call(
    { provider: { publisher: "local", id }, kind: "service", name: "take", version: 1 }, null));
geppio.endpoints.handle({ kind: "service", name: "own", version: 1 }, () => "its own");
"#;

/// After a second it has as many calls at work there as it may, all to be handed on to the slow
/// plugin.
const FILLS: &str = r#"
const provider = { publisher: "local", id: "acme.between" };
geppio.timer.on("fill", () => {
  for (let i = 0; i < 32; i++) {
    geppio.endpoints.call({ provider, kind: "service", name: "relay", version: 1 }, "acme.slow")
      .catch(() => {});
  }
});
await geppio.timer.set("fill", { afterMs: 1000 });
"#;

/// Now and then it asks for one thing that needs the quick plugin, with three seconds of patience,
/// and for one that needs none.
const WAITS: &str = r#"
const provider = { publisher: "local", id: "acme.between" };
const ask = (name, input) =>
  geppio.endpoints.call({ provider, kind: "service", name, version: 1 }, input, { timeoutMs: 3000 })
    .catch((error) => error.code);
geppio.timer.on("ask", async () => {
  const relayed = ask("relay", "acme.quick");
  geppio.log.info(await ask("own", null));
  geppio.log.info(await relayed);
});
await geppio.timer.set("ask", { afterMs: 2000, everyMs: 6000 });
"#;

/// What is true today, and `plugins.md` says: a plugin has 32 calls to others at work at most, and
/// they are nobody's in particular. One caller whose calls all go on to a slow plugin takes them
/// all, and another that needs one waits until some are answered or time out; what needs none is
/// answered at once.
#[test]
fn a_caller_whose_calls_take_all_the_calls_of_a_plugin_makes_the_next_wait() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let take = exposed("service", "take");
        let slow = r#"geppio.endpoints.handle({ kind: "service", name: "take", version: 1 },
            () => new Promise(() => {}));"#;
        let quick = r#"geppio.endpoints.handle({ kind: "service", name: "take", version: 1 },
            () => "taken");"#;
        let slow = lab.install_sharing("acme.slow", &take, "", slow);
        let quick = lab.install_sharing("acme.quick", &take, "", quick);
        let [relay, own] = ["relay", "own"].map(|name| exposed("service", name));
        let takes = ["acme.slow", "acme.quick"].map(|id| consumed(id, "service", "take"));
        let between = lab.install_sharing(
            "acme.between",
            &format!("{relay},{own}"),
            &takes.join(","),
            BETWEEN,
        );
        for provider in [slow, quick] {
            lab.give_edge(between, provider, EndpointKind::Service, "take");
        }
        let uses = ["relay", "own"].map(|name| consumed("acme.between", "service", name));
        let fills = lab.install_sharing("acme.fills", "", &uses[0], FILLS);
        let waits = lab.install_sharing("acme.waits", "", &uses.join(","), WAITS);
        for (caller, name) in [(fills, "relay"), (waits, "relay"), (waits, "own")] {
            lab.give_edge(caller, between, EndpointKind::Service, name);
        }
        lab.start_up();
        pass(&mut lab, 55);
        assert_eq!(lab.lines(waits), ["its own", "timeout"]);
        // The calls to the slow plugin timed out at the sixth second.
        pass(&mut lab, 35);
        assert_eq!(lab.lines(waits)[2..], ["its own", "taken"]);
        assert_eq!(lab.ends(between), []);
    });
}
