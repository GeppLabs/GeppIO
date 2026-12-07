//! Properties over generated inputs, from a seeded linear congruential generator, so every
//! run checks the same inputs and a failure names its seed (`docs/development/testing.md`):
//!
//! - `within` agrees with an independent model over a finite universe: `within(a, b)` exactly
//!   when every concrete path or origin `a` reaches, `b` reaches (near names and near origins
//!   included), never across kinds;
//! - reading mutations of every valid manifest and frame (bytes flipped, cut, repeated, nested)
//!   never panics and gives a typed outcome, and what is read round-trips.
// The whole crate is test code; this lets its helpers unwrap and panic like the tests do.
#![cfg(test)]

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use geppio_format::Plain;
use geppio_plugin_api::protocol::{Channel, ToGuest};
use geppio_plugin_api::scope::{Scope, ScopeKind};
use geppio_plugin_api::{ApiLevel, Received, manifest};
use serde_json::{Value, json};

/// A seeded linear congruential generator (Knuth's MMIX constants).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Origins near one another: the same host on another port, a host one letter shorter or
/// longer, another name, an A-label.
const ORIGINS: [&str; 7] = [
    "https://a.example.com",
    "https://a.example.com:8443",
    "https://a.example.com:8444",
    "https://a.example.co",
    "https://aa.example.com",
    "https://b.example.com",
    "https://xn--bcher-kva.example",
];

/// Spellings of those origins that are no origin: a trailing dot, the default port written,
/// a leading zero, uppercase, a path.
const NOT_ORIGINS: [&str; 5] = [
    "https://a.example.com.",
    "https://a.example.com:443",
    "https://a.example.com:08443",
    "https://A.example.com",
    "https://a.example.com/",
];

/// Names near one another: a name, the same with a letter more or less, another case.
const NAMES: [&str; 5] = ["src", "src2", "sr", "Src", "docs"];

/// The deepest generated prefix, and of the paths of the universe.
const DEPTH: usize = 3;

/// Budgets at their ends and next to one another.
const MEMORY: [u64; 5] = [33, 34, 64, 127, 128];
const TIME: [u64; 5] = [2_001, 2_002, 5_000, 9_999, 10_000];
const STORAGE: [u64; 5] = [2, 3, 32, 63, 64];

fn read(kind: ScopeKind, value: Value) -> Option<Scope> {
    Scope::parse(kind, &Plain::from_host_value(value).ok()?).ok()
}

/// A scope of `kind`, generated: a number in range, a subset of the origins, prefixes of up to
/// three names with none under another, an access.
fn scope(rng: &mut Lcg, kind: ScopeKind) -> Scope {
    loop {
        let value = match kind {
            ScopeKind::Memory => json!({ "memoryMiB": MEMORY[rng.below(MEMORY.len())] }),
            ScopeKind::Time => json!({ "eventMs": TIME[rng.below(TIME.len())] }),
            ScopeKind::Storage => json!({ "storageMiB": STORAGE[rng.below(STORAGE.len())] }),
            ScopeKind::Access => {
                let access = ["read", "write"][rng.below(2)];
                json!({ "access": access })
            }
            ScopeKind::Origins => {
                let mut list: Vec<&str> = ORIGINS
                    .iter()
                    .copied()
                    .filter(|_| rng.below(3) == 0)
                    .collect();
                if list.is_empty() {
                    list.push(ORIGINS[rng.below(ORIGINS.len())]);
                }
                json!({ "origins": list })
            }
            ScopeKind::Prefixes => {
                let mut list: Vec<String> = Vec::new();
                for _ in 0..1 + rng.below(3) {
                    let prefix = if rng.below(8) == 0 {
                        ".".to_owned()
                    } else {
                        let depth = 1 + rng.below(DEPTH);
                        (0..depth)
                            .map(|_| NAMES[rng.below(NAMES.len())])
                            .collect::<Vec<_>>()
                            .join("/")
                    };
                    list.push(prefix);
                }
                json!({ "paths": list })
            }
            ScopeKind::None => unreachable!("a capability without a scope has no scope"),
        };
        // A list with one prefix under another, or repeated, is no scope: draw again.
        if let Some(scope) = read(kind, value) {
            return scope;
        }
    }
}

/// A concrete thing a scope may reach.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Thing {
    /// An amount of a budget.
    Amount(u64),
    /// A path of the project, its names joined by `/`; empty for the project's folder.
    Path(String),
    /// A host and a port.
    Endpoint(String, u16),
    /// What a picked object allows.
    Access(&'static str),
}

