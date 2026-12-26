//! What a value may hold so that the host can read it in any frame, and what one for another
//! plugin may weigh. The module refuses more than that in the plugin, for the one request or
//! answer (`values.rs` of its own code): a frame the host cannot read ends the instance, and an
//! answer that hands on what its caller sent may hold more than the plugin ever made.

use geppio_plugin_api::limits;

use super::desk::{Desk, timer};
use super::weight::shapes;

/// The number that the module's own code has as `name`.
pub(super) fn number(name: &str) -> usize {
    const GUEST: &str = include_str!("../../module/guest/src/values.rs");
    let begins = format!("\nconst {name}: ");
    let (_, after) = GUEST.split_once(&begins).expect("the module has it");
    let (_, after) = after.split_once(" = ").expect("a value");
    let (digits, _) = after.split_once(';').expect("a statement");
    digits.replace('_', "").parse().expect("a number")
}

/// Values to send. `nested(levels)`: lists and objects one in another, by turns.
/// `full(parts)`: of so many values, itself included, in every shape, some of them texts with
/// what stands around a value elsewhere; `parts` counts them by going through them.
pub(super) const MAKERS: &str = r##"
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

/// A plugin with [`MAKERS`] and `code`, which answers a call of `x.get` with what `give` makes of
/// its input, and whose timer `ask` asks for something with each of the `values`, and logs why one
/// was refused.
fn giver(code: &str, give: &str, ask: &str) -> Desk {
    Desk::new(&format!(
        "{MAKERS}
        const target = {{ provider: {{ publisher: 'local', id: 'acme.feed' }}, kind: 'service',
          name: 'feed.get', version: 1 }};
        {code}
        geppio.endpoints.handle({{ kind: 'service', name: 'x.get', version: 1 }}, {give});
        geppio.timer.on('ask', () => {{
          for (const value of values) {{
            {ask}.catch((error) =>
              geppio.log.info(error.code + ' ' + (error.reason ?? error.budget)));
          }}
        }});"
    ))
}

/// A call with a `value`: the request whose frame holds the most besides.
const CALL: &str = "geppio.endpoints.call(target, value, { timeoutMs: 1000 })";

/// At the limit it goes out, in an answer and in a request, and the host reads it.
#[test]
fn a_value_past_the_levels_the_host_reads_is_refused_in_the_plugin() {
    let most = limits::VALUE_DEPTH;
    assert_eq!(number("LEVELS"), most);
    let values = format!("const values = [{most}, {most} + 1].map(nested);");
    let mut desk = giver(&values, "(at) => values[at]", CALL);
    let [at, past] = ["0", "1"].map(|which| desk.call_with(which));
    assert!(at[0].starts_with("reply 1: {"), "{at:?}");
    assert_eq!(past, ["reply 2: failed, GeppioError: invalid: params"]);
    let asked = desk.deliver(&timer("ask"));
    assert_eq!(asked, ["EndpointsCall", "log invalid params"]);
}

/// Only what a plugin keeps may hold so many: a value for another plugin is too heavy before.
#[test]
fn a_value_past_the_parts_the_host_reads_is_refused_in_the_plugin() {
    let most = limits::VALUE_PARTS;
    assert_eq!(number("PARTS"), most);
    let values = format!("const values = [{most}, {most} + 1].map(full);");
    let mut desk = giver(&values, "() => null", "geppio.storage.set('kept', value)");
    let asked = desk.deliver(&timer("ask"));
    assert_eq!(asked, ["kept", "log budgetExceeded messageSize"]);
}

/// A plugin that answers, and calls with, a list of 60,000 times `made`, and counts how many of
/// them the writing of it reached.
fn counting(made: &str) -> Desk {
    counting_in(made, "Array(60000).fill(one)")
}

/// The same with a value of its own, which holds `one` where it is to count.
fn counting_in(made: &str, value: &str) -> Desk {
    giver(
        &format!(
            "let reached = 0;
             const one = {{ toJSON() {{ reached++; return {made}; }} }};
             geppio.timer.on('said', () => geppio.log.info(`${{reached}} reached`));
             const values = [{value}];"
        ),
        "() => { reached = 0; return values[0]; }",
        &format!("(reached = 0, {CALL})"),
    )
}

/// What a list for another plugin leaves of the most it may weigh to what is in it.
fn left() -> usize {
    limits::VALUE_WEIGHT - limits::PART_WEIGHT - limits::BLOCK_WEIGHT - "[".len()
}

