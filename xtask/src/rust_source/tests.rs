use super::*;

/// The literals' values without their lines.
fn literals(source: &str) -> Vec<String> {
    literals_at(source)
        .into_iter()
        .map(|(_, value)| value)
        .collect()
}

#[test]
fn literals_are_read_with_their_escapes_resolved() {
    assert_eq!(
        literals(r#"f("a\nb", "c\"d", "\u{e9}t\x41", "x\\y")"#),
        vec!["a\nb", "c\"d", "\u{e9}tA", "x\\y"]
    );
    assert_eq!(literals("f(\"long \\\n    line\")"), vec!["long line"]);
    // `_` may part the digits; an escape that stands for no character stays as written.
    assert_eq!(
        literals(r#"f("\u{2_e}.\u{_}", "\u{zz}\xzz\u")"#),
        vec![r"..\u{_}", r"\u{zz}\xzz\u"]
    );
    assert_eq!(
        literals(r###"g(r"raw\n", r#"a "quoted" b"#)"###),
        vec![r"raw\n", r#"a "quoted" b"#]
    );
    assert_eq!(literals("h(\"ação\")"), vec!["ação"]);
}

#[test]
fn literals_know_the_line_they_start_on() {
    assert_eq!(
        literals_at("f(\"a\");\n// \"no\"\ng(\"b\nc\", r\"d\")\n\nh(\"e\")"),
        vec![
            (1, "a".to_owned()),
            (3, "b\nc".to_owned()),
            (4, "d".to_owned()),
            (6, "e".to_owned())
        ]
    );
}

#[test]
fn literals_skip_comments_characters_and_byte_strings() {
    assert_eq!(
        literals("// \"no\"\n/* \"no\" */ f('\"', b\"no\", c\"no\", br\"no\", \"yes\")"),
        vec!["yes"]
    );
    assert_eq!(literals("fn f<'a>(x: &'a str) { \"yes\" }"), vec!["yes"]);
    assert_eq!(literals("let r#type = 1; tab\"yes\""), vec!["yes"]);
}

/// The last letter of a lifetime, of a raw identifier or of a literal's suffix is no prefix of
/// the string after it, whose `\"` would then end it one quote too early and turn code into
/// text and text into code from there on.
#[test]
fn a_name_before_a_string_is_not_its_prefix() {
    for name in [
        "'r", "'br", "'r#r", "r#r", "\"x\"r", "r\"x\"r", "b\"x\"r", "'x'r", "1r",
    ] {
        let source = format!("skip!({name}\"\\\"\"); include!(\"a.rs\"); skip!(\"\");");
        let (code, found) = scan(&source);
        assert!(
            code.ends_with("\"\"); include!(\"\"); skip!(\"\");"),
            "{name}: {code}"
        );
        let values: Vec<&str> = found.iter().map(|l| l.value.as_str()).collect();
        assert!(values.ends_with(&["\"", "a.rs", ""]), "{name}: {values:?}");
    }
    // Copied whole, so the names stay.
    let kept = "fn f<'r, 'r#in>(r#br: &'r str) -> u8 { 1u8 }";
    assert_eq!(strip(kept), kept);
}

/// The code and the literals come from one pass, so each literal's place in the code is its
/// own, whatever was removed or shortened before it.
#[test]
fn a_scan_places_each_literal_in_the_code() {
    let source =
        "/* \"no\" */ \u{e9}(\"a\\\"b\", b\"no\", '\"', // \"no\"\n r#\"c\"d\"#, br\"no\")";
    let (code, literals) = scan(source);
    assert_eq!(code, "  \u{e9}(\"\", b\"\", '',  \n \"\", b\"\")");
    let expected = [("a\"b", 1, false), ("c\"d", 2, true)];
    let found: Vec<(&str, usize, bool)> = literals
        .iter()
        .map(|literal| (literal.value.as_str(), literal.line, literal.raw))
        .collect();
    assert_eq!(found, expected);
    // The accented letter takes two bytes: the offsets count the code's bytes.
    let offsets: Vec<usize> = literals.iter().map(|literal| literal.offset).collect();
    assert_eq!(offsets, [5, 21]);
    assert!(
        offsets
            .iter()
            .all(|offset| code[*offset..].starts_with("\"\""))
    );
}

/// A string the source never closes, even one that ends in a lone backslash, is read to the
/// end.
#[test]
fn an_unclosed_literal_ends_with_the_source() {
    for (source, value) in [
        ("f(\"a", "a"),
        ("f(\"a\\", "a\\"),
        ("f(\"", ""),
        ("f(r#\"a\"", "a\""),
    ] {
        let (code, literals) = scan(source);
        assert_eq!(code, "f(\"\"", "{source}");
        assert_eq!(literals.len(), 1, "{source}");
        assert_eq!(literals[0].value, value, "{source}");
    }
}

#[test]
fn comments_become_spaces_and_keep_their_newlines() {
    assert_eq!(strip("a // b \"c\"\nd"), "a  \nd");
    assert_eq!(strip("a /* b\n c */ d"), "a  \n d");
    assert_eq!(strip("a /* x /* y */ z */ b"), "a   b");
    assert_eq!(strip("/// doc unsafe\nfn f() {}"), " \nfn f() {}");
}

#[test]
fn strings_become_empty_literals() {
    assert_eq!(strip(r#"f("a // b", "c\"d")"#), r#"f("", "")"#);
    assert_eq!(strip("f(\"a\nb\")"), "f(\"\n\")");
    assert_eq!(strip(r###"x(r#"a "quoted" b"#, r"c")"###), r#"x("", "")"#);
    assert_eq!(strip(r##"y(br#"a"#, b"b", c"c")"##), r#"y(b"", b"", c"")"#);
    assert_eq!(strip("s = \"/* not a comment */\";"), "s = \"\";");
}

#[test]
fn character_literals_and_lifetimes_are_told_apart() {
    assert_eq!(strip("f('\"', '\\'', '\\\\')"), "f('', '', '')");
    assert_eq!(strip("let c = '\\u{1F600}';"), "let c = '';");
    assert_eq!(
        strip("fn f<'a>(x: &'a str) -> &'a str { x }"),
        "fn f<'a>(x: &'a str) -> &'a str { x }"
    );
    assert_eq!(
        strip("'outer: loop { break 'outer; }"),
        "'outer: loop { break 'outer; }"
    );
    assert_eq!(strip("b'x' == b'\"'"), "b'' == b''");
}

#[test]
fn identifiers_that_begin_like_a_prefix_are_kept() {
    assert_eq!(
        strip("return r#type; break; br"),
        "return r#type; break; br"
    );
    assert_eq!(strip("crate::cr\"x\""), "crate::c\"\"");
}

#[test]
fn words_match_whole_identifiers_only() {
    let text = "unsafe_count unsafe { } not_unsafe xunsafe unsafe";
    assert_eq!(find_word(text, "unsafe"), vec![13, 43]);
    assert_eq!(line_of("a\nb\nc", 4), 3);
    assert_eq!(line_of("a", 0), 1);
}
