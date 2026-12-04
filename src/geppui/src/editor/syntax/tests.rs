//! Tokenizer tests: representative snippets per language and constructs carried across lines.
use super::*;
use crate::editor::buffer::TextBuffer;

/// Tokenizes `lines` in order, carrying the state; returns each line's `(text, kind)` pairs.
fn lex(language: Language, lines: &[&str]) -> Vec<Vec<(String, TokenKind)>> {
    let mut state = LineState::default();
    let mut out = Vec::new();
    for line in lines {
        let mut tokens = Vec::new();
        state = tokenize_line(language, line, state, &mut tokens);
        let mut previous_end = 0;
        for t in &tokens {
            assert!(t.start < t.end, "empty token in {line:?}");
            assert!(t.start >= previous_end, "overlapping tokens in {line:?}");
            assert!(
                line.is_char_boundary(t.start as usize) && line.is_char_boundary(t.end as usize)
            );
            previous_end = t.end;
        }
        out.push(
            tokens
                .iter()
                .map(|t| (line[t.range()].to_owned(), t.kind))
                .collect(),
        );
    }
    out
}

fn has(tokens: &[(String, TokenKind)], text: &str, kind: TokenKind) -> bool {
    tokens.iter().any(|(t, k)| t == text && *k == kind)
}

#[track_caller]
fn check(tokens: &[(String, TokenKind)], expected: &[(&str, TokenKind)]) {
    for &(text, kind) in expected {
        assert!(
            has(tokens, text, kind),
            "missing {text:?} as {kind:?} in {tokens:?}"
        );
    }
}

use TokenKind as K;

#[test]
fn language_ids_and_aliases_resolve() {
    assert_eq!(Language::from_id("typescript"), Language::TypeScript);
    assert_eq!(Language::from_id("TSX"), Language::TypeScript);
    assert_eq!(Language::from_id("javascript"), Language::JavaScript);
    assert_eq!(Language::from_id("plaintext"), Language::PlainText);
    assert_eq!(Language::from_id("yml"), Language::Yaml);
    assert_eq!(Language::from_id("ps1"), Language::PowerShell);
    assert_eq!(Language::from_id("unknown"), Language::PlainText);
    for language in Language::ALL {
        assert_eq!(Language::from_id(language.id()), language);
        assert_eq!(Language::from_code(language.code()), language);
    }
    assert_eq!(Language::Css.line_comment(), None);
    assert_eq!(Language::Html.block_comment(), Some(("<!--", "-->")));
    assert!(lex(Language::PlainText, &["let x = 1; // no"])[0].is_empty());
}

#[test]
fn typescript_tokens() {
    let l = lex(
        Language::TypeScript,
        &[
            r#"const x: string = "a\n" + 42; // note"#,
            "class Foo extends Bar { @Input() private n = foo.bar(baz).qux; }",
            "const r = /ab+[/]c/gi, d = a / b / c;",
            "return <div className=\"x\">{v}</div>;",
            "if (ok === true && x !== null) { await run(); }",
        ],
    );
    check(
        &l[0],
        &[
            ("const", K::Keyword),
            ("string", K::Type),
            ("\"a", K::String),
            ("\\n", K::Escape),
            ("42", K::Number),
            ("// note", K::Comment),
        ],
    );
    check(
        &l[1],
        &[
            ("class", K::Keyword),
            ("Foo", K::Type),
            ("Bar", K::Type),
            ("@Input", K::Meta),
            ("private", K::Keyword),
            ("bar", K::Function),
            ("qux", K::Property),
        ],
    );
    check(&l[2], &[("/ab+[/]c/gi", K::Regex)]);
    assert_eq!(
        l[2].iter().filter(|(_, k)| *k == K::Regex).count(),
        1,
        "division is not a regex"
    );
    check(
        &l[3],
        &[
            ("return", K::Keyword),
            ("div", K::Tag),
            ("className", K::Attribute),
            ("\"x\"", K::String),
        ],
    );
    assert_eq!(
        l[3].iter()
            .filter(|(t, k)| t == "div" && *k == K::Tag)
            .count(),
        2
    );
    check(
        &l[4],
        &[
            ("true", K::Constant),
            ("null", K::Constant),
            ("await", K::Keyword),
            ("run", K::Function),
        ],
    );
}

