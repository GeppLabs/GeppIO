//! Limits at their value and one past it, where the recorded results do not already hold the
//! pair: list lengths of a manifest, its nesting, a text table's size, texts and longest text,
//! a view file's size, a call's shortest timeout, the largest protocol id; the limits inside a
//! tree are in `src/view/tests/`. The size of a manifest with every list full. The size of every
//! plugin value as the host encodes it, and what that bounds: the largest host frames, with the
//! largest event of the interface, and the answer to `storage.keys`; what a value weighs, and the
//! most of one for another plugin; the largest requests of the interface. The bundle's size is the
//! host's to check when it reads the bundle (`limits::BUNDLE_BYTES`).
// The whole crate is test code; this lets its helpers unwrap and panic like the tests do.
#![cfg(test)]

use std::time::Instant;

use geppio_format::Plain;
use geppio_plugin_api::endpoint::CallKind;
use geppio_plugin_api::id::{
    Fingerprint, Name, PluginId, PluginRef, Publisher, StorageKey, SurfaceName,
};
use geppio_plugin_api::level::EndpointVersion;
use geppio_plugin_api::protocol::{
    Call, CallId, Channel, Event, Json, RequestId, ToGuest, UiEvent, UiHappened, UiValue,
};
use geppio_plugin_api::view::{Data, NodeKey, Target};
use geppio_plugin_api::{
    ApiError, ApiLevel, Budget, FrameProblem, Locale, ManifestProblem, Received, ReplyError,
    TextKey, TextProblem, Texts, Tree, ViewProblem, limits, manifest,
};
use serde_json::{Value, json};

/// The length of `text`'s value as the host encodes it.
fn encoded(text: &str) -> usize {
    serde_json::from_str::<Plain>(text).unwrap().to_json().len()
}

