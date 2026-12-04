use super::*;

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