/// A value too heavy for another plugin is not written to its end: many such answers in one
/// delivery would take all the time it has. The host is told that it was too large.
#[test]
fn a_value_too_heavy_for_another_plugin_is_left_at_the_part_that_is_too_much() {
    for (name, contract) in [
        ("VALUE_BYTES", limits::VALUE_BYTES),
        ("VALUE_WEIGHT", limits::VALUE_WEIGHT),
        ("PART_WEIGHT", limits::PART_WEIGHT),
        ("BLOCK_WEIGHT", limits::BLOCK_WEIGHT),
        ("EXPONENT_WEIGHT", limits::EXPONENT_WEIGHT),
        ("EXTREME_WEIGHT", limits::EXTREME_WEIGHT),
    ] {
        assert_eq!(number(name), contract, "{name}");
    }
    // As many empty lists as weigh what the one that holds them all leaves.
    let fit = left() / (limits::PART_WEIGHT + limits::BLOCK_WEIGHT + "[,".len());
    let mut desk = counting("[]");
    assert_eq!(desk.call(), ["reply 1: too large"]);
    let reached = format!("log {} reached", fit + 1);
    assert_eq!(desk.deliver(&timer("said")), [reached.as_str()]);
    let asked = desk.deliver(&timer("ask"));
    assert_eq!(asked, ["log budgetExceeded messageSize"]);
    assert_eq!(desk.deliver(&timer("said")), [reached.as_str()]);
}

/// A number that takes long to write counts for that in the plugin as in the contract, so a list
/// of them is left sooner.
#[test]
fn a_number_that_takes_long_to_write_weighs_more() {
    let part = limits::PART_WEIGHT;
    let exponent = part + limits::EXPONENT_WEIGHT;
    let extreme = part + limits::EXTREME_WEIGHT;
    // With the digits that are known before it is written, and a comma.
    for (number, weight) in [
        ("true", part + 5),
        ("false", part + 6),
        ("0", part + 2),
        ("-120", part + 5),
        ("-(2 ** 53 - 1)", part + 18),
        ("-(2 ** 53)", 2 * part + 5),
        ("1e20", 2 * part + 4),
        ("0.5", 2 * part + 4),
        ("-1e-6", 2 * part + 5),
        ("1e21", exponent + 4),
        ("-9.5e-7", exponent + 5),
        ("9.9e249", exponent + 4),
        ("-1e250", extreme + 5),
        ("2 ** -1022", exponent + 4),
        ("-(2 ** -1022 - 2 ** -1074)", extreme + 5),
        ("2 ** -1074", extreme + 4),
    ] {
        let mut desk = counting(number);
        assert_eq!(desk.call(), ["reply 1: too large"], "{number}");
        let reached = format!("log {} reached", left() / weight + 1);
        assert_eq!(desk.deliver(&timer("said")), [reached], "{number}");
    }
}

/// A key weighs as a text the first time a value has it, and by its characters each time: so a
/// value of many keys is left as soon as one of many texts, and what an object shares with others
/// does not count again.
#[test]
fn a_key_weighs_as_a_text_only_the_first_time() {
    let (part, block) = (limits::PART_WEIGHT, limits::BLOCK_WEIGHT);
    let reached = |value: &str| {
        let mut desk = counting_in("0", value);
        assert_eq!(desk.call(), ["reply 1: too large"], "{value}");
        desk.deliver(&timer("said")).remove(0)
    };
    // How many members are reached, by what comes before each and by what it weighs: the one that
    // is too much is counted too, but not one whose object already was.
    let count = |before: &dyn Fn(usize) -> usize, weighs: &dyn Fn(usize) -> usize| {
        let mut left = left();
        let mut takes = |weight| {
            let rest = left.checked_sub(weight);
            left = rest.unwrap_or(0);
            rest.is_some()
        };
        (0..).find_map(|n| match (takes(before(n)), takes(weighs(n))) {
            (false, _) => Some(n),
            (true, false) => Some(n + 1),
            (true, true) => None,
        })
    };
    // The member and its comma, and its name with its quotes and colon.
    let named_so = |n: usize| part + 2 + part + block + n.to_string().len() + 4;
    let own = count(&|_| 0, &named_so).expect("an end");
    let named = "Object.fromEntries(Array.from({ length: 9000 }, (_, n) => ['k' + n, one]))";
    assert_eq!(reached(named), format!("log {own} reached"));
    // Twenty in each object, which weighs what a list does.
    let object = |n: usize| if n % 20 == 0 { part + block + 2 } else { 0 };
    let first = |n: usize| if n < 20 { part + block } else { 0 };
    let shared = count(&object, &|n| part + 2 + 4 + first(n)).expect("an end");
    let twenty = "Array.from({ length: 2000 }, () => Object.fromEntries(\
                  Array.from('abcdefghijklmnopqrst', (key) => [key, one])))";
    assert_eq!(reached(twenty), format!("log {shared} reached"));
    // In another order in each object, and as numbers, whose texts the engine makes anew each time.
    let turned = "Array.from({ length: 2000 }, (_, n) => Object.fromEntries(\
                  Array.from('abcdefghijklmnopqrstabcdefghijklmnopqrst'.substr(n % 20, 20),\
                  (key) => [key, one])))";
    assert_eq!(reached(turned), format!("log {shared} reached"));
    let shared = count(&object, &|n| part + 2 + 5 + first(n)).expect("an end");
    let numbered = "Array.from({ length: 2000 }, () => Object.fromEntries(\
                    Array.from({ length: 20 }, (_, n) => [n + 10, one])))";
    assert_eq!(reached(numbered), format!("log {shared} reached"));
}

