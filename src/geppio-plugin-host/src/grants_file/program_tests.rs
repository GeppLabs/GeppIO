//! The programs and the folders of the grants file: how each is written, that it reads back to the
//! same bytes, and every wrong field, each of which gives nothing of the whole file.

use geppio_format::FormatError;
use serde_json::{Value, json};

use super::*;
use crate::fixtures::*;
use crate::grant::Ask;

const T0: u64 = 1_765_000_000_000;

fn now() -> Time {
    Time::from_millis(T0)
}

/// GeppIO's own plugin with its mode on: `tool`, a script that its batch file starts, and `other`,
/// waiting for the person since its purpose changed. And a folder, which nothing gives yet.
pub(super) fn sample() -> GrantStore {
    let (holder, manifest) = (official(1), asking(&[program("tool"), program("other")]));
    let mut store = GrantStore::new();
    store.set_advanced(&holder, true, now()).unwrap();
    let batch = r"C:\Tools\tool.cmd";
    let mut script = found_file(Part::Script, r"C:\Tools\lib\tool.js");
    script.signer = None;
    let files = vec![
        found_file(Part::Program, r"C:\Host\host.exe"),
        script,
        found_file(Part::Batch, batch),
    ];
    let tool = Found::new(batch.to_owned(), Shape::Script, files).unwrap();
    for (name, found) in [("tool", tool), ("other", found("other"))] {
        let name = program_name(name);
        let ask = Ask::Program { name, found };
        store.give(&holder, &manifest, ask, now()).unwrap();
    }
    let mut other = program("other");
    other["purpose"] = json!({"en": "Counts lines."});
    store.reconcile(&holder, &asking(&[program("tool"), other]), now());
    let mut value: Value = serde_json::from_str(&encode(&store).unwrap()).unwrap();
    value["folders"] = json!([{
        "holder": value["advanced"][0], "name": "history",
        "purpose": {"en": "Lists conversations.", "pt-BR": "Lista as conversas."},
        "path": r"C:\Users\x\.agents", "identity": "7:12:13", "files": ["*.jsonl"], "depth": 2,
        "given": T0, "used": T0, "waiting": false,
    }]);
    load(&value).unwrap()
}

fn load(value: &Value) -> Result<GrantStore, HostError> {
    decode(value.to_string().as_bytes(), TABLE, now())
}

