//! Properties over generated inputs, from a seeded linear congruential generator, so every
//! run checks the same inputs and a failure names its seed (`docs/development/testing.md`):
//!
//! - `within` agrees with an independent model over a finite universe: `within(a, b)` exactly
//!   when every concrete path or origin `a` reaches, `b` reaches (near names and near origins
//!   included), never across kinds;
//! - reading mutations of every valid manifest and frame (bytes flipped, cut, repeated, nested)
//!   never panics and gives a typed outcome, and what is read round-trips;
//! - a text made of generated pieces reads in a table, and is shown by the host, exactly when
//!   an independent model of the two sets of rules says so, and is refused for the reason it
//!   gives;
//! - reading mutations of text tables never panics, and an error of theirs names a key only
//!   within the letters and the length of one;
//! - reading mutations of a tree never panics, what is read round-trips, and an error of theirs
//!   names a place only by the contract's own members and positions.
// The whole crate is test code; this lets its helpers unwrap and panic like the tests do.
#![cfg(test)]

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use geppio_format::Plain;
use geppio_plugin_api::protocol::{Channel, METHODS, ReplyError, ToGuest};
use geppio_plugin_api::scope::{Scope, ScopeKind};
use geppio_plugin_api::view::kind::{Kind, OPTION, RESERVED_FIELDS, RESERVED_IN_TEXT};
use geppio_plugin_api::{
    ApiError, ApiLevel, FieldName, Locale, ManifestProblem, Received, Texts, Tree, manifest,
};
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
            // Compared whole, with none within another by less: `scope/program/tests.rs`.
            ScopeKind::Programs => unreachable!("no part of a program is a program"),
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

const MANIFESTS: [&str; 4] = [
    r#"{"kind":"geppio-plugin","version":1,"api":"1.0","id":"acme.hello","name":{"en":"Hello"},"pluginVersion":"0.1.0","entry":"main.js","activation":"onDemand","capabilities":[],"exposes":[],"consumes":[]}"#,
    r#"{"kind":"geppio-plugin","version":1,"api":"1.0","id":"acme.notes","name":{"en":"Notes","pt-BR":"Notas"},"pluginVersion":"1.2.0","entry":"dist/notes.js","activation":"onDemand","capabilities":[],"exposes":[{"kind":"service","name":"notes.search","version":1,"protected":true,"purpose":{"en":"Finds notes."}}],"consumes":[{"provider":{"publisher":"local","id":"acme.tags"},"kind":"event","name":"tags.changed","version":1,"purpose":{"en":"Follows tags."}}]}"#,
    r#"{"kind":"geppio-plugin","version":1,"api":"1.0","id":"acme.ticker","name":{"en":"Ticker"},"pluginVersion":"2.0.0","entry":"ticker.js","activation":"startup","capabilities":[{"name":"background.persistent","purpose":{"en":"Counts."}},{"name":"budget.memory","scope":{"memoryMiB":64},"purpose":{"en":"Keeps."}}],"exposes":[],"consumes":[]}"#,
    r#"{"kind":"geppio-plugin","version":1,"api":"1.1","id":"acme.chat","name":{"en":"Chat"},"pluginVersion":"1.0.0","entry":"main.js","activation":"onDemand","capabilities":[{"name":"ui.widget","purpose":{"en":"Shows."}},{"name":"ui.panel","purpose":{"en":"Lists."}},{"name":"status.item","purpose":{"en":"Counts."}}],"exposes":[],"consumes":[],"texts":{"en":"texts/en.json","pt-BR":"texts/pt-br.json"},"contributes":{"widgets":[{"name":"chat","title":"chat.title","category":"development","sizes":{"min":{"width":320,"height":240},"default":{"width":480,"height":640}},"regions":["main","sidebar"],"view":"views/chat.json"}],"panels":[{"name":"chats","title":"chats.title","icon":"list","place":"activity"}],"statusItems":[{"name":"status","title":"status.title","icon":"bell","text":"status.idle","bind":"status.text"}]}}"#,
];