#[test]
fn javascript_template_literals_and_comments_span_lines() {
    let l = lex(
        Language::JavaScript,
        &[
            "const t = `a ${x + `in`} b",
            "c ${ {k: 1}.k }`; /* open",
            "still */ let y = 'it\\'s';",
        ],
    );
    check(
        &l[0],
        &[("`a ", K::String), ("`in`", K::String), (" b", K::String)],
    );
    check(
        &l[1],
        &[
            ("c ", K::String),
            ("`", K::String),
            ("1", K::Number),
            ("/* open", K::Comment),
        ],
    );
    check(
        &l[2],
        &[
            ("still */", K::Comment),
            ("let", K::Keyword),
            ("\\'", K::Escape),
        ],
    );
    assert!(!has(&l[0], "string", K::Type), "JavaScript has no TS types");
}

#[test]
fn json_tokens() {
    let l = lex(
        Language::Json,
        &[
            r#"{"a": [1, -2.5e3, true, null], "b": "s\t" /* c"#,
            r#"d */, "e": {}} // x"#,
        ],
    );
    check(
        &l[0],
        &[
            ("\"a\"", K::Property),
            ("1", K::Number),
            ("-2.5e3", K::Number),
            ("true", K::Constant),
            ("null", K::Constant),
            ("\"b\"", K::Property),
            ("\\t", K::Escape),
            ("/* c", K::Comment),
        ],
    );
    check(
        &l[1],
        &[
            ("d */", K::Comment),
            ("\"e\"", K::Property),
            ("// x", K::Comment),
        ],
    );
}

#[test]
fn css_tokens() {
    let l = lex(
        Language::Css,
        &[
            "@media screen { .a:hover > p, #id {",
            "  color: #fff; margin: 0 4px !important; /* note",
            "  more */ background: url(x.png) rgba(0, 0, 0, .5);",
            "}}",
        ],
    );
    check(
        &l[0],
        &[
            ("@media", K::Keyword),
            (".a:hover", K::Tag),
            ("p", K::Tag),
            ("#id", K::Tag),
        ],
    );
    check(
        &l[1],
        &[
            ("color", K::Attribute),
            ("#fff", K::Number),
            ("margin", K::Attribute),
            ("4px", K::Number),
            ("!important", K::Keyword),
            ("/* note", K::Comment),
        ],
    );
    check(
        &l[2],
        &[
            ("  more */", K::Comment),
            ("background", K::Attribute),
            ("url", K::Function),
            (".5", K::Number),
        ],
    );
}

#[test]
fn html_tokens_with_script_and_style() {
    let l = lex(
        Language::Html,
        &[
            "<!DOCTYPE html><a href=\"x\" disabled>t &amp; u</a><!-- c",
            "d --><script type=\"module\">",
            "const a = 1; // js",
            "</script><style>p { color: red }</style>",
        ],
    );
    check(
        &l[0],
        &[
            ("<!DOCTYPE html>", K::Meta),
            ("a", K::Tag),
            ("href", K::Attribute),
            ("\"x\"", K::String),
            ("disabled", K::Attribute),
            ("&amp;", K::Escape),
            ("<!-- c", K::Comment),
        ],
    );
    check(
        &l[1],
        &[
            ("d -->", K::Comment),
            ("script", K::Tag),
            ("type", K::Attribute),
        ],
    );
    check(
        &l[2],
        &[
            ("const", K::Keyword),
            ("1", K::Number),
            ("// js", K::Comment),
        ],
    );
    check(
        &l[3],
        &[
            ("script", K::Tag),
            ("style", K::Tag),
            ("p", K::Tag),
            ("color", K::Attribute),
        ],
    );
}