/// A proxy weighs what it stands for: the places of a list are no names, and what a list has not is
/// written in it.
#[test]
fn a_proxy_weighs_what_it_stands_for() {
    let mut desk = giver(
        "const list = new Proxy(new Proxy(Array(20000).fill(0), {}), {});",
        "() => list",
        "Promise.resolve()",
    );
    let said = desk.call();
    assert!(said[0].starts_with("reply 1: [0,0,"), "{:.60}", said[0]);
    let named = "Object.fromEntries(Array.from({ length: 9000 }, (_, n) => ['k' + n, one]))";
    let [plain, proxy] = [named.to_owned(), format!("new Proxy({named}, {{}})")].map(|value| {
        let mut desk = counting_in("0", &value);
        assert_eq!(desk.call(), ["reply 1: too large"]);
        desk.deliver(&timer("said"))
    });
    assert_eq!(plain, proxy);
}

/// Every part is counted before it is written, so nothing is written that the host would not take:
/// a list of any value ends within the bytes one may have, and what is written of it in vain is one
/// item at most. That is what bounds the time of the answers a plugin owes at once.
#[test]
fn no_answer_is_written_past_what_the_host_takes() {
    let of_data = shapes()
        .into_iter()
        .map(|(name, made)| (name.to_owned(), made(1, 20)));
    // What data cannot hold and code can.
    let of_code = [
        "undefined",
        "() => 0",
        "Symbol()",
        "Array(100)",
        "[undefined, , () => 0, Symbol()]",
        "new Proxy(Array(100), {})",
        "new Proxy({ a: 1, '\\n\\u0001': [] }, {})",
        "{ a: undefined, b: () => 0, c: { toJSON: () => '\\u0001'.repeat(100) } }",
        "'ab'.repeat(3000) + '\\u0002'.repeat(3000)",
        "'\\u{1F600}\\u2014\\u00e9\\u007f'.repeat(50)",
        "[-0, -1, 1 / 3, -1 / 3e5, 2 ** 53, -1e20, 123456789012345680000, 1.7e308, 5e-324]",
        "[true, false, null, new Date(0)]",
    ];
    let of_code = of_code.map(|code| (code.to_owned(), code.to_owned()));
    for (name, item) in of_data.chain(of_code) {
        let mut desk = giver(
            &format!(
                "const utf8 = (text) => Array.from(text).reduce((sum, character) => {{
                   const code = character.codePointAt(0);
                   return sum + (code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4);
                 }}, 0);
                 const item = () => ({item});
                 let reached = 0;
                 const one = {{ toJSON() {{ reached++; return item(); }} }};
                 const length = utf8(JSON.stringify([item()])) - 1;
                 geppio.timer.on('said', () => geppio.log.info(`${{reached}} ${{length}}`));
                 const values = [Array(300000).fill(one)];"
            ),
            "() => values[0]",
            "Promise.resolve()",
        );
        assert_eq!(desk.call(), ["reply 1: too large"], "{name}");
        let said = desk.deliver(&timer("said")).remove(0);
        let mut said = said.split(' ').skip(1).map(|n| n.parse::<usize>());
        let (Some(Ok(reached)), Some(Ok(length))) = (said.next(), said.next()) else {
            panic!("{name}: not two numbers");
        };
        let written = (reached - 1) * length;
        assert!(
            reached > 1 && written <= limits::VALUE_BYTES,
            "{name}: {reached} of {length} bytes"
        );
    }
}

/// One long text is looked at before it is written, and a lone surrogate, which the host could not
/// read, is refused as what it is.
#[test]
fn a_text_too_long_is_not_written() {
    let refused = "failed, GeppioError: invalid: params";
    for (text, answer) in [
        ("'\\u0001'.repeat(17472)", None),
        ("'\\u0001'.repeat(17473)", Some("too large")),
        ("'\\n'.repeat(126975)", None),
        ("'\\n'.repeat(126976)", Some("too large")),
        ("'\\u2014'.repeat(84650)", None),
        ("'\\u2014'.repeat(84651)", Some("too large")),
        ("'x'.repeat(3000000)", Some("too large")),
        ("'x'.repeat(1000) + '\\ud800'", Some(refused)),
        ("{ '\\udc00': 0 }", Some(refused)),
        // What has no room, by its length or by what is before it, is not looked at.
        (
            "['x'.repeat(200000), 'x'.repeat(50000) + '\\ud800']",
            Some(refused),
        ),
        (
            "['x'.repeat(200000), 'x'.repeat(60000) + '\\ud800']",
            Some("too large"),
        ),
        (
            "[...Array(4000).fill([]), 'x'.repeat(60000) + '\\ud800']",
            Some(refused),
        ),
        (
            "[...Array(4000).fill([]), 'x'.repeat(70000) + '\\ud800']",
            Some("too large"),
        ),
    ] {
        let give = format!("() => ({text})");
        let mut desk = giver("", &give, "Promise.resolve()");
        let said = desk.call().remove(0);
        match answer {
            Some(answer) => assert_eq!(said, format!("reply 1: {answer}"), "{text}"),
            None => assert!(said.starts_with("reply 1: \""), "{text}: {said:.60}"),
        }
    }
}