const TABLES: [&str; 2] = [
    r#"{"kind":"geppio-plugin-texts","version":1,"texts":{"chat.title":"Chat","chats.title":"Chats","status.idle":"Idle","status.title":"Chats that run"}}"#,
    r#"{"kind":"geppio-plugin-texts","version":1,"texts":{"chat.title":"Conversa","chats.title":"Conversas","status.idle":"Parado","status.title":"Conversas em curso"}}"#,
];

const FRAMES: [&str; 12] = [
    r#"{"type":"request","id":1,"method":"storage.get","params":{"key":"notes/today"}}"#,
    r#"{"type":"request","id":1,"method":"storage.set","params":{"key":"k","value":{"b":[1,2.5,null],"a":"x"}}}"#,
    r#"{"type":"request","id":1,"method":"endpoints.call","params":{"provider":{"publisher":"local","id":"acme.notes"},"kind":"service","name":"notes.search","version":1,"input":{"w":"x"},"timeoutMs":2000}}"#,
    r#"{"type":"request","id":1,"method":"timer.set","params":{"name":"tick","afterMs":1000,"everyMs":60000}}"#,
    r#"{"type":"request","id":1,"method":"ui.render","params":{"surface":"agents","tree":{"kind":"column","gap":2.5,"children":[{"kind":"list","key":"chats","label":{"text":"chats"},"children":[{"kind":"listItem","key":"c42","name":{"data":"One"},"children":[]}]}]}}}"#,
    r#"{"type":"request","id":1,"method":"ui.values","params":{"source":"agents","values":{"count":"3 running","busy":true,"note":null}}}"#,
    r#"{"type":"request","id":1,"method":"ui.append","params":{"source":"agents","field":"answer","at":3,"text":" and more"}}"#,
    r#"{"type":"request","id":1,"method":"ui.focus","params":{"surface":"agents","list":"chats","row":"c42","key":"pin"}}"#,
    r#"{"type":"log","level":"info","message":"7 notes"}"#,
    r#"{"type":"started"}"#,
    r#"{"type":"startFailed","message":"x"}"#,
    r#"{"type":"cancel","id":1}"#,
];

const HOST_FRAMES: [&str; 6] = [
    r#"{"type":"event","source":"ui","event":"change","surface":"agents","list":"chats","row":"c42","key":"name","value":"One","dropped":2}"#,
    r#"{"type":"event","source":"ui","event":"visible","surface":"agents","shown":true,"dropped":0}"#,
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

/// The names a refusal of a tree may give back: those of the contract, kept ones included.
fn tree_members() -> BTreeSet<&'static str> {
    let of_any = [
        "kind", "key", "visible", "children", "bind", "data", "text", "args",
    ];
    let fields = Kind::ALL.iter().flat_map(|kind| kind.spec().fields);
    fields
        .chain(OPTION)
        .map(|field| field.name)
        .chain(of_any)
        .chain(RESERVED_FIELDS.iter().chain(RESERVED_IN_TEXT).copied())
        .collect()
}

/// Whether the place a refused request names is a member of a method and, below it, only what the
/// contract defines there: a name or a position of a tree, the two names of a provider, a field
/// within its grammar. Nothing else that a plugin wrote is given back to it.
fn names_only_members(field: &str, tree: &BTreeSet<&str>) -> bool {
    let mut parts = field.split('/').skip(1);
    let first = parts.next().unwrap_or_default();
    let mut params = METHODS.iter().flat_map(|method| method.params);
    params.any(|param| param.name == first)
        && parts.all(|part| match first {
            "tree" => tree.contains(part) || part.parse::<usize>().is_ok(),
            "values" => FieldName::parse(part).is_ok(),
            "provider" => ["publisher", "id"].contains(&part),
            _ => false,
        })
}

