use alloc::format;
use alloc::string::ToString;

use serde_json::json;

use super::*;
use crate::error::TextProblem;
use crate::scope::{Scope, ScopeKind, ScopeView};

fn read(value: Value) -> Result<Scope, (String, ManifestProblem)> {
    let value = Plain::from_host_value(json!({ "programs": value })).unwrap();
    Scope::parse(ScopeKind::Programs, &value).map_err(|error| match error {
        ApiError::Manifest { path, problem } => {
            let path = path.as_str().strip_prefix("/programs").unwrap();
            (path.to_owned(), problem)
        }
        other => panic!("{other:?}"),
    })
}

/// One program with `field` set to `value`.
fn with(field: &str, value: Value) -> Value {
    let mut one = json!({"name": "tool", "purpose": {"en": "Answers you."}});
    one[field] = value;
    json!([one])
}

fn problem_of(value: Value) -> (String, ManifestProblem) {
    read(value).expect_err("a scope that should be refused")
}

#[test]
fn a_program_is_read_and_written_back() {
    let whole = json!([
        {
            "name": "tool-2",
            "purpose": {"en": "Answers you.", "pt-BR": "Responde a voc\u{ea}."},
            "set": [["NO_COLOR", "1"], ["Tool_Mode", "a=b c"]],
            "unset": ["TOOL_KEY"],
        },
        {"name": "other_tool", "purpose": {"en": "Counts lines."}},
    ]);
    let scope = read(whole.clone()).unwrap();
    assert_eq!(scope.kind(), ScopeKind::Programs);
    assert_eq!(scope.to_json(), json!({ "programs": whole }));
    let ScopeView::Programs(programs) = scope.view() else {
        panic!("{scope:?}");
    };
    let first = &programs[0];
    assert_eq!(first.name().as_str(), "tool-2");
    assert_eq!(first.purpose().en(), "Answers you.");
    assert_eq!(first.set()[1], ("Tool_Mode".to_owned(), "a=b c".to_owned()));
    assert_eq!(first.unset(), ["TOOL_KEY"]);
    // One alone, as a grant keeps it, is the same program.
    let alone = Plain::from_host_value(first.to_json()).unwrap();
    assert_eq!(Program::parse(&alone).as_ref(), Ok(first));
    // An empty list is left out.
    let empty = read(with("set", json!([]))).unwrap();
    assert_eq!(empty, read(with("name", json!("tool"))).unwrap());
}

/// No name says a path, an extension, a device or an end that Windows takes away.
#[test]
fn a_name_is_a_name_alone() {
    let longest = "a".repeat(64);
    for name in ["tool", "7z", "a_b-c", longest.as_str()] {
        assert!(ProgramName::parse(name).is_ok(), "{name}");
    }
    let longer = "a".repeat(65);
    for name in [
        "",
        "Tool",
        "tool.exe",
        "tool.cmd",
        "tool.",
        "..",
        "a/b",
        "a\\b",
        "c:tool",
        "con",
        "nul",
        "com1",
        "lpt9",
        "-tool",
        "_tool",
        "tool ",
        "t\u{f6}ol",
        "tool\0",
        longer.as_str(),
    ] {
        let read = ProgramName::parse(name);
        assert_eq!(read, Err(GrammarProblem::Form), "{name:?}");
        let expected = ("/0/name".to_owned(), ManifestProblem::Grammar);
        assert_eq!(problem_of(with("name", json!(name))), expected, "{name:?}");
    }
}

#[test]
fn a_list_has_one_to_eight_programs_each_once() {
    let many = |n: usize| {
        let one = |k| json!({"name": format!("tool{k}"), "purpose": {"en": "Answers you."}});
        Value::Array((0..n).map(one).collect())
    };
    assert!(read(many(1)).is_ok() && read(many(8)).is_ok());
    assert_eq!(problem_of(many(0)), (String::new(), ManifestProblem::Range));
    let too_many = ManifestProblem::TooMany { max: 8 };
    assert_eq!(problem_of(many(9)), (String::new(), too_many));
    let mut twice = many(2);
    twice[1]["name"] = json!("tool0");
    let duplicate = ("/1/name".to_owned(), ManifestProblem::Duplicate);
    assert_eq!(problem_of(twice), duplicate);
    assert_eq!(
        problem_of(json!({"tool": 1})),
        (String::new(), ManifestProblem::Malformed)
    );
}