/// A started channel that issued one call.
fn provider() -> Channel {
    let mut channel = Channel::new(ApiLevel::CURRENT);
    assert_eq!(channel.next_call_id(), CallId::new(1));
    assert!(channel.receive(br#"{"type":"started"}"#).is_ok());
    channel
}

/// Each request that carries a plugin value, with `value` in it.
fn carrying(value: &str) -> [String; 3] {
    let request = |method: &str, params: String| {
        format!(r#"{{"type":"request","id":1,"method":"{method}","params":{params}}}"#)
    };
    [
        request("storage.set", format!(r#"{{"key":"k","value":{value}}}"#)),
        request(
            "endpoints.call",
            format!(
                r#"{{"provider":{{"publisher":"local","id":"acme.notes"}},"kind":"service","name":"n","version":1,"timeoutMs":1,"input":{value}}}"#
            ),
        ),
        request(
            "endpoints.emit",
            format!(r#"{{"name":"e","version":1,"payload":{value}}}"#),
        ),
    ]
}

fn reply(value: &str) -> String {
    format!(r#"{{"type":"reply","id":1,"result":{value}}}"#)
}

/// A number the host writes longer than JSON may: a float in fixed notation gains `.0`, an
/// integer beyond 2^64 becomes a float in exponent notation.
const EXPANDING: [&str; 2] = ["1e15", "18446744073709552000"];

#[test]
fn every_plugin_value_is_sized_as_the_host_encodes_it() {
    let too_large = Err::<(), _>(ReplyError::BudgetExceeded(Budget::MessageSize));
    let refusal = |read: Result<Received, FrameProblem>| match read {
        Ok(Received::Frame(_)) => Ok(()),
        Ok(Received::Refused { error, .. }) => Err(error),
        other => panic!("{other:?}"),
    };
    for number in EXPANDING {
        assert!(encoded(number) > number.len(), "{number}");
        let fill = limits::VALUE_BYTES - encoded(&format!(r#"[{number},""]"#));
        let value = |len: usize| format!(r#"[{number},"{}"]"#, "a".repeat(len));
        assert_eq!(encoded(&value(fill)), limits::VALUE_BYTES);
        // One byte past as the host encodes it, while the plugin wrote fewer than the limit.
        assert_eq!(encoded(&value(fill + 1)), limits::VALUE_BYTES + 1);
        assert!(value(fill + 1).len() < limits::VALUE_BYTES);
        let mut channel = provider();
        assert!(matches!(
            channel.receive(reply(&value(fill)).as_bytes()),
            Ok(Received::Frame(_))
        ));
        assert_eq!(
            channel.receive(reply(&value(fill + 1)).as_bytes()),
            Ok(Received::ReplyTooLarge {
                id: CallId::new(1).unwrap()
            })
        );
        // Not fatal: the instance continues.
        assert!(matches!(
            channel.receive(reply("null").as_bytes()),
            Ok(Received::Frame(_))
        ));
        for (at, past) in carrying(&value(fill))
            .iter()
            .zip(carrying(&value(fill + 1)).iter())
        {
            let read = |frame: &String| Channel::new(ApiLevel::CURRENT).receive(frame.as_bytes());
            assert_eq!(refusal(read(at)), Ok(()), "{number}");
            assert_eq!(refusal(read(past)), too_large, "{number}");
        }
    }
    // Many short numbers: written in about a quarter of the limit, encoded past it.
    let numbers = format!("[{}]", vec!["1e15"; 13_366].join(","));
    assert!(numbers.len() < limits::VALUE_BYTES / 3);
    assert!(encoded(&numbers) > limits::VALUE_BYTES);
    assert_eq!(
        provider().receive(reply(&numbers).as_bytes()),
        Ok(Received::ReplyTooLarge {
            id: CallId::new(1).unwrap()
        })
    );
    for frame in carrying(&numbers) {
        let read = Channel::new(ApiLevel::CURRENT).receive(frame.as_bytes());
        assert_eq!(refusal(read), too_large);
    }
}

/// What a value weighs is its text, so much for each part, and more for each that has memory of its
/// own; once, a key, as a text, and a set of keys; a text that needs two bytes for each of its
/// characters weighs a part more and what the second ones add, and a number with an exponent its
/// time.
#[test]
fn a_value_weighs_its_text_and_its_parts() {
    // The numbers `docs/architecture/plugin-api.md` gives.
    let (part, block) = (limits::PART_WEIGHT, limits::BLOCK_WEIGHT);
    let (exponent, extreme) = (limits::EXPONENT_WEIGHT, limits::EXTREME_WEIGHT);
    assert_eq!((part, block), (24, 88));
    assert_eq!((exponent, extreme), (448, 2_800));
    assert_eq!(limits::VALUE_WEIGHT, 512 * 1_024);
    let weight =
        |text: &str| Json::from_plain(serde_json::from_str(text).unwrap()).map(|v| v.weight());
    for (text, parts, blocks, more) in [
        ("null", 1, 0, 0),
        ("-1.5", 1, 0, part),
        ("[]", 1, 1, 0),
        ("[[],[]]", 3, 3, 0),
        // An empty object has no key and no set of them.
        ("[{},{}]", 3, 3, 0),
        // The outer object with its set and two keys, each as a text; a list, a text, an object.
        (r#"{"a":[true,"b"],"c":{}}"#, 5 + 2, 4 + 3, 0),
        // The second object has the keys of the first; the third one of them, a set of its own.
        (
            r#"[{"a":0,"b":0},{"a":1,"b":1},{"a":2}]"#,
            9 + 2,
            4 + 2 + 2,
            0,
        ),
        // Five characters of one byte in the engine, the second of two in UTF-8.
        ("\"a\u{ff}aaa\"", 1, 1, 0),
        // The same with one past U+00FF: ten bytes there, six in UTF-8.
        ("\"a\u{100}aaa\"", 1, 1, 2 * part + 4),
        // Three bytes in UTF-8 and two there.
        ("\"\u{8a9e}\u{8a9e}\"", 1, 1, 2 * part),
        ("[9007199254740991,-3.0,0.0]", 4, 1, 0),
        ("[-9007199254740992,1e20,1e-6]", 4, 1, 3 * part),
        ("[1e21,-9.5e-7]", 3, 1, 2 * exponent),
        ("[9.9e249,2.2250738585072014e-308]", 3, 1, 2 * exponent),
        ("[-1e250,2.225073858507201e-308,-5e-324]", 4, 1, 3 * extreme),
        // The five that have a short escape take no longer than others; the rest do each time.
        (r#""\b\t\n\f\r\"\\""#, 1, 1, 0),
        (r#""\u0000\u000b\u001b\u001f\u007f""#, 1, 1, 4 * part),
        (r#"[{"\u0001":0},{"\u0001":0}]"#, 5 + 1, 3 + 1 + 1, 2 * part),
    ] {
        let beside = parts * part + blocks * block + more;
        assert_eq!(weight(text), Ok(encoded(text) + beside), "{text}");
    }
    assert_eq!(weight("null"), Ok(Json::null().weight()));
}

/// The largest text there is may go to another plugin, unless thousands of its characters are control
/// characters; and a value of many parts only within its weight, which the plugin's own data does not have.
#[test]
fn a_value_for_another_plugin_is_held_to_its_weight() {
    let fits = |value: &str| {
        let [own, call, event] = carrying(value).map(|frame| {
            let read = Channel::new(ApiLevel::CURRENT).receive(frame.as_bytes());
            match read {
                Ok(Received::Frame(_)) => true,
                Ok(Received::Refused {
                    error: ReplyError::BudgetExceeded(Budget::MessageSize),
                    ..
                }) => false,
                other => panic!("{other:?}"),
            }
        });
        let answer = match provider().receive(reply(value).as_bytes()) {
            Ok(Received::Frame(_)) => true,
            Ok(Received::ReplyTooLarge { .. }) => false,
            other => panic!("{other:?}"),
        };
        assert!(own, "the plugin's own data");
        assert_eq!((call, event), (answer, answer));
        answer
    };
    let wide = format!("\"\u{100}{}\"", "a".repeat(limits::VALUE_BYTES - 4));
    assert_eq!(encoded(&wide), limits::VALUE_BYTES);
    assert!(fits(&wide));
    // Empty lists, and a text that fills what they leave.
    let one = "[],".len() + limits::PART_WEIGHT + limits::BLOCK_WEIGHT;
    let lists = "[],".repeat(limits::VALUE_WEIGHT / one - 2);
    let value = |fill: usize| format!(r#"[{lists}"{}"]"#, "a".repeat(fill));
    let plain: Plain = serde_json::from_str(&value(0)).unwrap();
    let fill = limits::VALUE_WEIGHT - Json::from_plain(plain).unwrap().weight();
    assert!(value(fill + 1).len() < limits::VALUE_BYTES / 10);
    assert!(fits(&value(fill)));
    assert!(!fits(&value(fill + 1)));
}

/// How long a list one answer may give, for what a plugin is likely to list.
#[test]
fn a_list_of_records_fits_up_to_so_many() {
    // The numbers `docs/architecture/plugin-api.md` gives.
    let small = |n: usize| {
        let done = n.is_multiple_of(2);
        format!(r#"{{"id":{n},"name":"n{n}","done":{done}}}"#)
    };
    let tasks = |n: usize| {
        let begins = format!(r#"{{"id":"n{n}","title":"Fix the build","done":false"#);
        begins + r#","at":1765000000000,"by":null}"#
    };
    let notes = |n: usize| {
        let text = "x".repeat(200);
        format!(r#"{{"id":{n},"text":"{text}","from":"ana"}}"#)
    };
    // One character past U+00FF, and the engine holds the whole text in two bytes for each.
    let message = |n: usize, last: char| {
        let text = "x".repeat(399);
        format!(r#"{{"id":{n},"text":"{text}{last}","from":"ana"}}"#)
    };
    let dashes = |n: usize| message(n, '\u{2014}');
    let plain = |n: usize| message(n, '.');
    let path = |n: usize| format!("src/app/module_{n:05}/some_file_of_it_{n:05}.rs");
    let files = |n: usize| {
        let size = 1_000 + n;
        let path = path(n);
        format!(r#"{{"path":"{path}","size":{size},"modified":1765000000000}}"#)
    };
    // The same files as one list for each member would be three of these.
    let paths = |n: usize| format!(r#""{}""#, path(n));
    let number = |_: usize| String::from("7");
    let fraction = |_: usize| String::from("0.5");
    let exponent = |_: usize| String::from("1e-7");
    let shapes: [(&dyn Fn(usize) -> String, usize); 10] = [
        (&small, 1_688),
        (&tasks, 1_072),
        (&notes, 881),
        (&dashes, 421),
        (&plain, 585),
        (&files, 1_431),
        (&paths, 3_276),
        (&number, 20_160),
        (&fraction, 10_080),
        (&exponent, 1_098),
    ];
    for (record, most) in shapes {
        let fits = |count: usize| {
            let list = (0..count).map(record).collect::<Vec<_>>().join(",");
            let read = provider().receive(reply(&format!("[{list}]")).as_bytes());
            match read {
                Ok(Received::Frame(_)) => true,
                Ok(Received::ReplyTooLarge { .. }) => false,
                other => panic!("{other:?}"),
            }
        };
        assert!(fits(most), "{most} of {}", record(0));
        assert!(!fits(most + 1), "{} of {}", most + 1, record(0));
    }
}

/// The host reads a value of as many parts as a plugin is told, in every frame that carries one,
/// however much the frame holds besides. One that holds as many values as a frame may fits in none.
#[test]
fn a_value_of_the_most_parts_is_read_in_every_frame() {
    let numbers = |parts: usize| format!("[{}]", vec!["0"; parts - 1].join(","));
    let [most, too_many] = [limits::VALUE_PARTS, limits::FRAME_VALUES].map(numbers);
    for (at, past) in carrying(&most).iter().zip(&carrying(&too_many)) {
        let read = |frame: &String| Channel::new(ApiLevel::CURRENT).receive(frame.as_bytes());
        assert!(read(at).is_ok());
        assert_eq!(read(past), Err(FrameProblem::TooManyValues));
    }
    assert!(provider().receive(reply(&most).as_bytes()).is_ok());
    assert_eq!(
        provider().receive(reply(&too_many).as_bytes()),
        Err(FrameProblem::TooManyValues)
    );
}

/// The longest names the grammars allow.
fn longest_ref() -> PluginRef {
    let id = format!("{}.{}", "a".repeat(31), "b".repeat(32));
    PluginRef {
        publisher: Publisher::Key(Fingerprint::parse(&"f".repeat(64)).unwrap()),
        id: PluginId::parse(&id).unwrap(),
    }
}

fn longest_name() -> Name {
    Name::parse_endpoint(&format!("{}.{}", "a".repeat(31), "b".repeat(32))).unwrap()
}

#[test]
fn the_largest_host_frames_fit_a_frame() {
    let value = Json::from_host_value(serde_json::Value::String(
        "a".repeat(limits::VALUE_BYTES - 2),
    ))
    .unwrap();
    assert_eq!(value.encoded_len(), limits::VALUE_BYTES);
    let version = EndpointVersion::new(255).unwrap();
    let frames = [
        ToGuest::Call(Call {
            id: CallId::new(limits::ID_MAX).unwrap(),
            kind: CallKind::Service,
            name: longest_name(),
            version,
            caller: longest_ref(),
            input: value.clone(),
        }),
        ToGuest::Event(Event::Endpoint {
            provider: longest_ref(),
            name: longest_name(),
            version,
            payload: value.clone(),
            dropped: limits::DROPPED_MAX,
        }),
        ToGuest::Reply {
            id: RequestId::new(limits::ID_MAX).unwrap(),
            outcome: Ok(value),
        },
    ];
    for frame in frames {
        let bytes = frame.encode();
        assert!(bytes.len() <= limits::FRAME_BYTES, "{}", bytes.len());
        assert_eq!(
            ToGuest::decode(bytes.as_bytes()).map(|f| f.encode()),
            Ok(bytes)
        );
    }
}

/// The largest thing the interface tells a plugin: a text field's whole text, of characters
/// JSON writes in six bytes each, in a row, with the longest names.
#[test]
fn the_largest_interface_event_fits_a_frame() {
    // Characters of two bytes, the longest a key of 128 bytes is in JSON.
    let key = NodeKey::parse(&"\u{e9}".repeat(64)).unwrap();
    let text = "\u{1}".repeat(limits::TEXT_DATA_UNITS);
    let what = UiHappened::Change {
        target: Target::in_row(key.clone(), key.clone(), key),
        value: UiValue::Text(Data::new(&text).unwrap()),
    };
    let event = ToGuest::Event(Event::Ui(UiEvent {
        surface: SurfaceName::parse(&"s".repeat(32)).unwrap(),
        what,
        dropped: limits::DROPPED_MAX,
    }));
    let bytes = event.encode();
    assert!(bytes.len() > 6 * limits::TEXT_DATA_UNITS, "{}", bytes.len());
    // A tenth of a frame: sixteen that wait for one surface are under half a MiB.
    assert!(bytes.len() <= limits::FRAME_BYTES / 10, "{}", bytes.len());
    assert_eq!(ToGuest::decode(bytes.as_bytes()), Ok(event));
    assert_eq!(Data::new(&format!("{text}a")), None);
}

/// A request of the interface is bounded by its frame alone: a tree of a whole frame is read,
/// and values of the longest texts are refused by the frame before they are counted.
#[test]
fn the_largest_interface_requests_are_a_frame() {
    let render = |pad: usize| {
        let node = format!(
            r#"{{"kind":"text","text":{{"data":"{}"}}}}"#,
            "a".repeat(limits::TEXT_DATA_UNITS)
        );
        let nodes = vec![node; 62].join(",");
        format!(
            r#"{{"type":"request","id":1,"method":"ui.render","params":{{"surface":"s","tree":{{"kind":"column","children":[{nodes}]}}}}}}{}"#,
            " ".repeat(pad)
        )
    };
    let pad = limits::FRAME_BYTES - render(0).len();
    // The tree is longer than a value may be: that limit is for what another plugin receives.
    assert!(render(0).len() - 200 > limits::VALUE_BYTES);
    assert_eq!(render(pad).len(), limits::FRAME_BYTES);
    let receive = |text: &str| Channel::new(ApiLevel::CURRENT).receive(text.as_bytes());
    assert!(matches!(receive(&render(pad)), Ok(Received::Frame(_))));
    assert_eq!(receive(&render(pad + 1)), Err(FrameProblem::TooLarge));
    // `escaped` texts of characters JSON writes in six bytes each, then `plain` ones.
    let values = |escaped: usize, plain: usize| {
        let text = |c: &str| serde_json::to_string(&c.repeat(limits::TEXT_DATA_UNITS)).unwrap();
        let texts = [vec![text("\u{1}"); escaped], vec![text("a"); plain]].concat();
        let fields = texts.iter().enumerate();
        let fields: Vec<String> = fields.map(|(i, t)| format!("\"f{i}\":{t}")).collect();
        format!(
            r#"{{"type":"request","id":1,"method":"ui.values","params":{{"source":"s","values":{{{}}}}}}}"#,
            fields.join(",")
        )
    };
    let read = |text: &str| matches!(receive(text), Ok(Received::Frame(_)));
    assert!(read(&values(10, 0)));
    assert_eq!(receive(&values(11, 0)), Err(FrameProblem::TooLarge));
    // Nor are they a value of the plugin's: more than one may be in bytes, and a frame still.
    let most = values(10, 3);
    assert!(most.len() > limits::VALUE_BYTES && most.len() < limits::FRAME_BYTES);
    assert!(read(&most));
    // One text alone may take all of it.
    let one = |units: usize| {
        format!(
            r#"{{"type":"request","id":1,"method":"ui.values","params":{{"source":"s","values":{{"f":"{}"}}}}}}"#,
            "a".repeat(units)
        )
    };
    let room = limits::FRAME_BYTES - one(0).len();
    assert!(room < limits::UI_TEXT_UNITS && read(&one(room)));
    assert_eq!(receive(&one(room + 1)), Err(FrameProblem::TooLarge));
}

#[test]
fn the_answer_to_storage_keys_fits_a_value() {
    // 1,024 keys of 128 bytes; no character of a key is escaped, so each is written as its
    // bytes and two quotes: 2 + 1,024 x 128 + 3 x 1,024 - 1 = 134,145 bytes.
    let keys: Vec<StorageKey> = (0..limits::STORAGE_KEYS)
        .map(|i| {
            let key = if i % 2 == 0 {
                format!("{i:04}{}", "~".repeat(124))
            } else {
                format!("{i:04}{}", "\u{e9}".repeat(62))
            };
            StorageKey::parse(&key).unwrap()
        })
        .collect();
    assert!(keys.iter().all(|key| key.as_str().len() == 128));
    let answer = serde_json::Value::Array(
        keys.iter()
            .map(|key| serde_json::Value::String(key.as_str().into()))
            .collect(),
    );
    let answer = Json::from_host_value(answer).unwrap();
    let sum: usize = keys.iter().map(StorageKey::encoded_len).sum();
    assert_eq!(answer.encoded_len(), 2 + sum + keys.len() - 1);
    assert_eq!(answer.encoded_len(), 134_145);
    assert!(answer.encoded_len() <= limits::VALUE_BYTES);
    // The characters a JSON string escapes are not in a key.
    for refused in ["a\"b", "a\\b", "a\u{1}b", "a\u{7f}b", "a\u{9f}b"] {
        assert!(StorageKey::parse(refused).is_err(), "{refused:?}");
    }
}

fn manifest_with(exposes: &str, consumes: &str) -> String {
    format!(
        r#"{{"kind":"geppio-plugin","version":1,"api":"1.0","id":"acme.hello","name":{{"en":"Hello"}},"pluginVersion":"0.1.0","entry":"main.js","activation":"onDemand","capabilities":[],"exposes":[{exposes}],"consumes":[{consumes}]}}"#
    )
}

fn exposures(n: usize) -> String {
    (0..n)
        .map(|i| {
            format!(r#"{{"kind":"event","name":"e{i}","version":1,"protected":false,"purpose":{{"en":"x"}}}}"#)
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn consumptions(n: usize) -> String {
    (0..n)
        .map(|i| {
            format!(r#"{{"provider":{{"publisher":"local","id":"acme.p{i}"}},"kind":"event","name":"e","version":1,"purpose":{{"en":"x"}}}}"#)
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn problem(text: &str) -> Option<(String, ManifestProblem)> {
    match manifest::parse(text.as_bytes()) {
        Ok(_) => None,
        Err(ApiError::Manifest { path, problem }) => Some((path.as_str().into(), problem)),
        Err(other) => panic!("{other:?}"),
    }
}

#[test]
fn a_manifest_holds_32_exposures_and_32_consumptions() {
    assert_eq!(limits::EXPOSURES, 32);
    assert_eq!(limits::CONSUMPTIONS, 32);
    assert_eq!(problem(&manifest_with(&exposures(32), "")), None);
    assert_eq!(
        problem(&manifest_with(&exposures(33), "")),
        Some(("/exposes".into(), ManifestProblem::TooMany { max: 32 }))
    );
    assert_eq!(problem(&manifest_with("", &consumptions(32))), None);
    assert_eq!(
        problem(&manifest_with("", &consumptions(33))),
        Some(("/consumes".into(), ManifestProblem::TooMany { max: 32 }))
    );
}

/// A manifest of 1.1 with every list full and nothing left out, each name, path, key and ASCII
/// text at its longest.
fn fullest() -> Value {
    let purpose = json!({ "en": "p".repeat(120), "pt-BR": "p".repeat(120) });
    let name = |i: usize| format!("{}.n{i:030}", "a".repeat(32));
    let surface = |kind: &str, i: usize| format!("{kind}{i:031}");
    let file = |letter: &str, ending: &str| letter.repeat(128 - ending.len()) + ending;
    let key = "k".repeat(64);
    let side = *limits::WIDGET_SIDE.end();
    let size = json!({ "width": side, "height": side });
    let provider = format!("{}.{}", "p".repeat(32), "q".repeat(31));
    let provider = json!({ "publisher": format!("key:{}", "f".repeat(64)), "id": provider });
    let bare = |name: &str| json!({ "name": name, "purpose": purpose });
    json!({
        "kind": "geppio-plugin", "version": 1, "api": "1.1", "id": name(0),
        "name": { "en": "n".repeat(40), "pt-BR": "n".repeat(40) },
        "pluginVersion": "999999999.999999999.999999999",
        "entry": file("m", ".js"), "activation": "onDemand",
        "capabilities": [
            bare("background.persistent"),
            { "name": "budget.memory", "scope": { "memoryMiB": 128 }, "purpose": purpose },
            { "name": "budget.time", "scope": { "eventMs": 10_000 }, "purpose": purpose },
            bare("ui.widget"), bare("ui.panel"), bare("status.item"),
        ],
        "exposes": (0..limits::EXPOSURES).map(|i| json!({
            "kind": "command", "name": name(i), "version": 255, "protected": false,
            "purpose": purpose,
        })).collect::<Vec<_>>(),
        "consumes": (0..limits::CONSUMPTIONS).map(|i| json!({
            "provider": provider, "kind": "command", "name": name(i), "version": 255,
            "purpose": purpose,
        })).collect::<Vec<_>>(),
        "texts": { "en": file("e", ".json"), "pt-BR": file("p", ".json") },
        "contributes": {
            "widgets": (0..limits::WIDGETS).map(|i| json!({
                "name": surface("w", i), "title": key, "description": key,
                "category": "organization", "sizes": { "min": size, "default": size },
                "regions": ["main", "sidebar", "bottom"], "view": file("v", ".json"),
            })).collect::<Vec<_>>(),
            "panels": (0..limits::PANELS).map(|i| json!({
                "name": surface("p", i), "title": key, "icon": "chevron-right",
                "place": "activity", "view": file("v", ".json"),
            })).collect::<Vec<_>>(),
            "statusItems": [{
                "name": surface("s", 0), "title": key, "icon": "chevron-right", "text": key,
                "bind": format!("{}.{}", name(0), "f".repeat(32)),
            }],
        },
    })
}

#[test]
fn a_manifest_with_every_list_full_fits_its_size() {
    let text = fullest().to_string();
    let read = manifest::parse(text.as_bytes()).unwrap();
    let contributions = read.contributions();
    assert_eq!(contributions.widgets().len(), limits::WIDGETS);
    assert_eq!(contributions.panels().len(), limits::PANELS);
    assert_eq!(contributions.status_items().len(), limits::STATUS_ITEMS);
    assert_eq!(read.exposures().len(), limits::EXPOSURES);
    assert_eq!(read.consumptions().len(), limits::CONSUMPTIONS);
    // The number `limits::MANIFEST_BYTES` gives as its reason.
    assert_eq!(text.len(), 51_055);
}

/// A text table of `n` texts, each `text`, its keys as long as a key may be.
fn table(n: usize, text: &str) -> String {
    let texts: Vec<String> = (0..n).map(|i| format!(r#""k{i:063}":"{text}""#)).collect();
    format!(
        r#"{{"kind":"geppio-plugin-texts","version":1,"texts":{{{}}}}}"#,
        texts.join(",")
    )
}

fn table_problem(text: &str) -> Option<(String, ManifestProblem)> {
    match Texts::parse(text.as_bytes(), None) {
        Ok(_) => None,
        Err(ApiError::Texts { path, problem, .. }) => Some((path.as_str().into(), problem)),
        Err(other) => panic!("{other:?}"),
    }
}

#[test]
fn a_text_table_holds_1024_texts_and_65536_bytes() {
    assert_eq!(limits::TEXT_ENTRIES, 1_024);
    assert_eq!(limits::TEXT_TABLE_BYTES, 65_536);
    // Short keys, so the number of texts is what ends it.
    let short = |n: usize| table(n, "x").replace(&"0".repeat(50), "");
    let full = short(1_024);
    assert!(full.len() < limits::TEXT_TABLE_BYTES);
    assert_eq!(table_problem(&full), None);
    let max = limits::TEXT_ENTRIES;
    let too_many = Some(("/texts".into(), ManifestProblem::TooMany { max }));
    assert_eq!(table_problem(&short(1_025)), too_many);
    // Their number is the problem before any of them.
    let wrong = |n: usize| short(n).replacen(r#":{"k"#, r#":{"K"#, 1);
    let grammar = Some(("/texts".into(), ManifestProblem::Grammar));
    assert_eq!(table_problem(&wrong(1_024)), grammar);
    assert_eq!(table_problem(&wrong(1_025)), too_many);
    // The longest keys, and the file filled to its size with spaces after it.
    let mut largest = table(800, "0123456789");
    assert!(largest.len() < limits::TEXT_TABLE_BYTES);
    largest.push_str(&" ".repeat(limits::TEXT_TABLE_BYTES - largest.len()));
    assert_eq!(table_problem(&largest), None);
    largest.push(' ');
    assert_eq!(
        table_problem(&largest),
        Some((String::new(), ManifestProblem::TooLarge))
    );
}

#[test]
fn a_text_of_a_table_holds_2000_units() {
    let key = TextKey::parse(&format!("k{}", "0".repeat(63))).unwrap();
    // An astral character is two units and four bytes.
    let units = |n: usize| "\u{1f600}".repeat(n / 2) + &"a".repeat(n % 2);
    let longest = table(1, &units(2_000));
    let texts = Texts::parse(longest.as_bytes(), Some(longest.as_bytes())).unwrap();
    assert_eq!(texts.get(&key, Locale::PtBr).map(str::len), Some(4_000));
    assert_eq!(
        table_problem(&table(1, &units(2_001))),
        Some((
            format!("/texts/{}", key.as_str()),
            ManifestProblem::Text(TextProblem::TooLong)
        ))
    );
}

#[test]
fn a_view_file_holds_262144_bytes() {
    assert_eq!(limits::VIEW_BYTES, 262_144);
    let refusal = |text: &str| match Tree::parse_file(text.as_bytes(), ApiLevel::CURRENT) {
        Ok(_) => None,
        Err(ApiError::View { path, problem }) => Some((path.as_str().to_owned(), problem)),
        Err(other) => panic!("{other:?}"),
    };
    // Longest texts until the bytes run out, long before the nodes do.
    let text = format!(
        r#"{{"kind":"text","text":{{"data":"{}"}}}}"#,
        "a".repeat(limits::TEXT_DATA_UNITS)
    );
    let mut file = format!(
        r#"{{"kind":"geppio-plugin-view","version":1,"view":{{"kind":"column","children":[{}]}}}}"#,
        vec![text; 63].join(",")
    );
    assert!(file.len() < limits::VIEW_BYTES);
    file.push_str(&" ".repeat(limits::VIEW_BYTES - file.len()));
    assert_eq!(refusal(&file), None);
    let too_large = || Some((String::new(), ViewProblem::File(ManifestProblem::TooLarge)));
    assert_eq!(refusal(&format!("{file} ")), too_large());
    // A byte-order mark is skipped, but it counts.
    assert_eq!(refusal(&format!("\u{feff}{file}")), too_large());
}

#[test]
fn a_manifest_nests_64_levels() {
    // The manifest's object is the first level and an unknown field holds the others: the
    // syntax step, before the record, lets 64 levels through (the record then refuses the
    // field) and refuses 65.
    let nested = |levels: usize| {
        let inner = format!("{}{}", "[".repeat(levels - 1), "]".repeat(levels - 1));
        manifest_with("", "").replace("\"entry\"", &format!("\"later\":{inner},\"entry\""))
    };
    assert_eq!(
        problem(&nested(64)),
        Some((String::new(), ManifestProblem::Malformed))
    );
    assert_eq!(
        problem(&nested(65)),
        Some((String::new(), ManifestProblem::TooDeep))
    );
}

#[test]
fn a_call_waits_1_to_5000_ms_and_ids_end_at_2_to_the_53_less_1() {
    let call = |timeout: u64| {
        format!(
            r#"{{"type":"request","id":1,"method":"endpoints.call","params":{{"provider":{{"publisher":"local","id":"acme.notes"}},"kind":"command","name":"n","version":1,"input":null,"timeoutMs":{timeout}}}}}"#
        )
    };
    for (timeout, accepted) in [(0, false), (1, true), (5_000, true), (5_001, false)] {
        let read = Channel::new(ApiLevel::CURRENT).receive(call(timeout).as_bytes());
        assert_eq!(
            matches!(read, Ok(Received::Frame(_))),
            accepted,
            "{timeout}"
        );
    }
    let cancel = |id: u64| format!(r#"{{"type":"cancel","id":{id}}}"#);
    let mut channel = Channel::new(ApiLevel::CURRENT);
    assert_eq!(
        channel.receive(cancel(limits::ID_MAX).as_bytes()),
        Err(FrameProblem::Sequence)
    );
    let mut channel = Channel::new(ApiLevel::CURRENT);
    assert_eq!(
        channel.receive(cancel(limits::ID_MAX + 1).as_bytes()),
        Err(FrameProblem::Shape)
    );
}

/// A text of nothing but control characters is the one that may be too heavy within its bytes: it
/// takes long to write, and 64 of them may be asked of a plugin at once.
#[test]
fn a_text_of_control_characters_has_a_most_of_its_own() {
    // The numbers `docs/architecture/plugin-api.md` gives.
    let fits = |count: usize, letters: usize| {
        let text = format!("\"{}{}\"", "\\u001b".repeat(count), "a".repeat(letters));
        assert!(encoded(&text) <= limits::VALUE_BYTES);
        !matches!(
            provider().receive(reply(&text).as_bytes()),
            Ok(Received::ReplyTooLarge { .. })
        )
    };
    assert!(fits(17_472, 0) && !fits(17_473, 0));
    let rest = |count: usize| limits::VALUE_BYTES - 2 - 6 * count;
    assert!(fits(11_259, rest(11_259)) && !fits(11_260, rest(11_260)));
}

/// How long the host takes to weigh what is heaviest to weigh, and that it takes no longer for a
/// value many times past the most, nor weighs what a plugin keeps for itself.
#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_the_time_to_weigh_a_value() {
    let item = |n: usize| format!(r#"{{"{n:x}":0}}"#);
    for count in [2_000, 22_000] {
        let list = (0..count).map(item).collect::<Vec<_>>().join(",");
        let value = format!("[{list}]");
        let plain: Plain = serde_json::from_str(&value).unwrap();
        let json = Json::from_plain(plain).unwrap();
        let from = Instant::now();
        let weight = json.weight();
        println!(
            "{count} objects, {} bytes: {weight} weighed in {:?}",
            value.len(),
            from.elapsed()
        );
        for (what, frame) in ["kept", "asked", "emitted"].iter().zip(carrying(&value)) {
            let from = Instant::now();
            let read = Channel::new(ApiLevel::CURRENT).receive(frame.as_bytes());
            let took = from.elapsed();
            println!(
                "  {what}: read in {took:?}, refused: {}",
                matches!(read, Ok(Received::Refused { .. }))
            );
        }
    }
}
