//! A value the host could not read, behind the real broker: the plugin that made it has the one
//! request or answer refused, and nothing else changes. The plain way to one is a provider that
//! wraps what its caller sent: as deep or as full as may be, it is more than that in the answer.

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
  numbers(PARTS - 2), numbers(PARTS - 1), numbers(PARTS + 1),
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
    let asker = ASKER
        .replace("LEVELS", &limits::VALUE_DEPTH.to_string())
        .replace("PARTS", &limits::VALUE_PARTS.to_string());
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
                "failed: GeppioError: budgetExceeded: messageSize",
                "budgetExceeded: messageSize",
                "back: true",
            ]
        );
        assert_eq!([lab.ends(echo), lab.ends(asker)], [[], []]);
    });
}
