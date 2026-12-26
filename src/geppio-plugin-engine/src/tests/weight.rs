//! A value that another plugin sends weighs what it takes in an instance (`Json::weight`): each
//! shape a value may have, as heavy as may be, against the memory the engine keeps for it; and,
//! printed on demand (`docs/development/testing.md`, "Measurements on demand"), the time an
//! instance takes to read one and to write the most answers a delivery may ask for, in all and in
//! the longest of the turns it takes for them.

use std::time::{Duration, Instant};

use geppio_plugin_api::protocol::{Call, Event};
use geppio_plugin_api::{EndpointKind, EndpointVersion, Name, limits};

use super::*;

/// A service that keeps every input it is given; and one that answers when the timer comes, with
/// the first of them, or with them all when it is asked for too much.
const KEEPS: &str = r#"
const kept = [];
geppio.endpoints.handle({ kind: "service", name: "keep", version: 1 }, (input) => {
  kept.push(input);
  return new Promise(() => {});
});
const waiting = [];
geppio.endpoints.handle({ kind: "service", name: "give", version: 1 }, (tooMuch) =>
  new Promise((answer) => { waiting.push(() => answer(tooMuch ? kept : kept[0])); }));
geppio.timer.on("go", () => { for (const answer of waiting.splice(0)) answer(); });
"#;

/// What an instance's memory grows by, in bytes.
const PAGE: usize = 65_536;

/// The most calls a plugin serves at once, for all its callers together: so many answers may have
/// to be written in one delivery.
const ANSWERS: usize = 64;

/// The text of a value of so many items, the second number. Keys and texts of its own are so among
/// the values of every seed, the first, since the engine holds a key once.
pub(super) type Made = Box<dyn Fn(usize, usize) -> String>;

fn joined(count: usize, item: impl Fn(usize) -> String) -> String {
    (0..count).map(item).collect::<Vec<_>>().join(",")
}

fn list(item: impl Fn(usize, usize) -> String + 'static) -> Made {
    Box::new(move |seed, count| format!("[{}]", joined(count, |n| item(seed, n))))
}

fn all(item: &str) -> Made {
    let item = item.to_owned();
    list(move |_, _| item.clone())
}

fn text(character: &'static str) -> Made {
    Box::new(move |_, count| format!("\"{}\"", character.repeat(count)))
}

/// What the name of a shape ends with whose texts the engine reads into more memory than they need,
/// since an escape in them has it make the text piece by piece: they weigh up to a fifth less than
/// they take.
const LOOSE: &str = "and a line break";

