//! What a value may hold so that the host can read it in any frame. The prelude refuses more
//! than that in the plugin, for the one request or answer (`encode` in the module's
//! `prelude.js`, `scan` in its own code): a frame the host cannot read ends the instance, and an
//! answer that hands on what its caller sent may hold more than the plugin ever made.

use geppio_plugin_api::limits;

use super::desk::{Desk, number, timer};

/// Values to send. `nested(levels)`: lists and objects one in another, by turns.
/// `full(parts)`: of so many values, itself included, in every shape, some of them texts with
/// what stands around a value elsewhere; `parts` counts them by going through them.
const MAKERS: &str = r##"
const nested = (levels) => {
  let value = 0;
  for (let i = 0; i < levels; i++) value = i % 2 === 0 ? [value] : { in: value };
  return value;
};
const parts = (value) => value === null || typeof value !== "object" ? 1
  : Object.values(value).reduce((sum, member) => sum + parts(member), 1);
const full = (count) => {
  const value = [[], {}, [[]], { a: {}, "b,[{": ',[{:"\\' }, '"', "\\", '\\"[', "\ud7ff,\u0001,",
    "\\ud83d", "\u{1F600},", -1.5e-7, true, false, null];
  for (let left = count - parts(value); left > 0; left--) value.push(0);
  return value;
};
"##;

/// What becomes of the value `make` gives for `limit`, and of the one for one more: as the
/// answer to a call, and in the request whose frame holds the most besides. The first goes out
/// in both and the host reads it; what the plugin has of the second is given back.
fn past(make: &str, limit: usize) -> [String; 2] {
    let mut desk = Desk::new(&format!(
        "{MAKERS}
        const values = [{limit}, {limit} + 1].map({make});
        geppio.endpoints.handle({{ kind: 'service', name: 'x.get', version: 1 }}, (at) => values[at]);
        const target = {{ provider: {{ publisher: 'local', id: 'acme.feed' }}, kind: 'service',
          name: 'feed.get', version: 1 }};
        geppio.timer.on('ask', () => {{
          for (const value of values) {{
            geppio.endpoints.call(target, value, {{ timeoutMs: 1000 }}).catch((error) =>
              geppio.log.info(error.code + ' ' + (error.reason ?? error.budget)));
          }}
        }});"
    ));
    let [at, past] = ["0", "1"].map(|which| desk.call_with(which).join(", "));
    assert!(!at.starts_with("reply 1: failed"), "{at}");
    let asked = desk.deliver(&timer("ask"));
    let [went, refused] = asked.as_slice() else {
        panic!("{} things said", asked.len());
    };
    assert_eq!(went, "EndpointsCall");
    [past, refused.clone()]
}

#[test]
fn a_value_past_the_levels_the_host_reads_is_refused_in_the_plugin() {
    assert_eq!(number("LEVELS"), limits::VALUE_DEPTH);
    assert_eq!(
        past("nested", limits::VALUE_DEPTH),
        [
            "reply 2: failed, GeppioError: invalid: params",
            "log invalid params"
        ]
    );
}

#[test]
fn a_value_past_the_parts_the_host_reads_is_refused_in_the_plugin() {
    assert_eq!(number("PARTS"), limits::VALUE_PARTS);
    assert_eq!(
        past("full", limits::VALUE_PARTS),
        [
            "reply 2: failed, GeppioError: budgetExceeded: messageSize",
            "log budgetExceeded messageSize"
        ]
    );
}
