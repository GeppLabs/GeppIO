use super::*;

#[test]
fn an_api_level_has_one_spelling() {
    assert_eq!(ApiLevel::parse("1.0"), Ok(ApiLevel::new(1, 0)));
    assert_eq!(ApiLevel::parse("999.999"), Ok(ApiLevel::new(999, 999)));
    assert_eq!(
        ApiLevel::parse("1.0").map(|l| l.to_string()),
        Ok("1.0".into())
    );
    for refused in [
        "", "1", "1.", ".0", "1.0.0", "01.0", "1.00", "1000.0", "1.1000", "+1.0", "1.-0", " 1.0",
        "1.0 ", "1,0", "1.0a", "１.0",
    ] {
        assert_eq!(
            ApiLevel::parse(refused),
            Err(GrammarProblem::Form),
            "{refused:?}"
        );
    }
    assert!(ApiLevel::new(1, 2) < ApiLevel::new(1, 10));
    assert!(ApiLevel::new(1, 999) < ApiLevel::new(2, 0));
    assert_eq!(
        ApiLevel::CURRENT,
        ApiLevel::new(crate::API_MAJOR, crate::API_MINOR)
    );
}

#[test]
fn a_word_of_a_later_minor_is_refused_below_it() {
    // A member here is the minor that brought it.
    let parse = |text: &str| match text {
        "old" => Some(0),
        "new" => Some(2),
        _ => None,
    };
    let read = |text: &str, minor: u16, reserved: &[&str]| {
        word(
            text,
            ApiLevel::new(1, minor),
            parse,
            |since| since,
            reserved,
        )
    };
    assert_eq!(read("old", 0, &[]), Ok(0));
    assert_eq!(read("new", 2, &[]), Ok(2));
    assert_eq!(read("new", 1, &[]), Err(WordProblem::NotInApi { since: 2 }));
    // Kept until minor 2 brought it: below that one it still is.
    assert_eq!(read("new", 2, &["new"]), Ok(2));
    assert_eq!(read("new", 1, &["new"]), Err(WordProblem::Reserved));
    assert_eq!(read("kept", 2, &["kept"]), Err(WordProblem::Reserved));
    assert_eq!(read("none", 2, &["kept"]), Err(WordProblem::Unknown));
}

#[test]
fn an_item_is_available_from_its_minor_on() {
    assert!(available(0, ApiLevel::new(1, 0)));
    assert!(!available(1, ApiLevel::new(1, 0)));
    assert!(available(1, ApiLevel::new(1, 1)));
    assert!(available(1, ApiLevel::new(1, 7)));
}

#[test]
fn a_plugin_version_is_three_numbers_without_leading_zeros() {
    let parsed = PluginVersion::parse("1.2.0").unwrap();
    assert_eq!(parsed.components(), (1, 2, 0));
    assert_eq!(parsed.to_string(), "1.2.0");
    let longest = "999999999.999999999.999999999";
    assert_eq!(longest.len(), limits::PLUGIN_VERSION_BYTES);
    assert!(PluginVersion::parse(longest).is_ok());
    for refused in [
        "1.02.0",
        "01.2.0",
        "1.2",
        "1.2.0.0",
        "1.2.0-beta",
        "v1.2.0",
        "1000000000.0.0",
        "1..0",
        "",
        "1.2.x",
        " 1.2.0",
    ] {
        assert_eq!(
            PluginVersion::parse(refused),
            Err(GrammarProblem::Form),
            "{refused:?}"
        );
    }
    // Ordered numerically, component by component.
    let order = [
        "0.0.0", "0.0.9", "0.0.10", "0.1.0", "0.10.0", "1.0.0", "10.0.0",
    ];
    for pair in order.windows(2) {
        let (a, b) = (
            PluginVersion::parse(pair[0]).unwrap(),
            PluginVersion::parse(pair[1]).unwrap(),
        );
        assert!(a < b, "{} < {}", pair[0], pair[1]);
    }
}

#[test]
fn an_endpoint_version_is_one_to_255() {
    assert_eq!(EndpointVersion::new(0), Err(GrammarProblem::Range));
    assert_eq!(EndpointVersion::new(1).map(EndpointVersion::get), Ok(1));
    assert_eq!(EndpointVersion::new(255).map(EndpointVersion::get), Ok(255));
    assert_eq!(EndpointVersion::new(256), Err(GrammarProblem::Range));
    assert_eq!(EndpointVersion::new(u64::MAX), Err(GrammarProblem::Range));
}

#[test]
fn limits_are_written_with_thousands_separators() {
    assert_eq!(grouped(0), "0");
    assert_eq!(grouped(999), "999");
    assert_eq!(grouped(1_000), "1,000");
    assert_eq!(grouped(65_536), "65,536");
    assert_eq!(grouped(86_400_000), "86,400,000");
}