#[test]
fn reading_mutations_never_panics_and_round_trips() {
    let tree = tree_members();
    let mut outcomes = [0usize; 3];
    for seed in 0..600u64 {
        let mut rng = Lcg(seed);
        for (index, text) in MANIFESTS.iter().enumerate() {
            let bytes = mutate(&mut rng, text.as_bytes());
            let read = catch_unwind(|| manifest::parse(&bytes))
                .unwrap_or_else(|_| panic!("seed {seed}: manifest {index} panicked"));
            if let Ok(read) = read {
                let again = manifest::parse(read.canonical_json().as_bytes());
                assert_eq!(again.as_ref(), Ok(&read), "seed {seed}: manifest {index}");
                let texts = Texts::parse(TABLES[0].as_bytes(), None);
                let shown = texts.map(|texts| catch_unwind(|| read.shown(&texts)));
                assert!(shown.is_ok_and(|shown| shown.is_ok()), "seed {seed}: shown");
            }
        }
        for (index, text) in FRAMES.iter().enumerate() {
            let bytes = mutate(&mut rng, text.as_bytes());
            let mut channel = Channel::new(ApiLevel::CURRENT);
            let read = catch_unwind(AssertUnwindSafe(|| channel.receive(&bytes)))
                .unwrap_or_else(|_| panic!("seed {seed}: frame {index} panicked"));
            match read {
                Ok(Received::Frame(frame)) => {
                    let encoded = frame.frame().encode();
                    match Channel::new(ApiLevel::CURRENT).receive(encoded.as_bytes()) {
                        Ok(Received::Frame(again)) => {
                            assert_eq!(again, frame, "seed {seed}: frame {index}")
                        }
                        other => panic!("seed {seed}: frame {index}: {other:?}"),
                    }
                    outcomes[0] += 1;
                }
                Ok(Received::Refused { error, .. }) => {
                    if let ReplyError::Invalid {
                        field: Some(field), ..
                    } = &error
                    {
                        let known = names_only_members(field.as_str(), &tree);
                        assert!(known, "seed {seed}: frame {index}: {field:?}");
                    }
                    outcomes[1] += 1;
                }
                Ok(other) => panic!("seed {seed}: frame {index}: {other:?}"),
                Err(_) => outcomes[2] += 1,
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
    // Read, refused and fatal: each happens often enough to say something.
    assert!(outcomes.iter().all(|n| *n > 50), "{outcomes:?}");
}

/// The key an error of a table names, if it names one.
fn named(error: &ApiError) -> Option<&str> {
    match error {
        ApiError::Texts { path, .. } => path.as_str().strip_prefix("/texts/"),
        other => panic!("an error of a table: {other:?}"),
    }
}

#[test]
fn reading_mutated_tables_never_panics_and_names_only_keys() {
    let mut outcomes = [0usize; 3];
    for seed in 0..4_000u64 {
        let mut rng = Lcg(seed);
        let [en, pt_br] = TABLES.map(str::as_bytes);
        let mutated = mutate(&mut rng, if seed % 2 == 0 { en } else { pt_br });
        let read = if seed % 2 == 0 {
            catch_unwind(|| Texts::parse(&mutated, Some(pt_br)))
        } else {
            catch_unwind(|| Texts::parse(en, Some(&mutated)))
        };
        match read.unwrap_or_else(|_| panic!("seed {seed}: a table panicked")) {
            Ok(_) => outcomes[0] += 1,
            Err(error) => match named(&error) {
                Some(key) => {
                    let letter = |b: u8| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.');
                    let safe = key.len() <= 64 && key.bytes().all(letter);
                    assert!(safe, "seed {seed}: {key:?}");
                    outcomes[1] += 1;
                }
                None => outcomes[2] += 1,
            },
        }
    }
    assert!(outcomes.iter().all(|n| *n > 50), "{outcomes:?}");
}

/// A view file with most kinds and every spelling of a value.
const VIEW: &str = r##"{"kind":"geppio-plugin-view","version":1,"view":{"kind":"column","gap":8,"padding":4.5,"align":"start","grow":true,"children":[{"kind":"row","justify":"between","wrap":true,"children":[{"kind":"text","text":{"text":"agents.title","args":["3"]},"variant":"heading","color":"muted","wrap":true},{"kind":"icon","icon":"bell","color":"#0a1b2c80","label":{"data":"main.rs"}},{"kind":"badge","text":{"bind":"status.text","text":"status.idle"},"visible":{"bind":"status.shown"}}]},{"kind":"divider","key":"line"},{"kind":"list","key":"agents","label":{"text":"agents.title"},"selected":"b","revision":2,"children":[{"kind":"listItem","key":"a","name":{"data":"A"},"children":[{"kind":"button","key":"go","label":{"text":"go"},"icon":"check","iconOnly":true,"variant":"primary"}]},{"kind":"listItem","key":"b","name":{"data":"B"},"children":[{"kind":"button","key":"go","label":{"text":"go"},"disabled":true}]}]},{"kind":"scroll","key":"page","children":[{"kind":"textField","key":"name","label":{"text":"name"},"value":"x","placeholder":{"text":"name.hint"}},{"kind":"toggle","key":"on","label":{"text":"on"},"value":true},{"kind":"checkbox","key":"all","label":{"text":"all"},"value":false,"disabled":{"bind":"status.busy"}},{"kind":"select","key":"model","label":{"text":"model"},"options":[{"key":"m1","label":{"data":"One"}},{"key":"m2","label":{"data":"Two"},"disabled":true}],"value":"m1"},{"kind":"segmented","key":"mode","label":{"text":"mode"},"options":[]}]},{"kind":"tabs","key":"parts","label":{"text":"parts"},"value":"one","children":[{"kind":"tab","key":"one","label":{"text":"one"},"children":[]}]}]}}"##;

#[test]
fn reading_mutated_trees_never_panics_and_names_only_members() {
    let mut members = tree_members();
    members.insert("view");
    let parse = |bytes: &[u8]| Tree::parse_file(bytes, ApiLevel::CURRENT);
    assert!(parse(VIEW.as_bytes()).is_ok());
    let mut outcomes = [0usize; 3];
    for seed in 0..4_000u64 {
        let mut rng = Lcg(seed);
        let bytes = mutate(&mut rng, VIEW.as_bytes());
        let read = catch_unwind(|| parse(&bytes))
            .unwrap_or_else(|_| panic!("seed {seed}: a tree panicked"));
        match read {
            Ok(tree) => {
                let start = r#"{"kind":"geppio-plugin-view","version":1,"view":"#;
                let again = format!("{start}{}}}", tree.canonical_json());
                assert_eq!(parse(again.as_bytes()), Ok(tree), "seed {seed}");
                outcomes[0] += 1;
            }
            Err(ApiError::View { path, .. }) => {
                let known = |step: &str| members.contains(step) || step.parse::<usize>().is_ok();
                let path = path.as_str();
                assert!(path.split('/').skip(1).all(known), "seed {seed}: {path}");
                outcomes[if path.is_empty() { 1 } else { 2 }] += 1;
            }
            Err(other) => panic!("seed {seed}: an error of a tree: {other:?}"),
        }
    }
    assert!(outcomes.iter().all(|n| *n > 50), "{outcomes:?}");
}

/// Pieces of texts that the rules tell apart: plain ones, what only a plugin's own area may
/// hold, what no text may, the host's name and halves of its names.
const PIECES: [&str; 14] = [
    "Chats",
    "7",
    "\u{e9}",
    " ",
    "\n",
    "\u{201c}",
    "\u{200d}",
    "\u{301}",
    "\u{301}\u{301}\u{301}",
    "\u{202e}",
    "gepp",
    "IO",
    "Labs",
    "GeppIO",
];

/// One combining mark more than a text may hold in a row.
const TOO_MANY_MARKS: &str = "\u{301}\u{301}\u{301}\u{301}\u{301}";

/// Why the rules of a plugin's own area refuse a text made of [`PIECES`], if they do.
fn own_area(text: &str) -> Option<&'static str> {
    if text.chars().all(|c| " \n\u{200d}".contains(c)) {
        Some("Empty")
    } else if text.contains('\u{202e}') {
        Some("Character")
    } else if text.replace('\u{200d}', "").contains(TOO_MANY_MARKS) {
        Some("Marks")
    } else {
        None
    }
}

/// Why those of a line of the host's own screens refuse one its own area may hold.
fn line(text: &str, units: usize) -> Option<&'static str> {
    if text.encode_utf16().count() > units {
        Some("TooLong")
    } else if text.contains(['\n', '\u{201c}', '\u{200d}']) {
        Some("Character")
    } else if text.trim_matches(' ') != text {
        Some("Edge")
    } else {
        None
    }
}

/// Why those of a title or a status text do: a line as short as a name, and without the host's
/// names.
fn label(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    let names = lower.contains("geppio") || lower.contains("gepplabs");
    line(text, 40).or(names.then_some("Reserved"))
}

#[test]
fn what_the_host_shows_follows_its_rules_over_generated_texts() {
    let described = r#""title":"chat.title","description":"chat.about""#;
    let text = MANIFESTS[3].replace(r#""title":"chat.title""#, described);
    let manifest = manifest::parse(text.as_bytes()).unwrap();
    let keys = [
        "chat.title",
        "chat.about",
        "chats.title",
        "status.idle",
        "status.title",
    ];
    let mut outcomes: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for seed in 0..6_000u64 {
        let mut rng = Lcg(seed);
        // One generated text among plain ones, in one of the two languages; one in eight is
        // about as long as its place allows.
        let key = keys[rng.below(keys.len())];
        let locale = Locale::ALL[rng.below(2)];
        let limit = if key == "chat.about" { 120 } else { 40 };
        let text: String = if rng.below(8) == 0 {
            "a".repeat(limit - 1 + rng.below(3))
        } else {
            (0..1 + rng.below(9))
                .map(|_| PIECES[rng.below(PIECES.len())])
                .collect()
        };
        let table = |of: Locale| {
            let text = |k: &str| {
                if (k, of) == (key, locale) {
                    &text
                } else {
                    "Chats"
                }
            };
            let texts: BTreeMap<&str, &str> = keys.iter().map(|k| (*k, text(k))).collect();
            json!({ "kind": "geppio-plugin-texts", "version": 1, "texts": texts }).to_string()
        };
        // Why an error refuses a text, which is this one.
        let why = |error: &ApiError| match error {
            ApiError::Texts {
                locale: of,
                path,
                problem,
            } => {
                let at = (*of, path.as_str());
                let expected = (locale, format!("/texts/{key}"));
                assert_eq!(at, (expected.0, &*expected.1), "seed {seed}: {text:?}");
                match problem {
                    ManifestProblem::Text(problem) => problem.name(),
                    other => other.name(),
                }
            }
            other => panic!("seed {seed}: {other:?}"),
        };
        let (en, pt_br) = (table(Locale::En), table(Locale::PtBr));
        let read = Texts::parse(en.as_bytes(), Some(pt_br.as_bytes()));
        let refused = read.as_ref().err().map(why);
        assert_eq!(refused, own_area(&text), "seed {seed}: {text:?}");
        let Ok(texts) = read else {
            let reason = refused.unwrap_or_default();
            *outcomes.entry(("read", reason)).or_default() += 1;
            continue;
        };
        let expected = match key {
            "chat.about" => line(&text, limit),
            _ => label(&text),
        };
        let shown = manifest.shown(&texts);
        let refused = shown.as_ref().err().map(why);
        assert_eq!(refused, expected, "seed {seed}: {text:?}");
        if let Ok(shown) = shown {
            let as_written = shown.values().any(|entry| {
                let texts = [Some(entry.title()), entry.description(), entry.text()];
                texts.into_iter().flatten().any(|t| t.get(locale) == text)
            });
            assert!(as_written, "seed {seed}: {text:?}");
        }
        let reason = refused.unwrap_or("as written");
        *outcomes.entry(("shown", reason)).or_default() += 1;
    }
    let every = [
        ("read", "Character"),
        ("read", "Empty"),
        ("read", "Marks"),
        ("shown", "Character"),
        ("shown", "Edge"),
        ("shown", "Reserved"),
        ("shown", "TooLong"),
        ("shown", "as written"),
    ];
    assert!(outcomes.keys().eq(&every), "{outcomes:?}");
    assert!(outcomes.values().all(|n| *n > 60), "{outcomes:?}");
}

#[test]
fn reading_arbitrary_bytes_never_panics() {
    for seed in 0..2_000u64 {
        let mut rng = Lcg(seed);
        let len = rng.below(200);
        let bytes: Vec<u8> = (0..len).map(|_| (rng.next() & 0xff) as u8).collect();
        let outcome = catch_unwind(|| {
            let _ = manifest::parse(&bytes);
            let _ = Texts::parse(&bytes, Some(&bytes));
            let _ = Tree::parse_file(&bytes, ApiLevel::CURRENT);
            let _ = Channel::new(ApiLevel::CURRENT).receive(&bytes);
            let _ = ToGuest::decode(&bytes);
        });
        assert!(outcome.is_ok(), "seed {seed} panicked");
    }
}