/// Every path of the universe: the project's folder and every path of up to [`DEPTH`] names.
fn paths() -> Vec<String> {
    let mut out = vec![String::new()];
    let mut level = vec![String::new()];
    for _ in 0..DEPTH {
        let mut next = Vec::new();
        for path in &level {
            for name in NAMES {
                next.push(if path.is_empty() {
                    name.to_owned()
                } else {
                    format!("{path}/{name}")
                });
            }
        }
        out.extend(next.iter().cloned());
        level = next;
    }
    out
}

/// The universe: no amount and every generated amount, every path, every host of the origins
/// (a trailing-dot spelling among them) on every port they use, both accesses.
fn universe() -> Vec<Thing> {
    let amounts = MEMORY.iter().chain(&TIME).chain(&STORAGE).copied();
    let mut out: Vec<Thing> = std::iter::once(0)
        .chain(amounts)
        .map(Thing::Amount)
        .collect();
    out.extend(paths().into_iter().map(Thing::Path));
    let hosts = [
        "a.example.com",
        "a.example.com.",
        "a.example.co",
        "aa.example.com",
        "b.example.com",
        "xn--bcher-kva.example",
    ];
    for host in hosts {
        for port in [443, 8443, 8444, 1] {
            out.push(Thing::Endpoint(host.into(), port));
        }
    }
    out.extend([Thing::Access("read"), Thing::Access("write")]);
    out
}

/// What the model says `scope` reaches of `universe`, from the scope's JSON alone: an amount up
/// to its own, a path equal to or below one of its prefixes (by text, `/` between names), the
/// host and port of one of its origins (443 when none is written), read for read and both for
/// write.
fn reach(scope: &Scope, universe: &[Thing]) -> BTreeSet<Thing> {
    let json = scope.to_json();
    let (member, value) = json
        .as_object()
        .and_then(|object| object.iter().next())
        .unwrap();
    let texts = || -> Vec<String> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.as_str().unwrap().to_owned())
            .collect()
    };
    let reached = |thing: &Thing| -> bool {
        match (member.as_str(), thing) {
            ("memoryMiB" | "eventMs" | "storageMiB", Thing::Amount(n)) => {
                *n <= value.as_u64().unwrap()
            }
            ("paths", Thing::Path(path)) => texts().iter().any(|prefix| {
                prefix == "." || path == prefix || path.starts_with(&format!("{prefix}/"))
            }),
            ("origins", Thing::Endpoint(host, port)) => texts().iter().any(|origin| {
                let rest = origin.strip_prefix("https://").unwrap();
                let (h, p) = match rest.split_once(':') {
                    Some((h, p)) => (h, p.parse::<u16>().unwrap()),
                    None => (rest, 443),
                };
                h == host && p == *port
            }),
            ("access", Thing::Access(access)) => {
                value.as_str() == Some("write") || value.as_str() == Some(access)
            }
            _ => false,
        }
    };
    universe
        .iter()
        .filter(|thing| reached(thing))
        .cloned()
        .collect()
}

#[test]
fn within_agrees_with_reach_over_a_finite_universe() {
    let universe = universe();
    for spelling in NOT_ORIGINS {
        assert!(
            read(ScopeKind::Origins, json!({ "origins": [spelling] })).is_none(),
            "{spelling}"
        );
    }
    // Every generated prefix and origin is itself in the universe, so reach decides `within`.
    let kinds = [
        ScopeKind::Memory,
        ScopeKind::Time,
        ScopeKind::Storage,
        ScopeKind::Access,
        ScopeKind::Origins,
        ScopeKind::Prefixes,
    ];
    let mut agreed = [0usize; 2];
    for seed in 0..400u64 {
        let mut rng = Lcg(seed);
        for kind in kinds {
            let scopes = [
                scope(&mut rng, kind),
                scope(&mut rng, kind),
                scope(&mut rng, kind),
            ];
            let reaches: Vec<BTreeSet<Thing>> =
                scopes.iter().map(|s| reach(s, &universe)).collect();
            for (a, ra) in scopes.iter().zip(&reaches) {
                assert!(!ra.is_empty(), "seed {seed}: {a:?} reaches nothing");
                for (b, rb) in scopes.iter().zip(&reaches) {
                    let model = ra.is_subset(rb);
                    assert_eq!(a.within(b), model, "seed {seed}: {a:?} within {b:?}");
                    agreed[usize::from(model)] += 1;
                }
            }
            for other in kinds.iter().filter(|other| **other != kind) {
                let foreign = scope(&mut rng, *other);
                let a = &scopes[0];
                assert!(!a.within(&foreign) && !foreign.within(a), "seed {seed}");
            }
        }
    }
    // Both answers are exercised, `true` well beyond the 7,200 pairs of a scope with itself.
    assert!(agreed[0] > 5_000 && agreed[1] > 7_200 + 5_000, "{agreed:?}");
}

