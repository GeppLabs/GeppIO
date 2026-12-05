use super::*;

#[test]
fn plain_names_are_accepted_as_written() {
    for name in [
        "a",
        "README.md",
        "café 😀.ts",
        ".geppio",
        ".preferences.json.0123abcd.tmp",
        "conin",
        "com10.txt",
        "lpt.txt",
        "a.b.c",
        " leading space",
        "x~a",
    ] {
        let parsed = FileName::new(name);
        assert_eq!(parsed.as_ref().map(FileName::as_str), Ok(name), "{name}");
    }
    let long = "a".repeat(MAX_UNITS);
    assert!(FileName::new(&long).is_ok());
    // UTF-16 units, not bytes or characters: 127 astral characters are 254 units.
    let astral = "😀".repeat(127);
    assert!(FileName::new(&astral).is_ok());
    assert_eq!(
        FileName::new(&format!("{astral}ab")),
        Err(NameError::TooLong)
    );
}

#[test]
fn each_refusal_has_its_reason() {
    let cases: [(&str, NameError); 27] = [
        ("", NameError::Empty),
        ("a\0b", NameError::Control),
        ("a\nb", NameError::Control),
        ("a\u{7f}", NameError::Control),
        ("a/b", NameError::Reserved),
        (r"a\b", NameError::Reserved),
        ("a:stream", NameError::Reserved),
        ("a<b", NameError::Reserved),
        ("a>b", NameError::Reserved),
        ("a\"b", NameError::Reserved),
        ("a|b", NameError::Reserved),
        ("a?b", NameError::Reserved),
        ("a*b", NameError::Reserved),
        (".", NameError::Dots),
        ("..", NameError::Dots),
        ("..x", NameError::Dots),
        ("trailing.", NameError::Trailing),
        ("trailing ", NameError::Trailing),
        ("CON", NameError::Device),
        ("nul.txt", NameError::Device),
        ("Aux.tar.gz", NameError::Device),
        ("con .txt", NameError::Device),
        ("CONOUT$", NameError::Device),
        ("com0", NameError::Device),
        ("LPT9.log", NameError::Device),
        ("com¹.txt", NameError::Device),
        ("FILE~1.TXT", NameError::ShortAlias),
    ];
    for (name, reason) in cases {
        assert_eq!(check(name), Err(reason), "{name:?}");
        assert!(FileName::new(name).is_err(), "{name:?}");
    }
    assert_eq!(
        FileName::new(&"a".repeat(MAX_UNITS + 1)),
        Err(NameError::TooLong)
    );
}

#[test]
fn device_names_are_the_part_before_the_first_dot() {
    for name in [
        "con",
        "CON",
        "con.txt",
        "con  .txt",
        "prn",
        "aux",
        "nul",
        "conin$",
        "CONIN$.log",
        "com1",
        "COM9.x",
        "lpt0",
        "lpt³",
    ] {
        assert!(device(name), "{name}");
    }
    for name in [
        "console", "con1", "comx", "com10", "lpt", "x.con", "nul-1", "conin", "com¹0",
    ] {
        assert!(!device(name), "{name}");
    }
}

#[test]
fn system_components_may_be_short_aliases_or_start_with_two_dots() {
    assert_eq!(component("RUNNER~1"), Ok(()));
    assert_eq!(component("..cache"), Ok(()));
    assert_eq!(component(".."), Err(NameError::Dots));
    assert_eq!(component("."), Err(NameError::Dots));
    assert_eq!(component("nul"), Err(NameError::Device));
    assert_eq!(component("a:b"), Err(NameError::Reserved));
    assert_eq!(component("a."), Err(NameError::Trailing));
    assert_eq!(component("a\u{1}b"), Err(NameError::Control));
    // An existing folder keeps the shown rule's device names: these are ordinary names.
    for name in ["com0", "LPT0", "conin$", "con .txt", "conın$"] {
        assert_eq!(component(name), Ok(()), "{name}");
    }
    assert_eq!(component("COM1"), Err(NameError::Device));
}

#[test]
fn names_fold_for_comparison() {
    let a = FileName::new("Preferências.JSON").unwrap();
    assert_eq!(a.folded(), "preferências.json");
    assert_eq!(a.to_string(), "Preferências.JSON");
}

#[test]
fn device_names_are_refused_in_any_letter_case() {
    // A dotless i uppercases to `I`: `conın$` is the console's name in another case.
    assert!(device("conın$") && device("CONıN$.log"));
    assert_eq!(check("conın$"), Err(NameError::Device));
}

#[test]
fn shown_names_keep_the_narrower_device_rule() {
    for name in [
        "conin$",
        "CONOUT$.log",
        "con .txt",
        "COM1 .txt",
        "com0",
        "LPT0.txt",
        "conın$",
        "café 😀.ts",
        ".GiT",
    ] {
        assert_eq!(shown(name), Ok(()), "{name}");
    }
    for name in [
        "",
        ".",
        "..",
        "..x",
        "a/b",
        r"a\b",
        "a:stream",
        "NUL.txt",
        "COM1",
        "LPT¹",
        "trailing.",
        "trailing ",
        "FILE~1",
        "a\n",
    ] {
        assert!(shown(name).is_err(), "{name:?}");
    }
    assert!(shown(&"a".repeat(MAX_UNITS + 1)).is_err());
}

#[test]
fn recorded_names_add_the_console_names_and_spaces_but_not_zero() {
    for name in ["con .txt", "conin$", "CONIN$.log", "COM1  .txt", "lpt² .md"] {
        assert_eq!(recorded(name), Err(NameError::Device), "{name}");
    }
    assert_eq!(recorded(".GiT"), Err(NameError::VersionControl));
    for name in ["conin", "com0", "LPT0.txt", "conın$", "a.txt"] {
        assert_eq!(recorded(name), Ok(()), "{name}");
    }
    assert!(recorded("NUL.txt").is_err() && recorded("FILE~1").is_err());
}

#[test]
fn created_names_are_file_names_that_are_not_git() {
    assert_eq!(created("a.txt").map(|n| n.to_string()), Ok("a.txt".into()));
    assert_eq!(created(".Git"), Err(NameError::VersionControl));
    for name in ["com0", "LPT0.txt", "conin$", "con .txt", "conın$"] {
        assert_eq!(created(name), Err(NameError::Device), "{name}");
    }
    assert!(is_git(".GIT") && !is_git(".github") && !is_git("git"));
    // A dotless ı uppercases to I: a different name that exists stays shown, and is refused
    // only as a new name.
    assert!(!is_git(".gıt") && !is_git(".GıT"));
    assert_eq!(shown(".gıt"), Ok(()));
    assert_eq!(created(".gıt"), Err(NameError::VersionControl));
    assert_eq!(created(".GıT"), Err(NameError::VersionControl));
}

#[test]
fn listed_names_decode_utf16_and_count_units() {
    assert_eq!(ListedName::from_utf16(&[0xD800]), ListedName::Invalid);
    assert_eq!(ListedName::Invalid.as_str(), None);
    let name = ListedName::from_utf16(&"café".encode_utf16().collect::<Vec<_>>());
    assert_eq!(name.as_str(), Some("café"));
    assert_eq!(
        ListedName::from_os(std::ffi::OsStr::new("a.txt")),
        ListedName::Text("a.txt".into())
    );
    assert_eq!(units("😀a"), 3);
}
