//! A value the host could not read, or that is too heavy for another plugin, behind the real broker:
//! the plugin that made it has the one request or answer refused, and nothing else changes. The
//! plain way to one is a provider that wraps what its caller sent: as deep or as heavy as may be,
//! it is more than that in the answer. And the heaviest values there may be, as many as may come at
//! once, end no plugin at the memory that each has.

use geppio_plugin_api::limits;

use super::pace::{consumed, exposed};
use super::*;

/// It gives back what it is given, in an object of its own.
const ECHO: &str = r#"
geppio.endpoints.handle({ kind: "service", name: "echo", version: 1 }, (input) =>
  ({ ok: true, input }));
"#;

/// It sends each of its values, one after another, and logs what came of it.
const ASKER: &str = r#"
const echo = { publisher: "local", id: "acme.echo" };
const target = { provider: echo, kind: "service", name: "echo", version: 1 };
const nested = (levels) => levels === 0 ? 0 : [nested(levels - 1)];
const numbers = (parts) => Array(parts - 1).fill(0);
const values = [
  nested(LEVELS - 1), nested(LEVELS), nested(LEVELS + 1),
  numbers(MOST - 20), numbers(MOST), numbers(MOST + 1),
  "a note",
];
for (const value of values) {
  geppio.log.info(await geppio.endpoints.call(target, value).then(
    (answer) => `back: ${answer.ok}`,
    (error) => `${error.code}: ${error.reason ?? error.budget ?? error.message}`));
}
"#;

