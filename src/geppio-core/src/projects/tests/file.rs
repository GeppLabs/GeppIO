//! The file of the list of projects: what it holds, what is read and what is refused.

use serde_json::{Value, json};

use super::codec::{FORMAT, VALUES};
use super::*;
use crate::stored;

/// [`read_with`] inside the list: `0/name` is the first project's name.
fn read_project(pointer: &str, value: Value) -> Result<Index, IndexError> {
    read_with(&format!("/projects/{pointer}"), value)
}

/// The sample's file with the value at `pointer` replaced, read.
fn read_with(pointer: &str, value: Value) -> Result<Index, IndexError> {
    let mut file: Value = serde_json::from_str(&sample().serialize().unwrap()).unwrap();
    *file.pointer_mut(pointer).expect(pointer) = value;
    Index::read(file.to_string().as_bytes())
}

fn malformed() -> IndexError {
    IndexError::Format(FormatError::Malformed(String::new()))
}

#[test]
fn an_index_reads_back_to_the_same_bytes() {
    let notes = r#"{"publisher":"local","id":"acme.notes","installation":"#;
    let one = format!(r#"{notes}"00000000000000000000000000000001"}}"#);
    let two = format!(r#"{notes}"00000000000000000000000000000002"}}"#);
    let expected = [
        r#"{"kind":"geppio-projects","version":2,"projects":["#,
        r#"{"id":"00000000-0000-4000-8000-000000000001","#,
        r#""folders":[{"path":"C:\\work\\app","chain":"7:11:11000/7:6:1000/7:5:1000"}],"#,
        r#""creator":{"app":"geppio-code"},"visibility":"core","trust":"restricted","#,
        r#""created":1766275200000,"opened":1766275200000},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000002","#,
        r#""folders":[{"path":"C:\\work\\agents","chain":"7:12:12000/7:6:1000/7:5:1000"}],"#,
        r#""creator":{"plugin":"#,
        one.as_str(),
        r#"},"visibility":"creator","trust":"restricted","created":1766275200000},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000003","name":"Photos","#,
        r#""folders":[{"path":"D:\\","chain":"7:13:13000"}],"#,
        r#""creator":{"app":"geppio-code"},"visibility":{"plugins":["#,
        one.as_str(),
        ",",
        two.as_str(),
        r#"]},"trust":"trusted","created":1766275200001,"opened":1766275200001}]}"#,
    ]
    .concat();
    let index = sample();
    assert_eq!(index.serialize().unwrap(), expected);
    let read = Index::read(expected.as_bytes()).unwrap();
    assert!(read == index, "every field reads back as it was");
    assert_eq!(read.serialize().unwrap(), expected);
    let empty = r#"{"kind":"geppio-projects","version":2,"projects":[]}"#;
    assert_eq!(Index::default().serialize().unwrap(), empty);
    assert_eq!(Index::read(empty.as_bytes()), Ok(Index::default()));
    let app = format!(r#"{{"app":"{}"}}"#, crate::apps::GEPPIO_CODE.id);
    assert!(expected.contains(&app), "the app by its id in the registry");
}

/// The rules of the common reader, and the fields of the version.
#[test]
fn a_file_of_another_form_is_refused() {
    let text = sample().serialize().unwrap();
    assert!(Index::read(text.as_bytes()).is_ok());
    let format = |error| Err(IndexError::Format(error));
    let kind = json!("geppio-workspace-session");
    assert_eq!(read_with("/kind", kind), format(FormatError::WrongKind));
    for version in [json!(3), json!(0), json!("2"), json!("1"), json!(null)] {
        let read = read_with("/version", version);
        assert_eq!(read, format(FormatError::UnsupportedVersion));
    }
    // One byte past the limit, before anything is read; up to it, spaces are only spaces.
    let mut padded = text.clone().into_bytes();
    padded.resize(FORMAT.max_bytes, b' ');
    assert!(Index::read(&padded).is_ok());
    padded.push(b' ');
    assert_eq!(Index::read(&padded), format(FormatError::TooLarge));
    let twice = text.replacen(r#""version":2"#, r#""version":2,"version":2"#, 1);
    let read = Index::read(twice.as_bytes());
    assert_eq!(read, format(FormatError::DuplicateKey));
    let deep = "[".repeat(200) + &"]".repeat(200);
    let deep = text.replacen(r#""restricted""#, &deep, 1);
    assert_eq!(Index::read(deep.as_bytes()), format(FormatError::TooDeep));
    // Nothing but values: the file, its kind, its version, its list and what the list holds.
    let values = |count: usize| {
        let list = json!(vec![0; count - 4]).to_string();
        let text = Index::default().serialize().unwrap();
        Index::read(text.replacen("[]", &list, 1).as_bytes())
    };
    assert_eq!(values(VALUES + 1), format(FormatError::TooManyValues));
    assert_eq!(values(VALUES), Err(malformed()), "and so it is read");
    for bytes in [&b""[..], b"[]", b"{", b"\xff\xfe", &text.as_bytes()[1..]] {
        assert_eq!(Index::read(bytes), Err(malformed()), "{bytes:?}");
    }
    // Every field is required, and no other is known, at each level.
    for (level, field) in [
        ("", "projects"),
        ("/projects/0", "id"),
        ("/projects/0", "folders"),
        ("/projects/0", "creator"),
        ("/projects/0", "visibility"),
        ("/projects/0", "trust"),
        ("/projects/0", "created"),
        ("/projects/0/folders/0", "path"),
        ("/projects/0/folders/0", "chain"),
        ("/projects/1/creator/plugin", "publisher"),
        ("/projects/1/creator/plugin", "id"),
        ("/projects/1/creator/plugin", "installation"),
        ("/projects/2/visibility/plugins/1", "installation"),
    ] {
        let mut file: Value = serde_json::from_str(&text).unwrap();
        let object = file.pointer_mut(level).and_then(Value::as_object_mut);
        let object = object.expect(level);
        let kept = object.remove(field).expect(field);
        assert_eq!(
            Index::read(file.to_string().as_bytes()),
            Err(malformed()),
            "{level} without {field}"
        );
        let mut file: Value = serde_json::from_str(&text).unwrap();
        let object = file.pointer_mut(level).and_then(Value::as_object_mut);
        object.expect(level).insert("later".to_owned(), kept);
        assert_eq!(
            Index::read(file.to_string().as_bytes()),
            Err(malformed()),
            "{level} with another field"
        );
    }
    // Two fields may be left out: the name the person gave and the last opening.
    for (level, field) in [("/projects/2", "name"), ("/projects/0", "opened")] {
        let mut file: Value = serde_json::from_str(&text).unwrap();
        let object = file.pointer_mut(level).and_then(Value::as_object_mut);
        object.expect(level).remove(field).expect(field);
        let read = Index::read(file.to_string().as_bytes()).unwrap();
        assert!(read != sample(), "{level} without {field}");
        assert_eq!(read.serialize().unwrap().len(), file.to_string().len());
    }
}

/// An installation as the file writes it.
fn stored_plugin(n: usize) -> Value {
    json!({"publisher": "local", "id": "acme.notes", "installation": format!("{n:032x}")})
}

/// Shared by choice with `count` installations.
fn stored_choice(count: usize) -> Value {
    json!({"plugins": (0..count).map(stored_plugin).collect::<Vec<_>>()})
}

#[test]
fn every_reader_refusal_is_typed() {
    let file: Value = serde_json::from_str(&sample().serialize().unwrap()).unwrap();
    let first = &file["projects"][0];
    let place = &first["folders"][0];
    let twice = json!({"plugins": [stored_plugin(1), stored_plugin(1)]});
    let many = json!(vec![first; PROJECTS + 1]);
    assert_eq!(
        read_with("/projects", many),
        Err(IndexError::Invalid(Invalid::TooMany))
    );
    let mut other = stored_plugin(1);
    other["id"] = json!("acme.other");
    let clash = json!({ "plugins": [other] });
    let uppercase_key = json!(format!("key:{}", "0F".repeat(32)));
    // 256 units in 128 characters.
    let wide_name = json!("\u{1f5bc}".repeat(128));
    let path = "0/folders/0/path";
    let chain = "0/folders/0/chain";
    let publisher = "1/creator/plugin/publisher";
    let plugin = "1/creator/plugin/id";
    let installation = "1/creator/plugin/installation";
    for (pointer, value, invalid) in [
        ("0/id", json!("app"), Invalid::Id),
        ("1/id", first["id"].clone(), Invalid::DuplicateId),
        ("2/name", json!(""), Invalid::Name),
        ("2/name", json!("a".repeat(256)), Invalid::Name),
        ("2/name", wide_name, Invalid::Name),
        ("2/name", json!("a\nb"), Invalid::Name),
        ("2/name", json!("a\u{7f}"), Invalid::Name),
        ("0/folders", json!([]), Invalid::Folders),
        ("0/folders", json!([place, place]), Invalid::Folders),
        (path, json!(r"C:\work\app\"), Invalid::Path),
        (path, json!(r"\\server\work\app"), Invalid::Path),
        (path, json!(r"C:\work\app:other"), Invalid::Path),
        (path, json!(r"C:\work"), Invalid::Chain),
        (chain, json!("7:11:11000/7:6:1000"), Invalid::Chain),
        (chain, json!("7:0:0/7:6:1000/7:5:1000"), Invalid::Chain),
        (chain, json!("7:11:11000/7:0:0/7:5:1000"), Invalid::Chain),
        (chain, json!("0:11:11000/0:6:1000/0:5:1000"), Invalid::Chain),
        (chain, json!("7:11:11000/7:6:1000/8:5:1000"), Invalid::Chain),
        (chain, json!(r"C:\work\app"), Invalid::Chain),
        (
            chain,
            json!("7:12:12000/7:9:1/7:5:1000"),
            Invalid::DuplicateFolder,
        ),
        (publisher, json!("official"), Invalid::Installation),
        (publisher, json!("key:0f"), Invalid::Installation),
        (publisher, uppercase_key, Invalid::Installation),
        (
            publisher,
            json!(format!("key:{}", "0g".repeat(32))),
            Invalid::Installation,
        ),
        (plugin, json!("ab"), Invalid::Installation),
        (plugin, json!("Acme.notes"), Invalid::Installation),
        (plugin, json!("acme_notes"), Invalid::Installation),
        (plugin, json!("a".repeat(65)), Invalid::Installation),
        (installation, json!("01"), Invalid::Installation),
        (installation, json!("0A".repeat(16)), Invalid::Installation),
        (installation, json!("0g".repeat(16)), Invalid::Installation),
        ("0/visibility", clash, Invalid::DuplicateInstallation),
        (
            "2/visibility/plugins/1/publisher",
            json!("someone"),
            Invalid::Installation,
        ),
        ("0/visibility", json!("creator"), Invalid::Visibility),
        ("0/visibility", stored_choice(0), Invalid::Chosen),
        ("0/visibility", stored_choice(17), Invalid::Chosen),
        ("0/visibility", twice, Invalid::Chosen),
        ("0/created", json!(LATEST_MS + 1), Invalid::Created),
        ("0/opened", json!(LATEST_MS + 1), Invalid::Opened),
    ] {
        let shown = format!("{pointer} {value}");
        assert_eq!(
            read_project(pointer, value),
            Err(IndexError::Invalid(invalid)),
            "{shown}"
        );
    }
}

/// The control of the refusals: the last value each rule takes.
#[test]
fn the_last_value_of_each_rule_is_read() {
    for (pointer, value) in [
        ("2/name", json!("\u{20ac}".repeat(255))),
        ("2/name", json!("\"<a|b>\" /\\")),
        ("1/creator/plugin/installation", json!("f".repeat(32))),
        ("0/visibility", json!("all")),
        ("0/visibility", stored_choice(1)),
        ("0/visibility", stored_choice(16)),
        ("1/visibility", json!("core")),
        ("0/created", json!(LATEST_MS)),
        ("0/opened", json!(LATEST_MS)),
        ("0/opened", json!(0)),
    ] {
        let shown = format!("{pointer} {value}");
        assert!(read_project(pointer, value).is_ok(), "{shown}");
    }
    // The parts of an installation, which another project of the sample names too.
    let key = format!("key:{}", "0f".repeat(32));
    for (publisher, id) in [
        ("local", "a.1"),
        ("local", "acme.my-notes-2"),
        ("local", "a".repeat(64).as_str()),
        (key.as_str(), "a-b"),
        ("official", "gepplabs.agents"),
    ] {
        let read = PluginInstallation::new(publisher, id, &"0".repeat(32));
        assert!(read.is_ok(), "{publisher} {id}");
    }
}

/// Who has a list of the first version keeps it, the trust in it too, and what is written next is
/// of the second.
#[test]
fn a_list_of_the_first_version_is_read_whole_and_written_as_the_second() {
    let second = sample().serialize().unwrap();
    let first = second.replacen(r#""version":2"#, r#""version":1"#, 1);
    assert_ne!(first, second);
    let read = Index::read(first.as_bytes()).unwrap();
    assert!(read == sample());
    assert_eq!(read.projects()[2].recorded_trust(), Trust::Trusted);
    assert_eq!(read.serialize().unwrap(), second);
    // Its rules are the same: a wrong field gives nothing of it.
    let wrong = first.replacen(r#""trust":"trusted""#, r#""trust":"Trusted""#, 1);
    assert_eq!(Index::read(wrong.as_bytes()), Err(malformed()));
}

/// GeppIO's own plugins came with the second version, as who created a project and as whom one is
/// shared with, and only under their own ids.
#[test]
fn an_official_plugin_is_named_from_the_second_version_on() {
    let own = json!({
        "publisher": "official", "id": "gepplabs.agents",
        "installation": format!("{:032x}", 9),
    });
    let mut other = own.clone();
    other["id"] = json!("acme.notes");
    let refused = Err(IndexError::Invalid(Invalid::Installation));
    for (pointer, holding) in [
        ("/projects/1/creator", "plugin"),
        ("/projects/0/visibility", "plugins"),
    ] {
        let value = |one: &Value| match holding {
            "plugin" => json!({ "plugin": one }),
            _ => json!({ "plugins": [one] }),
        };
        let read = read_with(pointer, value(&own)).unwrap();
        let second = read.serialize().unwrap();
        assert!(second.contains(r#""publisher":"official""#), "{pointer}");
        let first = second.replacen(r#""version":2"#, r#""version":1"#, 1);
        assert_eq!(Index::read(first.as_bytes()), refused, "{pointer}");
        assert_eq!(read_with(pointer, value(&other)), refused, "{pointer}");
    }
}

#[test]
fn a_value_in_another_form_is_malformed() {
    let place = json!([r"C:\work\app", "7:11:11000/7:6:1000/7:5:1000"]);
    let both = json!({"app": "geppio-code", "plugin": stored_plugin(1)});
    for (pointer, value) in [
        ("0/creator", json!("geppio-code")),
        ("0/creator", json!({"app": "workbench"})),
        ("0/creator", both),
        ("0/visibility", json!("everyone")),
        ("0/visibility", json!({"core": null})),
        ("0/visibility", json!(["core"])),
        ("0/trust", json!(true)),
        ("0/trust", json!("Trusted")),
        ("0/created", json!(1.5)),
        ("0/created", json!(-1)),
        ("0/opened", json!(null)),
        ("0/opened", json!("1")),
        ("2/name", json!(null)),
        ("0/folders/0", place),
    ] {
        let shown = format!("{pointer} {value}");
        assert_eq!(read_project(pointer, value), Err(malformed()), "{shown}");
    }
}

/// A path that reached an error or a `Debug` form could end in a crash report.
#[test]
fn no_error_and_no_debug_form_holds_a_path() {
    const PLACE: &str = "somewhere-private";
    #[derive(Debug, serde::Serialize, serde::Deserialize)]
    struct Counts {
        kind: String,
        version: u32,
        projects: Vec<u32>,
    }
    let text = format!(r#"{{"kind":"geppio-projects","version":2,"projects":["{PLACE}"]}}"#);
    // The common reader's description does quote the file.
    match stored::read::<Counts>(&text, &FORMAT) {
        Err(FormatError::Malformed(description)) => assert!(description.contains(PLACE)),
        other => panic!("{other:?}"),
    }
    let mut errors = vec![Index::read(text.as_bytes()).unwrap_err()];
    for (pointer, value) in [
        ("0/folders", json!(format!(r"C:\{PLACE}"))),
        ("0/folders/0", json!({ PLACE: 1 })),
        ("0/trust", json!(PLACE)),
        ("0/folders/0/path", json!(format!(r"C:\{PLACE}\"))),
        ("0/folders/0/chain", json!(PLACE)),
        ("0/id", json!(PLACE)),
    ] {
        errors.push(read_project(pointer, value).unwrap_err());
    }
    for error in &errors {
        assert!(!format!("{error:?}").contains(PLACE), "{error:?}");
    }
    let mut index = Index::default();
    let private = folder(&format!(r"C:\{PLACE}"), 11);
    enter(&mut index, private.clone(), 1);
    let renamed = open(&mut index, folder(&format!(r"C:\{PLACE}-2"), 11), 2);
    assert!(renamed.previous.is_some());
    index.projects[0].given_name = named(PLACE);
    let entry = &index.projects()[0];
    let (name, folder) = (&entry.given_name, entry.folder());
    let shown = format!("{index:?} {entry:?} {name:?} {folder:?} {renamed:?} {private:?}");
    assert!(shown.contains(id(1).as_str()), "the id says nothing of it");
    assert!(
        !shown.contains(PLACE) && !shown.contains("11000"),
        "{shown}"
    );
}

/// The bytes of the largest file, computed apart from this code as the recorded results are.
const LARGEST_BYTES: usize = 2_952_499;

/// The values of a document as the common reader counts them: each scalar, array and object.
fn values(value: &Value) -> usize {
    match value {
        Value::Array(items) => 1 + items.iter().map(values).sum::<usize>(),
        Value::Object(members) => 1 + members.values().map(values).sum::<usize>(),
        _ => 1,
    }
}

/// The largest file the list can be: every project at every bound, its path and its name of
/// characters three bytes long, a separator (two bytes in JSON) at each of 64 levels, each one a
/// plugin's as a file may have them.
#[test]
fn the_largest_index_fits_its_limit() {
    let long = "\u{20ac}";
    let installation = |n: usize| {
        let publisher = format!("key:{}", "0f".repeat(32));
        PluginInstallation::new(&publisher, &"a".repeat(64), &format!("{n:032x}")).unwrap()
    };
    // 63 names in what the drive's 3 units and the 62 separators between them leave.
    let units_of = geppio_fs::name::units;
    let units = PATH_UNITS - 3 - (CHAIN - 2);
    let (each, rest) = (units / (CHAIN - 1), units % (CHAIN - 1));
    let names: Vec<String> = (0..CHAIN - 1)
        .map(|at| long.repeat(each + usize::from(at < rest)))
        .collect();
    let path = format!(r"C:\{}", names.join(r"\"));
    assert_eq!(units_of(&path), PATH_UNITS);
    let mut index = Index::default();
    for n in 0..PROJECTS as u64 {
        let own = format!("{}:{}:{}", u64::MAX, u64::MAX - 1 - n, u64::MAX);
        let chain = vec![own; CHAIN].join("/");
        let added = open_at(&mut index, seen(&path, &chain), n, LATEST_MS);
        assert!(added.added, "{n}");
        // A plugin's, it does not leave for the next one, which is at the same path.
        index.projects[n as usize].creator = Creator::Plugin(installation(0));
    }
    let shared = Chosen::new((0..CHOSEN).map(installation).collect()).unwrap();
    for project in &mut index.projects {
        project.given_name = named(&long.repeat(NAME_UNITS));
        project.visibility = Visibility::Chosen(shared.clone());
    }
    let written = index.serialize().unwrap();
    assert_eq!(written.len(), LARGEST_BYTES);
    assert_eq!(values(&serde_json::from_str(&written).unwrap()), 20_740);
    const { assert!(LARGEST_BYTES <= FORMAT.max_bytes && 20_740 <= VALUES) };
    assert!(Index::read(written.as_bytes()).is_ok_and(|read| read == index));
}