#[test]
fn markdown_tokens_and_fences() {
    let l = lex(
        Language::Markdown,
        &[
            "# Projeto de teste",
            "Some *em*, **strong**, `code` and [a link](http://x) \\*.",
            "- item",
            "```rust",
            "fn main() { /* open",
            "*/ }",
            "```",
            "after <!-- c",
            "d -->",
        ],
    );
    check(&l[0], &[("# Projeto de teste", K::Heading)]);
    check(
        &l[1],
        &[
            ("*em*", K::Emphasis),
            ("**strong**", K::Strong),
            ("`code`", K::Code),
            ("[a link](http://x)", K::Link),
            ("\\*", K::Escape),
        ],
    );
    check(&l[2], &[("-", K::Keyword)]);
    check(&l[3], &[("```rust", K::Code)]);
    check(
        &l[4],
        &[
            ("fn", K::Keyword),
            ("main", K::Function),
            ("/* open", K::Comment),
        ],
    );
    check(&l[5], &[("*/", K::Comment)]);
    check(&l[6], &[("```", K::Code)]);
    check(&l[7], &[("<!-- c", K::Comment)]);
    check(&l[8], &[("d -->", K::Comment)]);
    assert!(!has(&l[1], "_", K::Emphasis));
    let l = lex(
        Language::Markdown,
        &["snake_case_name", "~~~", "*not em*", "~~~"],
    );
    assert!(l[0].is_empty(), "underscores inside words are not emphasis");
    check(&l[2], &[("*not em*", K::Code)]);
}

#[test]
fn rust_tokens() {
    let l = lex(
        Language::Rust,
        &[
            "#[derive(Debug)] pub fn main<'a>(x: &'a str) -> Self { let s = r#\"q\"#; }",
            "let v = vec![1u8, 0xff, 2.5e-3]; let c = '\\n'; MAX_LEN; self.field.call();",
            "/* outer /* inner */ still",
            "done */ let t = \"multi",
            "line\\t\"; Some(true)",
        ],
    );
    check(
        &l[0],
        &[
            ("#[derive(Debug)]", K::Meta),
            ("pub", K::Keyword),
            ("fn", K::Keyword),
            ("main", K::Function),
            ("'a", K::Keyword),
            ("str", K::Type),
            ("Self", K::Type),
            ("r#\"q\"#", K::String),
        ],
    );
    check(
        &l[1],
        &[
            ("vec!", K::Function),
            ("1u8", K::Number),
            ("0xff", K::Number),
            ("2.5e-3", K::Number),
            ("'\\n'", K::String),
            ("MAX_LEN", K::Constant),
            ("self", K::Keyword),
            ("field", K::Property),
            ("call", K::Function),
        ],
    );
    check(&l[2], &[("/* outer /* inner */ still", K::Comment)]);
    check(&l[3], &[("done */", K::Comment), ("\"multi", K::String)]);
    check(
        &l[4],
        &[
            ("line", K::String),
            ("\\t", K::Escape),
            ("Some", K::Function),
            ("true", K::Constant),
        ],
    );
}

#[test]
fn powershell_tokens() {
    let l = lex(
        Language::PowerShell,
        &[
            "function Get-Thing { param([string]$Name) Write-Host \"Hi $Name`n\" -ForegroundColor Red }",
            "if ($a -eq $true) { 'it''s' } # note",
            "<# block",
            "end #> $x = @\"",
            "text $y",
            "\"@",
        ],
    );
    check(
        &l[0],
        &[
            ("function", K::Keyword),
            ("Get-Thing", K::Function),
            ("param", K::Keyword),
            ("string", K::Type),
            ("$Name", K::Variable),
            ("Write-Host", K::Function),
            ("`n", K::Escape),
            ("-ForegroundColor", K::Property),
        ],
    );
    check(
        &l[1],
        &[
            ("if", K::Keyword),
            ("-eq", K::Keyword),
            ("$true", K::Constant),
            ("'it''s'", K::String),
            ("# note", K::Comment),
        ],
    );
    check(&l[2], &[("<# block", K::Comment)]);
    check(
        &l[3],
        &[
            ("end #>", K::Comment),
            ("$x", K::Variable),
            ("@\"", K::String),
        ],
    );
    check(&l[4], &[("text ", K::String), ("$y", K::Variable)]);
    check(&l[5], &[("\"@", K::String)]);
}