/// At the limit the answer comes back; what is past it only in the answer fails that call, and
/// what is past it already is refused to the caller. Both plugins go on, and neither has failed.
#[test]
fn a_value_the_host_could_not_read_fails_its_own_call_and_no_plugin() {
    // The most parts of a list of zeros: each weighs its place, its digit and its comma.
    let most = (limits::VALUE_WEIGHT - limits::BLOCK_WEIGHT + 1) / (limits::PART_WEIGHT + 2);
    let asker = ASKER
        .replace("LEVELS", &limits::VALUE_DEPTH.to_string())
        .replace("MOST", &most.to_string());
    on_host_thread(move || {
        let mut lab = Lab::new();
        let echo = lab.install_sharing("acme.echo", &exposed("service", "echo"), "", ECHO);
        let uses = consumed("acme.echo", "service", "echo");
        let asker = lab.install_sharing("acme.asker", "", &uses, &asker);
        lab.give_edge(asker, echo, EndpointKind::Service, "echo");
        lab.start_up();
        assert_eq!(
            lab.lines(asker),
            [
                "back: true",
                "failed: GeppioError: invalid: params",
                "invalid: params",
                "back: true",
                "budgetExceeded: messageSize",
                "budgetExceeded: messageSize",
                "back: true",
            ]
        );
        // What was too heavy already never reached the provider.
        let answers = lab.seen.frames_of("acme.echo").into_iter();
        let answers = answers.filter(|frame| frame.text().contains(r#""type":"reply""#));
        assert_eq!(answers.count(), 5);
        assert_eq!([lab.ends(echo), lab.ends(asker)], [[], []]);
    });
}

/// A provider that keeps what it is given until its timer lets it answer, with the same value, or
/// with `later` empty lists when that is what it is given; for a number it answers at once, with as
/// many empty lists.
const KEEPER: &str = r#"
let open;
const gate = new Promise((resolve) => { open = resolve; });
const lists = (count) => Array(count).fill([]);
geppio.endpoints.handle({ kind: "service", name: "keep", version: 1 }, (input) =>
  typeof input === "number" ? lists(input)
    : gate.then(() => input.later === undefined ? input : lists(input.later)));
geppio.timer.on("answer", () => open());
await geppio.timer.set("answer", { afterMs: 2000 });
"#;

/// It calls the keeper as it starts, `CALLS` times with `VALUE`, keeps every answer and logs what
/// came of the calls.
const HEAVY: &str = r#"
const keeper = { publisher: "local", id: "acme.keeper" };
const value = VALUE;
const kept = [];
for (let i = 0; i < CALLS; i++) {
  geppio.endpoints.call({ provider: keeper, kind: "service", name: "keep", version: 1 }, value)
    .then((answer) => { kept.push(answer); return "kept"; }, (error) => error.budget ?? error.code)
    .then((what) => { geppio.log.info(what); });
}
"#;

/// How often `lines` say each of these: a value was kept, was too heavy, was more than its caller
/// may have at the provider, or more than the provider may have in all.
fn counted(lines: &[String]) -> [usize; 4] {
    ["kept", "messageSize", "pendingCalls", "unavailable"]
        .map(|what| lines.iter().filter(|line| *line == what).count())
}

/// The most empty lists that a value for another plugin may hold.
const LISTS: usize = {
    let list = limits::PART_WEIGHT + limits::BLOCK_WEIGHT;
    (limits::VALUE_WEIGHT - list) / (list + "[],".len())
};

/// A lab with the keeper and `N` plugins that call it, each as often as it says and with the value
/// it says.
fn heavy<const N: usize>(
    calls: [(usize, String); N],
) -> (Lab, InstallationId, [InstallationId; N]) {
    let mut lab = Lab::new();
    let keeper = lab.install_sharing("acme.keeper", &exposed("service", "keep"), "", KEEPER);
    let mut number = 0;
    let callers = calls.map(|(calls, value)| {
        number += 1;
        let id = format!("acme.heavy{number}");
        let code = HEAVY.replace("VALUE", &value);
        let code = code.replace("CALLS", &calls.to_string());
        let keep = consumed("acme.keeper", "service", "keep");
        let caller = lab.install_sharing(&id, "", &keep, &code);
        lab.give_edge(caller, keeper, EndpointKind::Service, "keep");
        caller
    });
    (lab, keeper, callers)
}

/// Seven inputs of 65,000 empty lists each, in 195 KB, took a provider about 25 times that and ended it.
/// None goes out now; and four callers with the heaviest that may, as many as may be held, end
/// neither the provider nor a caller, at the memory a plugin has without a grant: two of each fit
/// in its part, and the fourth finds room for one in the whole.
#[test]
fn seven_heavy_calls_do_not_end_a_provider() {
    on_host_thread(|| {
        let of = |lists: usize| (7, format!("Array({lists}).fill([])"));
        let calls = [65_000, LISTS, LISTS, LISTS, LISTS].map(of);
        let (mut lab, keeper, callers) = heavy(calls);
        lab.start_up();
        lab.later(1_000);
        lab.later(1_000);
        let said = callers.map(|caller| counted(&lab.lines(caller)));
        let two = [2, 0, 5, 0];
        assert_eq!(said, [[0, 7, 0, 0], two, two, two, [1, 0, 0, 6]]);
        for plugin in [keeper].into_iter().chain(callers) {
            assert_eq!(lab.ends(plugin), []);
        }
    });
}

/// The heaviest answers to all the calls a provider may have, six callers', which waited for one
/// event of it: it writes them over four turns of that delivery, and each caller has every one of
/// its own.
#[test]
fn the_heaviest_answers_of_one_delivery_take_more_turns() {
    on_host_thread(|| {
        let shares = [32, 16, 4, 4, 4, 4];
        let calls = shares.map(|calls| (calls, format!("{{ later: {LISTS} }}")));
        let (mut lab, keeper, callers) = heavy(calls);
        lab.start_up();
        lab.later(1_000);
        assert_eq!(lab.seen.went_on.get(), 0);
        lab.later(1_000);
        assert_eq!(lab.seen.went_on.get(), 3);
        for (caller, calls) in callers.into_iter().zip(shares) {
            assert_eq!(counted(&lab.lines(caller)), [calls, 0, 0, 0]);
        }
        for plugin in [keeper].into_iter().chain(callers) {
            assert_eq!(lab.ends(plugin), []);
        }
    });
}

/// The heaviest answer to each of the calls a plugin may have at once, all kept: they leave it the
/// half of the memory it has without a grant.
#[test]
fn the_heaviest_answers_to_all_its_calls_do_not_end_a_caller() {
    on_host_thread(|| {
        let (mut lab, keeper, [caller]) = heavy([(32, LISTS.to_string())]);
        lab.start_up();
        assert_eq!(counted(&lab.lines(caller)), [32, 0, 0, 0]);
        assert_eq!([lab.ends(keeper), lab.ends(caller)], [[], []]);
    });
}
