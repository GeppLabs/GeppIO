use super::*;

#[test]
fn tables_entries_and_continuations_are_read() {
    let manifest = Manifest::parse(
        "# heading comment\n\
         [workspace]\n\
         members = [\n  \"a\", # first\n  \"b\",\n]\n\
         \n\
         [[bin]]\n\
         name = \"tool\"\n\
         [dependencies]\n\
         x = { workspace = true, features = [\"y\"] } # trailing\n",
    );
    assert!(manifest.top.is_empty());
    assert!(manifest.unreadable.is_empty());
    let names: Vec<(&str, bool)> = manifest
        .tables
        .iter()
        .map(|table| (table.name.as_str(), table.array))
        .collect();
    assert_eq!(
        names,
        vec![("workspace", false), ("bin", true), ("dependencies", false)]
    );
    let workspace = manifest.table("workspace").unwrap();
    assert_eq!(workspace.entries[0].line, 3);
    assert_eq!(
        string_array(workspace.get("members").unwrap()).unwrap(),
        vec!["a", "b"]
    );
    assert!(
        manifest.table("bin").is_none(),
        "arrays of tables are not plain tables"
    );
    let dependency = manifest.table("dependencies").unwrap().get("x").unwrap();
    assert_eq!(
        inline_table(dependency).unwrap(),
        vec![
            ("workspace".to_owned(), "true".to_owned()),
            ("features".to_owned(), "[\"y\"]".to_owned()),
        ]
    );
}

#[test]
fn entries_before_any_table_and_unreadable_lines_are_kept_apart() {
    let manifest = Manifest::parse(
        "patch.crates-io.x = { path = \"x\" }\n[package]\nthis is not toml\nname =\nopen = [\n",
    );
    assert_eq!(manifest.top.len(), 1);
    assert_eq!(manifest.top[0].key, "patch.crates-io.x");
    assert_eq!(manifest.unreadable, vec![3, 4, 5]);
}

/// The lines inside such a string would pass for tables and entries, and a rule that looks for
/// a key would pass over the quoted one, in an inline table too.
#[test]
fn a_string_over_several_lines_and_a_quoted_key_are_unreadable() {
    for quotes in ["\"\"\"", "'''"] {
        let text = format!(
            "[package]\ndescription = {quotes}\n[lints]\nworkspace = true\n{quotes}\n\
             keywords = [\n  {quotes}a{quotes},\n]\n"
        );
        assert_eq!(Manifest::parse(&text).unreadable, vec![2, 5, 5, 7]);
    }
    let quoted = "[lib]\n\"edition\" = \"2018\"\n'path' = \"a.rs\"\na.\"b\" = 1\n";
    assert_eq!(Manifest::parse(quoted).unreadable, vec![2, 3, 4]);
    let inline = "[dependencies]\na = { version = \"=1\", \"path\" = \"b\" }\nb = { 'path' = \"b\" }\n\
                  c = { d.\"e\" = 1 }\nf = [\n  { \"g\" = 1 },\n]\n";
    assert_eq!(Manifest::parse(inline).unreadable, vec![2, 3, 4, 6]);
    let plain = "[package]\nname = \"\" # \"\"\"\na = { version = \"=1\", features = [\"b=c\", 'd=e'] }\n\
                 [target.'cfg(a = \"b\")'.dependencies]\n";
    assert!(Manifest::parse(plain).unreadable.is_empty());
}

/// [`string`] does not decode such an escape, and a rule that looks for a value would pass
/// over it.
#[test]
fn a_string_with_another_escape_is_unreadable() {
    let escaped = "[a]\nb = \"\\u002E\"\nc = { path = \"..\\u002Fd\" }\ne = [\n  \"\\x41\",\n]\n";
    assert_eq!(Manifest::parse(escaped).unreadable, vec![2, 3, 5]);
    let plain = "[a]\nb = \"\\\"c\\\\\"\nd = 'e\\u002E'\n";
    assert!(Manifest::parse(plain).unreadable.is_empty());
}

#[test]
fn a_hash_inside_a_string_is_not_a_comment() {
    assert_eq!(strip_comment("a = \"x#y\" # z"), "a = \"x#y\" ");
    assert_eq!(strip_comment("a = 'x#y'"), "a = 'x#y'");
    assert_eq!(strip_comment("a = \"q\\\"#\" # z"), "a = \"q\\\"#\" ");
}

#[test]
fn strings_are_read_whole_or_not_at_all() {
    assert_eq!(string("\"=1.0.0\"").as_deref(), Some("=1.0.0"));
    assert_eq!(string("'lit'").as_deref(), Some("lit"));
    assert_eq!(string("\"a\\\"b\"").as_deref(), Some("a\"b"));
    assert_eq!(string("\"a\\\\b\"").as_deref(), Some("a\\b"));
    // Any other escape is not read: cargo would decode it into another text.
    assert_eq!(string("\"\\u002E\""), None);
    assert_eq!(string("\"\\u002E\\u002E/Elsewhere\""), None);
    assert_eq!(string("\"a\\nb\""), None);
    assert_eq!(string("\"a\\\""), None);
    assert_eq!(string("\"a\" \"b\""), None);
    assert_eq!(string("true"), None);
    assert_eq!(string("{ version = \"1\" }"), None);
}

#[test]
fn malformed_inline_tables_and_arrays_are_refused() {
    assert_eq!(inline_table("{ workspace }"), None);
    assert_eq!(inline_table("workspace = true"), None);
    assert_eq!(inline_table("{}").unwrap(), Vec::new());
    assert_eq!(string_array("[\"a\", b]"), None);
    assert_eq!(string_array("[]").unwrap(), Vec::<String>::new());
}