#[test]
fn a_program_is_exactly_its_record() {
    let text = json!({"en": "Answers you."});
    for wrong in [
        json!("tool"),
        json!({"name": "tool"}),
        json!({"purpose": text}),
        json!({"name": "tool", "purpose": text, "path": "C:\\tool.exe"}),
        json!({"name": "tool", "purpose": text, "set": null}),
        json!({"name": "tool", "purpose": text, "unset": null}),
        json!({"name": "tool", "purpose": text, "set": [["A"]]}),
        json!({"name": "tool", "purpose": text, "set": [["A", "b", "c"]]}),
        json!({"name": "tool", "purpose": text, "set": [["A", 1]]}),
        json!({"name": "tool", "purpose": text, "set": {"A": "b"}}),
        json!({"name": "tool", "purpose": "Answers you."}),
        // A list in the place of an object, which a derived reader would take.
        json!(["tool", text]),
        json!({"name": "tool", "purpose": ["Answers you."]}),
    ] {
        let expected = ("/0".to_owned(), ManifestProblem::Malformed);
        assert_eq!(problem_of(json!([wrong])), expected, "{wrong}");
    }
    let quoted = with("purpose", json!({"en": "\u{201c}Answers\u{201d}"}));
    let character = ManifestProblem::Text(TextProblem::Character);
    let expected = ("/0/purpose/en".to_owned(), character);
    assert_eq!(problem_of(quoted), expected);
}

#[test]
fn a_variable_has_a_plain_name_and_a_value_that_shows_whole() {
    let grammar = ManifestProblem::Grammar;
    let longer = "A".repeat(65);
    for name in ["", "1A", "A B", "A=B", "A-B", "\u{c1}", longer.as_str()] {
        let set = with("set", json!([["OK", "1"], [name, "1"]]));
        assert_eq!(
            problem_of(set),
            ("/0/set/1/0".to_owned(), grammar),
            "{name:?}"
        );
        let unset = with("unset", json!([name]));
        assert_eq!(
            problem_of(unset),
            ("/0/unset/0".to_owned(), grammar),
            "{name:?}"
        );
    }
    assert!(read(with("set", json!([["A", "x".repeat(256)]]))).is_ok());
    let longer = "x".repeat(257);
    for value in [
        "",
        longer.as_str(),
        "a\nb",
        "a\0b",
        "a\u{202e}b",
        "a\u{200b}b",
        // Its end would not be seen, or nothing of it, or it would cover what is beside it.
        "a ",
        "  ",
        "a\u{301}\u{301}\u{301}\u{301}\u{301}",
    ] {
        let set = with("set", json!([["A", value]]));
        assert_eq!(
            problem_of(set),
            ("/0/set/0/1".to_owned(), grammar),
            "{value:?}"
        );
    }
}

/// Windows has one variable for `A` and `a`: which of two it would be, nobody could say.
#[test]
fn no_variable_is_there_twice_in_any_letter_case() {
    let one = |set: Value, unset: Value| {
        let text = json!({"en": "Answers you."});
        json!([{"name": "tool", "purpose": text, "set": set, "unset": unset}])
    };
    let duplicate = ManifestProblem::Duplicate;
    for (set, unset, at) in [
        (json!([["A", "1"], ["a", "2"]]), json!([]), "/0/set/1/0"),
        (json!([]), json!(["A", "B", "b"]), "/0/unset/2"),
        (json!([["Ab", "1"]]), json!(["aB"]), "/0/unset/0"),
    ] {
        assert_eq!(problem_of(one(set, unset)), (at.to_owned(), duplicate));
    }
}

#[test]
fn the_lists_of_variables_are_bounded_alone_and_together() {
    let names = |n: usize| (0..n).map(|k| format!("A{k}")).collect::<Vec<_>>();
    let pairs = |n: usize| names(n).into_iter().map(|name| (name, "1"));
    let too_many = ManifestProblem::TooMany { max: 16 };
    assert!(read(with("unset", json!(names(16)))).is_ok());
    let unset = problem_of(with("unset", json!(names(17))));
    assert_eq!(unset, ("/0/unset".to_owned(), too_many));
    assert!(read(with("set", json!(pairs(16).collect::<Vec<_>>()))).is_ok());
    let set = problem_of(with("set", json!(pairs(17).collect::<Vec<_>>())));
    assert_eq!(set, ("/0/set".to_owned(), too_many));
    // `[[["A","…"],…],[]]`: fifteen of 256 fit, and one more fills what is left to the byte.
    let filled = |last: usize| {
        let mut set: Vec<(String, String)> = Vec::new();
        for name in 'A'..='O' {
            set.push((name.to_string(), "x".repeat(256)));
        }
        set.push(("P".to_owned(), "x".repeat(last)));
        with("set", json!(set))
    };
    let last = limits::PROGRAM_VARIABLES_BYTES - (7 + 15 * (8 + 256) + 15 + 8);
    assert!(read(filled(last)).is_ok(), "{last}");
    let refused = problem_of(filled(last + 1));
    assert_eq!(refused, ("/0".to_owned(), ManifestProblem::TooLarge));
}

