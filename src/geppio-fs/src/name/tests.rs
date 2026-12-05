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
}

#[test]
fn names_fold_for_comparison() {
    let a = FileName::new("Preferências.JSON").unwrap();
    assert_eq!(a.folded(), "preferências.json");
    assert_eq!(a.to_string(), "Preferências.JSON");
}