/// Shapes a value may have.
pub(super) fn shapes() -> Vec<(&'static str, Made)> {
    let deep = |open: &str, close: &str| format!("{}0{}", open.repeat(30), close.repeat(30));
    let texts = |character: &str, length| all(&format!("\"{}\"", character.repeat(length)));
    let ended = |letters| all(&format!("\"{}\\n\"", "a".repeat(letters)));
    vec![
        ("empty lists", all("[]")),
        ("empty objects", all("{}")),
        ("lists of one number", all("[0]")),
        ("lists of two numbers", all("[0,0]")),
        ("lists of five numbers", all("[0,0,0,0,0]")),
        ("lists 30 deep", all(&deep("[", "]"))),
        ("objects 30 deep", all(&deep("{\"a\":", "}"))),
        ("objects of one key", all(r#"{"a":0}"#)),
        (
            "objects of a key of their own",
            list(|seed, n| format!(r#"{{"k{seed}{n:x}":0}}"#)),
        ),
        (
            "objects of two keys of their own",
            list(|seed, n| format!(r#"{{"k{seed}{n:x}":0,"g{seed}{n:x}":0}}"#)),
        ),
        (
            "objects of ten keys of their own",
            list(|seed, n| format!("{{{}}}", joined(10, |k| format!(r#""k{seed}{k}{n:x}":0"#)))),
        ),
        (
            "objects of two keys, a set of their own",
            list(|seed, n| format!(r#"{{"a{seed}{}":0,"b{seed}{}":0}}"#, n / 300, n % 300)),
        ),
        (
            "objects of four keys, a set of their own",
            list(|seed, n| {
                let key = |k: usize| format!(r#""{k}{seed}k{}":0"#, n / 8_usize.pow(k as u32) % 8);
                format!("{{{}}}", joined(4, key))
            }),
        ),
        (
            "one object of many keys",
            Box::new(|seed, count| {
                format!("{{{}}}", joined(count, |n| format!(r#""k{seed}{n:x}":0"#)))
            }),
        ),
        (
            "objects of the same 26 keys",
            all(&format!(
                "{{{}}}",
                joined(26, |k| format!(r#""{}":0"#, char::from(b'a' + k as u8)))
            )),
        ),
        (
            "objects of the same 100 keys that are numbers",
            all(&format!("{{{}}}", joined(100, |k| format!(r#""{k}":0"#)))),
        ),
        (
            "objects of the same 100 keys that are numbers, each with a fraction",
            all(&format!("{{{}}}", joined(100, |k| format!(r#""{k}":8.2"#)))),
        ),
        (
            "objects of about 90 keys, a set of their own",
            list(|_, n| {
                // The printable characters but for some, which differ from object to object.
                let of = |k: usize| char::from(b' ' + k as u8);
                let has = |k: &usize| k % 93 != n % 93 && k % 93 != (n + 1 + n / 93) % 93;
                let keys: Vec<_> = (0..95)
                    .filter(|k| !matches!(of(*k), '"' | '\\') && has(k))
                    .map(|k| format!(r#""{}":0"#, of(k)))
                    .collect();
                format!("{{{}}}", keys.join(","))
            }),
        ),
        ("texts of one letter", texts("a", 1)),
        (
            "texts, each its own",
            list(|seed, n| format!(r#""{seed}{n:x}""#)),
        ),
        ("texts of 8 letters", texts("a", 8)),
        ("texts of 32 letters", texts("a", 32)),
        ("texts of 128 letters", texts("a", 128)),
        ("texts of one letter past U+00FF", texts("\u{100}", 1)),
        ("texts of 8 letters past U+00FF", texts("\u{100}", 8)),
        ("texts of 32 letters past U+00FF", texts("\u{100}", 32)),
        ("texts of 128 letters past U+00FF", texts("\u{100}", 128)),
        ("texts of 2 control characters", texts("\\u0001", 2)),
        ("texts of 100 control characters", texts("\\u0001", 100)),
        ("texts of 100 line breaks", texts("\\n", 100)),
        ("texts of 10 letters and a line break", ended(10)),
        ("texts of 243 letters and a line break", ended(243)),
        ("texts of 324 letters and a line break", ended(324)),
        ("texts of 2,000 letters and a line break", ended(2_000)),
        (
            "objects of a key of 100 control characters",
            all(&format!(r#"{{"{}":0}}"#, "\\u0001".repeat(100))),
        ),
        ("nulls", all("null")),
        ("falses", all("false")),
        ("whole numbers", all("0")),
        (
            "whole numbers of 13 digits",
            list(|_, n| format!("{}", 1_765_000_000_123_usize + 7_919 * n)),
        ),
        (
            "whole numbers of 16 digits",
            list(|_, n| format!("{}", 9_007_199_254_740_991 - 7_919 * n)),
        ),
        ("fractions", all("0.5")),
        ("fractions whose text takes long to find", all("8.2")),
        (
            "fractions of 16 digits",
            list(|_, n| format!("0.{}", 1_234_567_890_123_457 + 7_919 * n)),
        ),
        (
            "numbers of 21 digits",
            list(|_, n| format!("{}e5", 1_234_567_890_123_457 + 7_919 * n)),
        ),
        ("the least number with an exponent", all("1e21")),
        ("the greatest under a millionth", all("9.5e-7")),
        (
            "large numbers",
            list(|_, n| format!("{}e242", 1_234_567 + n)),
        ),
        (
            "small numbers",
            list(|_, n| format!("1.{}e-300", 234_567_890_123_457 + 7_919 * n)),
        ),
        (
            "large numbers whose text takes long to find",
            all("1.1e249"),
        ),
        (
            "small numbers whose text takes long to find",
            all("7.19e-307"),
        ),
        ("the largest numbers", all("1.2e308")),
        ("the smallest numbers", all("1.1e-322")),
        (
            "records of five members",
            list(|_, n| {
                let begins = format!(r#"{{"id":"n{n}","title":"Fix the build","done":false"#);
                begins + r#","at":1765000000000,"by":null}"#
            }),
        ),
        (
            "records of three members",
            list(|_, n| format!(r#"{{"id":{n},"name":"n{n}","done":false}}"#)),
        ),
        ("one long text", text("a")),
        ("one long text past U+00FF", text("\u{100}")),
        ("one long text of quotes", text("\\\"")),
        ("one long text of control characters", text("\\u0001")),
        (
            "one long text with a letter past U+00FF",
            Box::new(|_, count| format!("\"\u{100}{}\"", "a".repeat(count))),
        ),
    ]
}

fn service(name: &str) -> EndpointKey {
    EndpointKey {
        kind: EndpointKind::Service,
        name: Name::parse(name).expect("name"),
        version: EndpointVersion::new(1).expect("version"),
    }
}

/// The call of `name` with a value, as the host reads its text.
fn call(id: u64, name: &str, input: &str) -> Call {
    let of = format!(r#""kind":"service","name":"{name}","version":1"#);
    let caller = r#""caller":{"publisher":"local","id":"acme.test"}"#;
    let frame = format!(r#"{{"type":"call","id":{id},{of},{caller},"input":{input}}}"#);
    match ToGuest::decode(frame.as_bytes()) {
        Ok(ToGuest::Call(call)) => call,
        other => panic!("not a call: {other:?}"),
    }
}

/// How many items make a value as heavy as one for another plugin may be, or as long, nearly.
fn most(made: &Made) -> usize {
    let (mut fits, mut count) = (0, 64);
    // An item gets longer with its number, and what several share counts less in more of them. Past
    // the most the weight says only that.
    for _ in 0..8 {
        let input = call(1, "keep", &made(1, count)).input;
        let (weight, length) = (input.weight(), input.encoded_len());
        if weight > limits::VALUE_WEIGHT || length > limits::VALUE_BYTES {
            count = usize::midpoint(fits, count);
            continue;
        }
        fits = count;
        let (heavier, longer) = (count * limits::VALUE_WEIGHT, count * limits::VALUE_BYTES);
        count = (heavier / weight).min(longer / length) * 99 / 100;
        if count <= fits {
            break;
        }
    }
    fits
}

/// What a delivery took: in all its turns, and in the longest one.
#[derive(Default)]
struct Took {
    whole: Duration,
    longest: Duration,
    turns: usize,
    /// How many of its answers told that they were too large.
    too_large: usize,
}

/// A plugin that runs [`KEEPS`] with the most memory and time a plugin may have.
struct Keeper {
    started: Started,
    made: Made,
    count: usize,
}

impl Keeper {
    fn new(made: Made) -> Keeper {
        let budgets = Budgets::new(128, 10_000).expect("the most of both");
        let started = start_exposing(KEEPS, budgets, vec![service("keep"), service("give")]);
        assert!(matches!(started.end, TurnEnd::Settled { .. }));
        let count = most(&made);
        Keeper {
            started,
            made,
            count,
        }
    }

    /// Hands it a value to keep; what it weighs, its length, and the time it took to read.
    fn keep(&mut self, seed: usize) -> (usize, usize, Duration) {
        let value = (self.made)(seed, self.count);
        let (weight, length, call) = self.call("keep", &value);
        assert!(weight <= limits::VALUE_WEIGHT, "{weight}");
        (weight, length, self.deliver(&call).whole)
    }

    /// Has it write so many answers in one delivery.
    fn answer(&mut self, answers: usize, too_much: bool) -> Took {
        for _ in 0..answers {
            let (_, _, call) = self.call("give", &too_much.to_string());
            self.deliver(&call);
        }
        self.deliver(&ToGuest::Event(Event::Timer {
            name: Name::parse("go").expect("name"),
        }))
    }

    fn call(&mut self, name: &str, input: &str) -> (usize, usize, ToGuest) {
        let id = self.started.channel.next_call_id().expect("an id").get();
        let call = call(id, name, input);
        let (weight, length) = (call.input.weight(), call.input.encoded_len());
        (weight, length, ToGuest::Call(call))
    }

    fn deliver(&mut self, frame: &ToGuest) -> Took {
        let frame = frame.encode();
        let Started {
            runtime, instance, ..
        } = &mut self.started;
        let mut took = Took::default();
        let mut from = Instant::now();
        let mut turn = runtime.deliver(instance, frame.as_bytes(), wall());
        loop {
            let one = from.elapsed();
            took.whole += one;
            took.longest = took.longest.max(one);
            took.turns += 1;
            let (frames, end) = turn.into_parts();
            let too_large = br#""error":{"code":"tooLarge"}}"#;
            let said = frames.iter().filter(|frame| frame.ends_with(too_large));
            took.too_large += said.count();
            match end {
                TurnEnd::Settled { .. } => return took,
                TurnEnd::More { .. } => {}
                TurnEnd::Breach(breach) => panic!("it broke its {breach:?}"),
            }
            from = Instant::now();
            turn = runtime.go_on(instance, wall());
        }
    }

    fn memory(&self) -> usize {
        self.started.instance.memory_bytes().expect("it lives")
    }

    /// The memory it keeps for so many values, what they weigh, and the length of the longest and
    /// the most time to read one.
    fn kept(&mut self, values: usize) -> (usize, usize, usize, Duration) {
        // What a delivery takes for a moment stays with the memory: the first is not counted.
        let (_, mut length, mut read) = self.keep(0);
        let (before, mut weight) = (self.memory(), 0);
        for seed in 1..=values {
            let one = self.keep(seed);
            weight += one.0;
            (length, read) = (length.max(one.1), read.max(one.2));
        }
        (self.memory() - before, weight, length, read)
    }
}

/// Whatever its shape, a value takes no more memory than it weighs, or a fifth more ([`LOOSE`]): so
/// the sums of what others may bring an instance are sums of its memory. And what the host takes,
/// the module lets out.
#[test]
fn a_message_of_many_values_weighs_what_it_takes() {
    for (name, made) in shapes() {
        let mut keeper = Keeper::new(made);
        let (kept, weight, ..) = keeper.kept(4);
        let more = if name.ends_with(LOOSE) { weight / 5 } else { 0 };
        let most = weight + more + PAGE;
        assert!(kept <= most, "{name}: {kept} bytes kept, weigh {weight}");
        assert_eq!(keeper.answer(1, false).too_large, 0, "{name}: not let out");
    }
}

#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_what_a_value_takes() {
    for (name, made) in shapes() {
        const VALUES: usize = 4;
        let mut keeper = Keeper::new(made);
        let (kept, weight, length, read) = keeper.kept(VALUES);
        let refused = keeper.answer(ANSWERS, true);
        assert_eq!(refused.too_large, ANSWERS, "{name}");
        let wrote = keeper.answer(ANSWERS, false);
        assert_eq!(wrote.too_large, 0, "{name}");
        let of = |took: &Took| {
            let Took { whole, longest, .. } = took;
            format!("{whole:?}, the longest of {} turns {longest:?}", took.turns)
        };
        println!(
            "{name}: {} items, {length} bytes, weighs {}, {} kept ({:.2}); read in {read:?} at \
             most; {ANSWERS} answers in {}, as many too large in {}",
            keeper.count,
            weight / VALUES,
            kept / VALUES,
            kept as f64 / weight as f64,
            of(&wrote),
            of(&refused),
        );
    }
}