/// The list a second time, as it was decided: a row that is lost, or added, is noticed here.
#[test]
fn the_refused_variables_are_those_that_were_decided() {
    let decided = [
        "PATH PATHEXT COMSPEC SYSTEMROOT SYSTEMDRIVE WINDIR TEMP TMP TMPDIR PROGRAMDATA",
        "ALLUSERSPROFILE PUBLIC PSMODULEPATH PSEXECUTIONPOLICYPREFERENCE PROGRAMFILES*",
        "PROGRAMW6432 COMMONPROGRAMFILES* COMMONPROGRAMW6432",
        "HOME HOMEDRIVE HOMEPATH HOMESHARE USERPROFILE APPDATA LOCALAPPDATA XDG_*",
        "LD_* DYLD_* GCONV_PATH __COMPAT_LAYER _NT_* DEVPATH COR_* CORECLR_* COMPLUS_* DOTNET_*",
        "NODE_* NPM_* YARN_* COREPACK_* ELECTRON_* BUN_* DENO_* PYTHON* PIP_* UV_* RUBY* GEM_*",
        "BUNDLE_* PERL* JAVA_* _JAVA_OPTIONS JDK_JAVA_OPTIONS CLASSPATH LUA_* PHPRC",
        "PHP_INI_SCAN_DIR CARGO_* RUST*",
        "SHELL ENV BASH* SHELLOPTS IFS PS4 PROMPT_COMMAND ZDOTDIR CDPATH EDITOR VISUAL PAGER",
        "MANPAGER LESSOPEN LESSCLOSE BROWSER GIT_* GCM_* SSH_* MSYS* CYGWIN* WSLENV WSL_*",
        "SSL_* SSLKEYLOGFILE OPENSSL_* *_CA_BUNDLE *_PROXY GEPPIO_*",
    ];
    assert_eq!(REFUSED_VARIABLES.join(" "), decided.join(" "));
}

/// Each refused name and family, in both lists and in any letter case, and what is beside them.
#[test]
fn a_refused_variable_is_reserved_in_both_lists() {
    for refused in REFUSED_VARIABLES {
        let name = refused.replace('*', "X");
        for name in [name.to_ascii_lowercase(), name] {
            assert!(refused_variable(&name), "{name}");
            let set = with("set", json!([[name, "1"]]));
            let reserved = ManifestProblem::Reserved;
            assert_eq!(
                problem_of(set),
                ("/0/set/0/0".to_owned(), reserved),
                "{name}"
            );
            let unset = with("unset", json!([name]));
            assert_eq!(
                problem_of(unset),
                ("/0/unset/0".to_owned(), reserved),
                "{name}"
            );
        }
    }
    for refused in [
        "Path",
        "node_options",
        "https_proxy",
        "Git_Dir",
        "HOME",
        "GEPPIO_LOG",
        "PROGRAMFILES",
        "SSL_CERT_FILE",
        "REQUESTS_CA_BUNDLE",
        "RUSTFLAGS",
    ] {
        assert!(refused_variable(refused), "{refused}");
    }
    for free in [
        "NO_COLOR",
        "TOOL_PATH",
        "MY_HOME",
        "LANG",
        "ENVIRONMENT",
        "PROXY",
        "TOOL_NODE",
    ] {
        assert!(!refused_variable(free), "{free}");
    }
}

/// A scope reaches no further than another only when each program is that one's, whole.
#[test]
fn a_program_with_anything_else_is_another_question() {
    let one = json!({"name": "tool", "purpose": {"en": "Answers you."}, "set": [["A", "1"]]});
    let other = json!({"name": "other", "purpose": {"en": "Counts lines."}});
    let both = read(json!([one, other])).unwrap();
    let alone = read(json!([one])).unwrap();
    assert!(alone.within(&both) && both.within(&both) && !both.within(&alone));
    for (field, value) in [
        ("name", json!("tool2")),
        ("purpose", json!({"en": "Answers everybody."})),
        ("set", json!([["A", "2"]])),
        ("set", json!([])),
        ("unset", json!(["B"])),
    ] {
        let mut changed = one.clone();
        changed[field] = value;
        let changed = read(json!([changed])).unwrap();
        assert!(!changed.within(&both) && !alone.within(&changed), "{field}");
    }
    let budget = Plain::from_host_value(json!({"memoryMiB": 64})).unwrap();
    let budget = Scope::parse(ScopeKind::Memory, &budget).unwrap();
    assert!(!alone.within(&budget) && !budget.within(&alone));
    assert_eq!(ProgramName::parse("tool").unwrap().to_string(), "tool");
}