#[test]
fn programs_and_folders_are_written_in_a_fixed_order_and_read_back() {
    let holder = r#"{"publisher":"official","id":"gepplabs.agents","installation":"01010101010101010101010101010101"}"#;
    let hashes = ["ab", "cd"].map(|byte| byte.repeat(32));
    let file = |part: &str, path: &str, signed: bool| {
        let signer = format!(
            r#","signer":{{"name":"Acme, Inc.","subject":"{}"}}"#,
            hashes[1]
        );
        format!(
            r#"{{"part":"{part}","path":"{path}","identity":"7:11:133000000000000000","size":2048,"changed":"133000000000000001","sha256":"{}"{}}}"#,
            hashes[0],
            if signed { signer.as_str() } else { "" },
        )
    };
    let asked = |name: &str| {
        format!(
            r#"{{"name":"{name}","purpose":{{"en":"Answers you."}},"set":[["TOOL_MODE","quiet"]]}}"#
        )
    };
    let times = format!(r#""given":{T0},"used":{T0},"waiting""#);
    let expected = [
        r#"{"kind":"geppio-plugin-grants","version":2,"#.to_owned(),
        format!(r#""advanced":[{holder}],"capabilities":[],"edges":[],"#),
        format!(
            r#""programs":[{{"holder":{holder},"program":{},"#,
            asked("tool")
        ),
        r#""path":"C:\\Tools\\tool.cmd","shape":"script","files":["#.to_owned(),
        file("program", r"C:\\Host\\host.exe", true) + ",",
        file("script", r"C:\\Tools\\lib\\tool.js", false) + ",",
        file("batch", r"C:\\Tools\\tool.cmd", true),
        format!(
            r#"],{times}:false}},{{"holder":{holder},"program":{},"#,
            asked("other")
        ),
        r#""path":"C:\\Tools\\other.exe","shape":"file","files":["#.to_owned(),
        file("program", r"C:\\Tools\\other.exe", true),
        format!(r#"],{times}:true}}],"folders":[{{"holder":{holder},"name":"history","#),
        r#""purpose":{"en":"Lists conversations.","pt-BR":"Lista as conversas."},"#.to_owned(),
        r#""path":"C:\\Users\\x\\.agents","identity":"7:12:13","files":["*.jsonl"],"#.to_owned(),
        format!(r#""depth":2,{times}:false}}]}}"#),
    ]
    .concat();
    assert_eq!(encode(&sample()).unwrap(), expected);
    let read = decode(expected.as_bytes(), TABLE, now()).unwrap();
    assert_eq!(encode(&read).unwrap(), expected);
    let grant = |subject: &Subject| read.find(&official(1), subject).unwrap();
    let tool = grant(&Subject::Program(program_name("tool")));
    let (program, found) = tool.program().unwrap();
    assert_eq!(
        program.set(),
        [("TOOL_MODE".to_owned(), "quiet".to_owned())]
    );
    assert_eq!((found.shape(), found.files().len()), (Shape::Script, 3));
    assert_eq!(
        (tool.purpose(), tool.source()),
        (program.purpose(), Source::Person)
    );
    let history = Subject::Folder(Name::parse("history").unwrap());
    assert_eq!(
        grant(&history).folder().unwrap().path(),
        r"C:\Users\x\.agents"
    );
}

/// What the file with one change is refused as.
fn refused(change: impl FnOnce(&mut Value)) -> HostError {
    let mut value: Value = serde_json::from_str(&encode(&sample()).unwrap()).unwrap();
    change(&mut value);
    load(&value).map(|_| ()).unwrap_err()
}

fn invalid(pointer: &str, wrong: &Value) -> Invalid {
    let change = |v: &mut Value| *v.pointer_mut(pointer).expect(pointer) = wrong.clone();
    match refused(change) {
        HostError::Invalid(invalid) => invalid,
        other => panic!("{pointer} {wrong}: {other:?}"),
    }
}

/// An entry for who is not of GeppIO's table, whatever it says of itself, takes the file with it.
#[test]
fn only_a_plugin_of_the_table_has_programs_and_folders() {
    let holder = |publisher: &str, id: &str| json!({"publisher": publisher, "id": id, "installation": "0".repeat(32)});
    let key = format!("key:{}", "ab".repeat(32));
    for at in ["/programs/0/holder", "/folders/0/holder"] {
        for (publisher, id, expected) in [
            // Another plugin, by its own name.
            ("local", "acme.agents", Invalid::Publisher),
            (key.as_str(), "acme.agents", Invalid::Publisher),
            // One that only says it is official, or has such an id.
            ("official", "acme.agents", Invalid::Publisher),
            ("official", "gepplabs.other", Invalid::Publisher),
            ("local", OWN, Invalid::PluginId),
            (key.as_str(), OWN, Invalid::PluginId),
            ("Official", OWN, Invalid::Publisher),
        ] {
            let wrong = holder(publisher, id);
            assert_eq!(invalid(at, &wrong), expected, "{at}: {publisher} {id}");
        }
    }
    // Neither as a holder of what every plugin may have.
    let wrong = holder("official", "gepplabs.other");
    assert_eq!(invalid("/advanced/0", &wrong), Invalid::Publisher);
    // GeppIO's own table is what counts, and it has none yet.
    let whole = encode(&sample()).unwrap();
    let shipped = decode(whole.as_bytes(), Pinned::GEPPIO, now()).map(|_| ());
    assert_eq!(shipped, Err(HostError::Invalid(Invalid::Publisher)));
}

#[test]
fn a_wrong_field_of_a_program_gives_nothing() {
    let (program, found) = (Invalid::Program, Invalid::Found);
    for (field, wrong, expected) in [
        ("program", json!({}), &program),
        ("program/name", json!("tool.exe"), &program),
        ("program/purpose/en", json!(""), &program),
        ("program/set/0/0", json!("1A"), &program),
        ("program/set/0/1", json!("a\nb"), &program),
        ("program/set", json!(null), &program),
        ("path", json!("tool.cmd"), &found),
        ("path", json!(r"C:\Tools\other.cmd"), &found),
        ("shape", json!("Script"), &found),
        ("shape", json!("starter"), &found),
        ("files", json!([]), &found),
        ("files/0/part", json!("script"), &found),
        ("files/0/part", json!("library"), &found),
        ("files/1/path", json!(r"\\server\tool.js"), &found),
        ("files/1/identity", json!("7:11"), &found),
        ("files/1/size", json!((1u64 << 30) + 1), &found),
        ("files/1/changed", json!("012"), &found),
        ("files/1/changed", json!("18446744073709551616"), &found),
        ("files/1/sha256", json!("AB".repeat(32)), &found),
        ("files/0/signer/name", json!(""), &found),
        ("files/0/signer/subject", json!("cd"), &found),
        ("used", json!(1u64 << 53), &Invalid::Time),
        ("given", json!(1u64 << 53), &Invalid::Time),
    ] {
        let at = format!("/programs/0/{field}");
        assert_eq!(&invalid(&at, &wrong), expected, "{field}: {wrong}");
    }
}

/// The list of refused variables grows. An entry with one of them stands for nothing, and is
/// written no more; the person is asked about that program again, and loses no other permission.
#[test]
fn a_variable_refused_later_takes_only_its_own_program() {
    assert_eq!(sample().revision(), 0);
    let whole: Value = serde_json::from_str(&encode(&sample()).unwrap()).unwrap();
    for program in [
        json!({"set": [["PATH", "1"]]}),
        json!({"set": [["Node_Options", "1"]]}),
        json!({"unset": ["PATH"]}),
    ] {
        let mut value = whole.clone();
        let asked = value["programs"][0]["program"].as_object_mut().unwrap();
        asked.remove("set");
        asked.extend(program.as_object().unwrap().clone());
        let store = load(&value).unwrap();
        let left: Vec<_> = store
            .grants()
            .map(|grant| grant.subject().clone())
            .collect();
        let history = Subject::Folder(Name::parse("history").unwrap());
        assert_eq!(left, [Subject::Program(program_name("other")), history]);
        assert_ne!(store.revision(), 0, "the file is to be written without it");
        // What was found still has to be right.
        value["programs"][0]["shape"] = json!("starter");
        let wrong = load(&value).map(|_| ());
        assert_eq!(wrong, Err(HostError::Invalid(Invalid::Found)));
    }
}

/// A path has the name of the account, and the error of a file goes into logs.
#[test]
fn an_unreadable_file_is_not_quoted() {
    let error = |change: fn(&mut Value)| refused(change);
    for error in [
        error(|v| v["programs"][0]["size"] = json!("somebody")),
        error(|v| v["programs"][0]["files"][0]["somebody"] = json!(1)),
        error(|v| v["programs"][0]["used"] = json!("somebody")),
        decode(b"\xffsomebody", TABLE, now()).unwrap_err(),
    ] {
        assert!(malformed(&error), "{error:?}");
        assert!(!format!("{error:?}").contains("somebody"), "{error:?}");
    }
}

#[test]
fn a_wrong_field_of_a_folder_gives_nothing() {
    let found = Invalid::Found;
    for (field, wrong, expected) in [
        ("name", json!("History"), &found),
        (
            "purpose/en",
            json!("Lists\nconversations."),
            &Invalid::Purpose,
        ),
        ("path", json!(r"C:\"), &found),
        ("identity", json!("7:12:x"), &found),
        ("files", json!([]), &found),
        ("files/0", json!(r"..\*"), &found),
        ("depth", json!(9), &found),
        ("used", json!(1u64 << 53), &Invalid::Time),
    ] {
        let at = format!("/folders/0/{field}");
        assert_eq!(&invalid(&at, &wrong), expected, "{field}: {wrong}");
    }
}

/// Neither says who gave it, since only the person does, and neither has another field.
#[test]
fn an_entry_has_its_own_fields_and_no_other() {
    for (list, fields) in [
        (
            "programs",
            &[
                "holder", "program", "path", "shape", "files", "given", "used", "waiting",
            ][..],
        ),
        (
            "folders",
            &[
                "holder", "name", "purpose", "path", "identity", "files", "depth", "given", "used",
                "waiting",
            ][..],
        ),
    ] {
        for source in ["person", "assembly"] {
            let error = refused(|v| v[list][0]["source"] = json!(source));
            assert!(malformed(&error), "{list}: {source}");
        }
        for field in fields {
            let error = refused(|v| {
                v[list][0].as_object_mut().unwrap().remove(*field).unwrap();
            });
            assert!(malformed(&error), "{list} without {field}");
        }
        let error = refused(|v| {
            v.as_object_mut().unwrap().remove(list).unwrap();
        });
        assert!(malformed(&error), "without {list}");
    }
    for field in ["part", "path", "identity", "size", "changed", "sha256"] {
        let error = refused(|v| {
            let file = v["programs"][0]["files"][0].as_object_mut().unwrap();
            file.remove(field).unwrap();
        });
        assert!(malformed(&error), "a file without {field}");
    }
    let null = refused(|v| v["programs"][0]["files"][0]["signer"] = Value::Null);
    assert!(malformed(&null), "a signer is there or is not");
    let number = refused(|v| v["programs"][0]["files"][0]["changed"] = json!(12));
    assert!(malformed(&number), "a time of a file is a text");
}

fn malformed(error: &HostError) -> bool {
    matches!(error, HostError::Format(FormatError::Malformed(_)))
}

#[test]
fn a_program_and_a_folder_are_there_once_with_the_mode_on_and_within_their_places() {
    let as_invalid = |change: &dyn Fn(&mut Value)| match refused(|v| change(v)) {
        HostError::Invalid(invalid) => invalid,
        other => panic!("{other:?}"),
    };
    for (list, room) in [("programs", MAX_PROGRAMS), ("folders", MAX_FOLDERS)] {
        let entries = |count: usize| {
            as_invalid(&|v: &mut Value| v[list] = Value::Array(vec![v[list][0].clone(); count]))
        };
        assert_eq!(entries(2), Invalid::Duplicate, "{list}");
        assert_eq!(entries(room), Invalid::Duplicate, "{list}");
        assert_eq!(entries(room + 1), Invalid::TooMany, "{list}");
        let without_mode = as_invalid(&|v: &mut Value| {
            v["advanced"] = json!([]);
            let other = if list == "programs" {
                "folders"
            } else {
                "programs"
            };
            v[other] = json!([]);
        });
        assert_eq!(without_mode, Invalid::AdvancedOff, "{list}");
    }
}