#[test]
fn yaml_tokens() {
    let l = lex(
        Language::Yaml,
        &[
            "--- # doc",
            "name: GeppIO # comment",
            "enabled: yes",
            "list: [1, 'two', &anchor three, *alias]",
            "- 42",
            "tag: !!str 5",
            "text: |",
            "  line one: not a key",
            "  line two",
            "\"quoted key\": \"multi",
            "  line\"",
            "after: 1.5",
        ],
    );
    check(&l[0], &[("---", K::Meta), ("# doc", K::Comment)]);
    check(
        &l[1],
        &[
            ("name", K::Property),
            ("GeppIO", K::String),
            ("# comment", K::Comment),
        ],
    );
    check(&l[2], &[("yes", K::Constant)]);
    check(
        &l[3],
        &[
            ("1", K::Number),
            ("'two'", K::String),
            ("&anchor", K::Variable),
            ("*alias", K::Variable),
        ],
    );
    check(&l[4], &[("42", K::Number)]);
    check(&l[5], &[("!!str", K::Type)]);
    check(&l[7], &[("  line one: not a key", K::String)]);
    check(&l[8], &[("  line two", K::String)]);
    check(
        &l[9],
        &[("\"quoted key\"", K::Property), ("\"multi", K::String)],
    );
    check(&l[10], &[("  line\"", K::String)]);
    check(&l[11], &[("after", K::Property), ("1.5", K::Number)]);
}

#[test]
fn toml_tokens() {
    let l = lex(
        Language::Toml,
        &[
            "[server.http] # main",
            "port = 8080",
            "name = \"a\\tb\"",
            "a.b = true",
            "when = 1979-05-27T07:32:00Z",
            "text = \"\"\"",
            "body",
            "end\"\"\"",
            "list = [",
            "  [1, 2],",
            "]",
            "[[items]]",
        ],
    );
    check(&l[0], &[("server.http", K::Tag), ("# main", K::Comment)]);
    check(&l[1], &[("port", K::Property), ("8080", K::Number)]);
    check(&l[2], &[("name", K::Property), ("\\t", K::Escape)]);
    check(
        &l[3],
        &[
            ("a", K::Property),
            ("b", K::Property),
            ("true", K::Constant),
        ],
    );
    check(&l[4], &[("1979-05-27T07:32:00Z", K::Number)]);
    check(&l[5], &[("\"\"\"", K::String)]);
    check(&l[6], &[("body", K::String)]);
    check(&l[7], &[("end\"\"\"", K::String)]);
    assert!(!has(&l[9], "1, 2", K::Tag), "an array line is not a table");
    check(&l[9], &[("1", K::Number)]);
    check(&l[11], &[("items", K::Tag)]);
}

#[test]
fn highlighter_caches_and_converges_on_a_megabyte() {
    let line = "const value = compute(alpha, \"beta\"); /* note */ // done\n";
    let text = line.repeat(1024 * 1024 / line.len());
    let mut buffer = TextBuffer::new(&text);
    let mut h = Highlighter::default();
    h.set_language(Language::TypeScript);
    let last = buffer.line_count() - 2;
    let started = std::time::Instant::now();
    let mut tokens = Vec::new();
    h.line_tokens(&buffer, last, &mut tokens);
    assert!(tokens.iter().any(|t| t.kind == TokenKind::Function));
    // An edit at the top that keeps the state converges after the edited line.
    let range = buffer.replace(0..0, "let ");
    h.edited(buffer.line_of(range.start), 0, 0);
    h.line_tokens(&buffer, last, &mut tokens);
    assert!(tokens.iter().any(|t| t.kind == TokenKind::Function));
    // Opening a template literal turns every later line into its text.
    buffer.replace(0..0, "`");
    h.edited(0, 0, 0);
    h.line_tokens(&buffer, last, &mut tokens);
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::String);
    // Inserted and removed lines keep later states aligned.
    let at = buffer.line_start(10);
    buffer.replace(at..at, "`;\n");
    h.edited(10, 0, 1);
    assert_eq!(h.state_at(&buffer, 12), LineState::default());
    let at = buffer.line_start(10);
    buffer.replace(at..at + 3, "");
    h.edited(10, 1, 0);
    h.line_tokens(&buffer, last, &mut tokens);
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::String);
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
}

#[test]
fn a_window_of_a_line_gets_only_its_tokens() {
    let buffer = TextBuffer::new("let a = 1; let b = 2; let c = 3;");
    let mut h = Highlighter::default();
    h.set_language(Language::JavaScript);
    let mut all = Vec::new();
    h.line_tokens(&buffer, 0, &mut all);
    let mut part = Vec::new();
    h.line_tokens_in(&buffer, 0, 11..21, &mut part);
    let expected: Vec<Token> = all
        .iter()
        .copied()
        .filter(|t| t.end > 11 && t.start < 21)
        .collect();
    assert_eq!(part, expected);
    assert!(part.len() < all.len() && !part.is_empty());
}