#[test]
fn near_names_and_origins_are_not_within_one_another() {
    let universe = universe();
    let paths = |list: &[&str]| read(ScopeKind::Prefixes, json!({ "paths": list })).unwrap();
    let origins = |list: &[&str]| read(ScopeKind::Origins, json!({ "origins": list })).unwrap();
    for (narrow, wide, expected) in [
        (paths(&["src2"]), paths(&["src"]), false),
        (paths(&["sr"]), paths(&["src"]), false),
        (paths(&["src"]), paths(&["sr"]), false),
        (paths(&["Src/src"]), paths(&["src"]), false),
        (paths(&["src/src2"]), paths(&["src"]), true),
        (paths(&["src"]), paths(&["."]), true),
        (paths(&["."]), paths(&["src", "docs"]), false),
        (
            origins(&["https://a.example.com:8443"]),
            origins(&["https://a.example.com"]),
            false,
        ),
        (
            origins(&["https://a.example.com"]),
            origins(&["https://a.example.com:8443"]),
            false,
        ),
        (
            origins(&["https://a.example.com:8444"]),
            origins(&["https://a.example.com:8443"]),
            false,
        ),
        (
            origins(&["https://aa.example.com"]),
            origins(&["https://a.example.com"]),
            false,
        ),
        (
            origins(&["https://a.example.co"]),
            origins(&["https://a.example.com"]),
            false,
        ),
        (
            origins(&["https://a.example.com"]),
            origins(&["https://b.example.com", "https://a.example.com"]),
            true,
        ),
    ] {
        let model = reach(&narrow, &universe).is_subset(&reach(&wide, &universe));
        assert_eq!(model, expected, "model: {narrow:?} within {wide:?}");
        assert_eq!(narrow.within(&wide), expected, "{narrow:?} within {wide:?}");
    }
}

const MANIFESTS: [&str; 3] = [
    r#"{"kind":"geppio-plugin","version":1,"api":"1.0","id":"acme.hello","name":{"en":"Hello"},"pluginVersion":"0.1.0","entry":"main.js","activation":"onDemand","capabilities":[],"exposes":[],"consumes":[]}"#,
    r#"{"kind":"geppio-plugin","version":1,"api":"1.0","id":"acme.notes","name":{"en":"Notes","pt-BR":"Notas"},"pluginVersion":"1.2.0","entry":"dist/notes.js","activation":"onDemand","capabilities":[],"exposes":[{"kind":"service","name":"notes.search","version":1,"protected":true,"purpose":{"en":"Finds notes."}}],"consumes":[{"provider":{"publisher":"local","id":"acme.tags"},"kind":"event","name":"tags.changed","version":1,"purpose":{"en":"Follows tags."}}]}"#,
    r#"{"kind":"geppio-plugin","version":1,"api":"1.0","id":"acme.ticker","name":{"en":"Ticker"},"pluginVersion":"2.0.0","entry":"ticker.js","activation":"startup","capabilities":[{"name":"background.persistent","purpose":{"en":"Counts."}},{"name":"budget.memory","scope":{"memoryMiB":64},"purpose":{"en":"Keeps."}}],"exposes":[],"consumes":[]}"#,
];

const FRAMES: [&str; 8] = [
    r#"{"type":"request","id":1,"method":"storage.get","params":{"key":"notes/today"}}"#,
    r#"{"type":"request","id":1,"method":"storage.set","params":{"key":"k","value":{"b":[1,2.5,null],"a":"x"}}}"#,
    r#"{"type":"request","id":1,"method":"endpoints.call","params":{"provider":{"publisher":"local","id":"acme.notes"},"kind":"service","name":"notes.search","version":1,"input":{"w":"x"},"timeoutMs":2000}}"#,
    r#"{"type":"request","id":1,"method":"timer.set","params":{"name":"tick","afterMs":1000,"everyMs":60000}}"#,
    r#"{"type":"log","level":"info","message":"7 notes"}"#,
    r#"{"type":"started"}"#,
    r#"{"type":"startFailed","message":"x"}"#,
    r#"{"type":"cancel","id":1}"#,
];

