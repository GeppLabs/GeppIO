use super::*;

/// A valid recipe: Main and Bottom, two slots, two views (one placed in each region) and the
/// Sidebar's size.
const RECIPE: &str = r#"{"kind":"geppio-layout","version":1,"name":"Estúdio","mode":"format-widgets","scopes":["main","bottom"],"reference":{"main":{"width":960.0,"height":620.0},"bottom":{"width":960.0,"height":128.0}},"chrome":{"sidebar":{"size":283.0}},"format":[{"key":"s1","region":"main","x":0.0,"y":0.0,"width":400.0,"height":300.0},{"key":"s2","region":"bottom","x":0.0,"y":0.0,"width":300.0,"height":128.0}],"views":[{"key":"v1","type":"host:file-editor"},{"key":"v2","type":"host:terminal"}],"placements":[{"view":"v1","region":"main","x":0.0,"y":0.0,"width":400.0,"height":300.0,"preferred":{"width":400.0,"height":300.0}},{"view":"v2","region":"bottom","x":0.0,"y":0.0,"width":300.0,"height":128.0,"preferred":{"width":300.0,"height":128.0}}],"groups":[]}"#;

fn refused(text: &str) -> bool {
    parse_portable_text(text) == Err(CodecError::Refused(Msg::CompositionsFileInvalid))
}

#[test]
fn a_recipe_reads_and_writes_the_same_bytes() {
    let recipe = parse_portable_text(RECIPE).expect("a valid recipe");
    assert_eq!(recipe.name, "Estúdio");
    assert_eq!(recipe.mode, CompositionMode::FormatWidgets);
    assert_eq!(recipe.scopes, [Region::Main, Region::Bottom]);
    assert_eq!(recipe.chrome, (Some(283.0), None));
    assert_eq!(
        recipe.views,
        [
            ("v1".to_owned(), "host:file-editor".to_owned()),
            ("v2".to_owned(), "host:terminal".to_owned())
        ]
    );
    let written = serialize_portable_layout(&recipe);
    assert_eq!(written, RECIPE);
    assert_eq!(parse_portable_text(&written), Ok(recipe));
}

#[test]
fn the_envelope_and_the_shape_are_strict() {
    for (from, to) in [
        (r#""kind":"geppio-layout""#, r#""kind":"geppio-workbench""#),
        (r#""version":1"#, r#""version":2"#),
        (r#""version":1"#, r#""version":"1""#),
        (r#""kind":"geppio-layout","version":1,"#, ""),
        // An unknown field, a repeated key, a missing field, a mistyped value.
        (r#""groups":[]"#, r#""groups":[],"extra":0"#),
        (r#""name":"Estúdio""#, r#""name":"Estúdio","name":"Outro""#),
        (r#","groups":[]"#, ""),
        (r#""mode":"format-widgets""#, r#""mode":"widgets""#),
        (
            r#"{"key":"v2","type":"host:terminal"}"#,
            r#"{"key":"v2","ref":{"host":"host:terminal"}}"#,
        ),
        // Records and names in another form than the one written.
        (
            r#"{"key":"v2","type":"host:terminal"}"#,
            r#"["v2","host:terminal"]"#,
        ),
        (
            r#""mode":"format-widgets""#,
            r#""mode":{"format-widgets":null}"#,
        ),
        (
            r#""chrome":{"sidebar":{"size":283.0}}"#,
            r#""chrome":{"sidebar":[283.0]}"#,
        ),
    ] {
        let text = RECIPE.replacen(from, to, 1);
        assert_ne!(text, RECIPE, "{from}");
        assert!(refused(&text), "{to}");
    }
    assert!(refused("{"));
    assert!(refused("[]"));
    assert!(refused(&format!(
        "{}{}{}",
        "[".repeat(65),
        "1",
        "]".repeat(65)
    )));
    let padded = format!("{}{}", RECIPE, " ".repeat(geppio_fs::limits::COMPOSITION));
    assert!(refused(&padded));
}

#[test]
fn every_rule_of_a_recipe() {
    for (from, to) in [
        // Keys follow their order.
        (r#""key":"s2""#, r#""key":"s3""#),
        (r#""key":"v2""#, r#""key":"v9""#),
        // A view type is an id; a placement names a known view.
        (r#""type":"host:terminal""#, r#""type":"bad id""#),
        (r#""view":"v2""#, r#""view":"v3""#),
        // Scopes: no Sidebar, no repetition, a reference per scope and only per scope.
        (
            r#""scopes":["main","bottom"]"#,
            r#""scopes":["main","main"]"#,
        ),
        (
            r#""scopes":["main","bottom"]"#,
            r#""scopes":["main","sidebar"]"#,
        ),
        (r#","bottom":{"width":960.0,"height":128.0}}"#, "}"),
        // Sizes and positions within the limits.
        (
            r#""chrome":{"sidebar":{"size":283.0}}"#,
            r#""chrome":{"sidebar":{"size":5.0}}"#,
        ),
        (
            r#"{"key":"s1","region":"main","x":0.0,"y":0.0,"width":400.0"#,
            r#"{"key":"s1","region":"main","x":0.0,"y":0.0,"width":4000.0"#,
        ),
        (
            r#""region":"main","x":0.0,"y":0.0,"width":400.0,"height":300.0,"preferred""#,
            r#""region":"main","x":-1.0,"y":0.0,"width":400.0,"height":300.0,"preferred""#,
        ),
        // A Bottom placement fills the Bottom's height.
        (
            r#""region":"bottom","x":0.0,"y":0.0,"width":300.0,"height":128.0,"preferred""#,
            r#""region":"bottom","x":0.0,"y":0.0,"width":300.0,"height":100.0,"preferred""#,
        ),
        // A format has no views.
        (r#""mode":"format-widgets""#, r#""mode":"format""#),
        // A name is not blank.
        (r#""name":"Estúdio""#, r#""name":"   ""#),
    ] {
        let text = RECIPE.replacen(from, to, 1);
        assert_ne!(text, RECIPE, "{from}");
        assert!(refused(&text), "{to}");
    }
    // A type this build does not offer is read; it is reported when the composition is
    // applied.
    let other = RECIPE.replacen("host:terminal", "host:elsewhere", 1);
    assert!(parse_portable_text(&other).is_ok());
}