const HOST_FRAMES: [&str; 4] = [
    r#"{"type":"call","id":1,"kind":"service","name":"notes.search","version":1,"caller":{"publisher":"local","id":"acme.digest"},"input":{"w":"x"}}"#,
    r#"{"type":"event","source":"endpoint","provider":{"publisher":"local","id":"acme.notes"},"name":"notes.changed","version":1,"payload":[1],"dropped":2}"#,
    r#"{"type":"reply","id":3,"error":{"code":"invalid","reason":"params","field":"/key"}}"#,
    r#"{"type":"reply","id":3,"error":{"code":"failed","failure":"storage"}}"#,
];

/// One mutation of `bytes`.
fn mutate(rng: &mut Lcg, bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    let at = rng.below(out.len());
    match rng.below(7) {
        0 => out[at] ^= 1 << rng.below(8),
        1 => out.truncate(at),
        2 => {
            let end = (at + 1 + rng.below(16)).min(out.len());
            let slice = out[at..end].to_vec();
            out.splice(at..at, slice);
        }
        3 => {
            let nesting = b"[{\"a\":".repeat(1 + rng.below(30));
            out.splice(at..at, nesting);
        }
        4 => out[at] = [b'"', b'\\', b'{', b'}', b'[', b']', b',', b':', 0xff, 0xc0][rng.below(10)],
        5 => {
            out.remove(at);
        }
        _ => {
            let odd = format!("{}{}{}u0000{}ud800", '\u{202e}', '\u{feff}', '\\', '\\');
            out.splice(at..at, odd.into_bytes());
        }
    }
    out
}

#[test]
fn reading_mutations_never_panics_and_round_trips() {
    for seed in 0..600u64 {
        let mut rng = Lcg(seed);
        for (index, text) in MANIFESTS.iter().enumerate() {
            let bytes = mutate(&mut rng, text.as_bytes());
            let read = catch_unwind(|| manifest::parse(&bytes))
                .unwrap_or_else(|_| panic!("seed {seed}: manifest {index} panicked"));
            if let Ok(read) = read {
                let again = manifest::parse(read.canonical_json().as_bytes());
                assert_eq!(again.as_ref(), Ok(&read), "seed {seed}: manifest {index}");
            }
        }
        for (index, text) in FRAMES.iter().enumerate() {
            let bytes = mutate(&mut rng, text.as_bytes());
            let mut channel = Channel::new(ApiLevel::CURRENT);
            let read = catch_unwind(AssertUnwindSafe(|| channel.receive(&bytes)))
                .unwrap_or_else(|_| panic!("seed {seed}: frame {index} panicked"));
            if let Ok(Received::Frame(frame)) = read {
                let encoded = frame.frame().encode();
                match Channel::new(ApiLevel::CURRENT).receive(encoded.as_bytes()) {
                    Ok(Received::Frame(again)) => {
                        assert_eq!(again, frame, "seed {seed}: frame {index}")
                    }
                    other => panic!("seed {seed}: frame {index}: {other:?}"),
                }
            }
        }
        for (index, text) in HOST_FRAMES.iter().enumerate() {
            let bytes = mutate(&mut rng, text.as_bytes());
            let read = catch_unwind(|| ToGuest::decode(&bytes))
                .unwrap_or_else(|_| panic!("seed {seed}: host frame {index} panicked"));
            if let Ok(frame) = read {
                let encoded = frame.encode();
                let again = ToGuest::decode(encoded.as_bytes()).map(|f| f.encode());
                assert_eq!(again, Ok(encoded), "seed {seed}: host frame {index}");
            }
        }
    }
}

#[test]
fn reading_arbitrary_bytes_never_panics() {
    for seed in 0..2_000u64 {
        let mut rng = Lcg(seed);
        let len = rng.below(200);
        let bytes: Vec<u8> = (0..len).map(|_| (rng.next() & 0xff) as u8).collect();
        let outcome = catch_unwind(|| {
            let _ = manifest::parse(&bytes);
            let _ = Channel::new(ApiLevel::CURRENT).receive(&bytes);
            let _ = ToGuest::decode(&bytes);
        });
        assert!(outcome.is_ok(), "seed {seed} panicked");
    }
}
