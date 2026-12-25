use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::*;
use crate::error::{ApiError, ManifestProblem, TextProblem};
use crate::manifest::{Manifest, parse};
use crate::text::Locale;
use crate::{ApiLevel, Texts, limits};

const WIDGET: &str = r#"{"name":"conversation","title":"conversation.title","description":"conversation.description","category":"development","sizes":{"min":{"width":320,"height":240},"default":{"width":480,"height":640}},"regions":["main","sidebar"],"view":"views/conversation.json"}"#;
const PANEL: &str = r#"{"name":"agents","title":"agents.title","icon":"list","place":"activity","view":"views/agents.json"}"#;
const STATUS_ITEM: &str = r#"{"name":"status","title":"status.title","icon":"bell","text":"status.idle","bind":"status.text"}"#;

const EN: &str = r#"{"kind":"geppio-plugin-texts","version":1,"texts":{"agents.title":"Agents","conversation.description":"Shows one conversation.","conversation.title":"Conversation","status.idle":"Idle","status.title":"What is running"}}"#;
const PT_BR: &str = r#"{"kind":"geppio-plugin-texts","version":1,"texts":{"agents.title":"Agentes","conversation.description":"Mostra uma conversa.","conversation.title":"Conversa","status.idle":"Parado","status.title":"O que executa"}}"#;

/// A manifest of 1.1 that declares every capability of the interface and has these lists.
fn manifest(widgets: &str, panels: &str, items: &str) -> String {
    format!(
        r#"{{"kind":"geppio-plugin","version":1,"api":"1.1","id":"acme.chat","name":{{"en":"Chat"}},"pluginVersion":"1.0.0","entry":"main.js","activation":"onDemand","capabilities":[{{"name":"ui.widget","purpose":{{"en":"Shows a conversation."}}}},{{"name":"ui.panel","purpose":{{"en":"Lists them."}}}},{{"name":"status.item","purpose":{{"en":"Shows progress."}}}}],"exposes":[],"consumes":[],"texts":{{"en":"texts/en.json","pt-BR":"texts/pt-br.json"}},"contributes":{{"widgets":[{widgets}],"panels":[{panels}],"statusItems":[{items}]}}}}"#
    )
}

/// One contribution of each kind, with everything.
fn full() -> String {
    manifest(WIDGET, PANEL, STATUS_ITEM)
}

/// `text` with `from`, which it holds once, replaced by `to`.
fn replaced(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "{from}");
    text.replace(from, to)
}

fn problem(text: &str) -> (String, ManifestProblem) {
    match parse(text.as_bytes()) {
        Err(ApiError::Manifest { path, problem }) => (path.as_str().into(), problem),
        other => panic!("expected a problem, got {other:?}"),
    }
}

fn read(text: &str) -> Manifest {
    parse(text.as_bytes()).unwrap()
}

#[test]
fn the_contributions_read_as_written() {
    let manifest = read(&full());
    // Every member is there, in the record's order.
    assert_eq!(manifest.canonical_json(), full());
    let contributions = manifest.contributions();
    let [widget] = contributions.widgets() else {
        panic!("one widget");
    };
    assert_eq!(widget.name().as_str(), "conversation");
    assert_eq!(widget.title.as_str(), "conversation.title");
    assert_eq!(
        widget.description.as_ref().map(TextKey::as_str),
        Some("conversation.description")
    );
    assert_eq!(widget.category(), Category::Development);
    let (min, initial) = (widget.sizes().min(), widget.sizes().initial());
    assert_eq!((min.width(), min.height()), (320, 240));
    assert_eq!((initial.width(), initial.height()), (480, 640));
    assert_eq!(widget.regions(), [Region::Main, Region::Sidebar]);
    let [panel] = contributions.panels() else {
        panic!("one panel");
    };
    assert_eq!((panel.icon(), panel.place()), (Icon::List, Place::Activity));
    let [item] = contributions.status_items() else {
        panic!("one status item");
    };
    assert_eq!(item.icon(), Icon::Bell);
    assert_eq!(item.text.as_ref().map(TextKey::as_str), Some("status.idle"));
    let bind = item.bind().unwrap();
    assert_eq!(bind.source().as_str(), "status");
    assert_eq!(bind.field().as_str(), "text");
    // A status item is no surface: nothing is drawn in it but its text.
    let surfaces: Vec<&str> = contributions.surfaces().map(SurfaceName::as_str).collect();
    assert_eq!(surfaces, ["conversation", "agents"]);
}

#[test]
fn the_files_of_a_plugin_are_named_once_each() {
    let files = |text: &str| -> Vec<String> {
        let manifest = read(text);
        manifest.files().iter().map(|f| f.as_str().into()).collect()
    };
    assert_eq!(
        files(&full()),
        [
            "texts/en.json",
            "texts/pt-br.json",
            "views/conversation.json",
            "views/agents.json"
        ]
    );
    // Two surfaces may start with the same view.
    let shared = replaced(&full(), "views/agents.json", "views/conversation.json");
    assert_eq!(files(&shared).len(), 3);
    // Without views only the tables, and without contributions nothing.
    let without = replaced(&full(), r#","view":"views/agents.json""#, "");
    let without = replaced(&without, r#","view":"views/conversation.json""#, "");
    assert_eq!(files(&without), ["texts/en.json", "texts/pt-br.json"]);
}

/// One case per line: what [`full`] holds, what replaces it, and the pointer and the name of
/// the problem that gives.
const PROBLEMS: &str = r#"
"name":"conversation" => "name":"Conversation" => /contributes/widgets/0/name Grammar
"name":"conversation" => "name":"a.b" => /contributes/widgets/0/name Grammar
"name":"conversation" => "name":"host:a" => /contributes/widgets/0/name Grammar
"name":"conversation" => "name":"geppio" => /contributes/widgets/0/name Reserved
"name":"conversation" => "name":"geppio-code" => /contributes/widgets/0/name Reserved
"name":"agents" => "name":"gepplabs" => /contributes/panels/0/name Reserved
"name":"status" => "name":"gepplabs-status" => /contributes/statusItems/0/name Reserved
"name":"agents" => "name":"conversation" => /contributes/panels/0/name Duplicate
"name":"status" => "name":"agents" => /contributes/statusItems/0/name Duplicate
"name":"status" => "name":"conversation" => /contributes/statusItems/0/name Duplicate
"conversation.title" => "Conversation" => /contributes/widgets/0/title Grammar
"conversation.description" => "a b" => /contributes/widgets/0/description Grammar
"agents.title" => "" => /contributes/panels/0/title Grammar
"agents.title" => "agents..title" => /contributes/panels/0/title Grammar
"agents.title" => "agents." => /contributes/panels/0/title Grammar
"agents.title" => "geppio.close" => /contributes/panels/0/title Reserved
"status.idle" => ".idle" => /contributes/statusItems/0/text Grammar
"development" => "tools" => /contributes/widgets/0/category Unknown
["main","sidebar"] => ["main","left"] => /contributes/widgets/0/regions/1 Unknown
["main","sidebar"] => ["left","main"] => /contributes/widgets/0/regions/0 Unknown
["main","sidebar"] => ["main","main"] => /contributes/widgets/0/regions/1 Duplicate
["main","sidebar"] => [] => /contributes/widgets/0/regions Range
"activity" => "main" => /contributes/panels/0/place Reserved
"activity" => "window" => /contributes/panels/0/place Reserved
"activity" => "left" => /contributes/panels/0/place Unknown
"list" => "lists" => /contributes/panels/0/icon Unknown
"bell" => "chat" => /contributes/statusItems/0/icon Reserved
"width":320 => "width":0 => /contributes/widgets/0/sizes/min/width Range
"height":640 => "height":0 => /contributes/widgets/0/sizes/default/height Range
"width":480 => "width":319 => /contributes/widgets/0/sizes/default/width Range
"height":640 => "height":239 => /contributes/widgets/0/sizes/default/height Range
"views/agents.json" => "../agents.json" => /contributes/panels/0/view Grammar
"views/agents.json" => "views/agents.js" => /contributes/panels/0/view Grammar
"views/agents.json" => "geppio-plugin.json" => /contributes/panels/0/view Reserved
"status.text" => "text" => /contributes/statusItems/0/bind Grammar
"status.text" => "geppio.theme.name" => /contributes/statusItems/0/bind Reserved
"texts/en.json" => "texts/EN.json" => /texts/en Grammar
"texts/en.json" => "geppio-plugin.json" => /texts/en Reserved
"texts/pt-br.json" => "geppio/pt-br.json" => /texts/pt-BR Reserved
"texts/pt-br.json" => "texts/pt-BR.json" => /texts/pt-BR Grammar
"texts/pt-br.json" => "texts/en.json" => /texts/pt-BR Duplicate
"width":320 => "width":320.5 =>  Malformed
"width":320 => "width":-1 =>  Malformed
"icon":"list" => "tone":"list" =>  Malformed
"icon":"list" => "icon":null =>  Malformed
"view":"views/agents.json" => "view":null =>  Malformed
"icon":"list" => "icon":"list","tone":"red" =>  Malformed
"statusItems":[ => "statusitems":[ =>  Malformed
"#;

#[test]
fn each_contribution_problem_names_its_path() {
    let lines = PROBLEMS.lines().filter(|line| !line.is_empty());
    let mut cases = 0;
    for line in lines {
        let parts: Vec<&str> = line.split(" => ").collect();
        let [from, to, expected] = parts[..] else {
            panic!("three parts: {line}");
        };
        assert_eq!(named(&replaced(&full(), from, to)), expected, "{line}");
        cases += 1;
    }
    assert_eq!(cases, 48);
}

/// The problem of `text`, as [`PROBLEMS`] writes it.
fn named(text: &str) -> String {
    let (path, problem) = problem(text);
    format!("{path} {}", problem.name())
}

#[test]
fn a_problem_names_the_item_it_is_in() {
    let second = replaced(WIDGET, r#""conversation","#, r#""second","#);
    let third = replaced(PANEL, r#""agents","#, r#""third","#);
    let with = |panel: &str| {
        let widgets = format!("{WIDGET},{second}");
        manifest(&widgets, &format!("{PANEL},{panel}"), STATUS_ITEM)
    };
    let text = with(&third);
    assert_eq!(read(&text).contributions().surfaces().count(), 4);
    for (from, to, expected) in [
        (
            r#""second""#,
            r#""conversation""#,
            "/contributes/widgets/1/name Duplicate",
        ),
        (
            r#""third""#,
            r#""agents""#,
            "/contributes/panels/1/name Duplicate",
        ),
        (
            r#""second""#,
            r#""Second""#,
            "/contributes/widgets/1/name Grammar",
        ),
        (
            r#""third""#,
            r#""geppio""#,
            "/contributes/panels/1/name Reserved",
        ),
        (
            r#""name":"second""#,
            r#""presence":1,"name":"second""#,
            "/contributes/widgets/1/presence Reserved",
        ),
        (
            r#""name":"third""#,
            r#""badge":1,"name":"third""#,
            "/contributes/panels/1/badge Reserved",
        ),
    ] {
        assert_eq!(named(&replaced(&text, from, to)), expected);
    }
    // A key the tables do not have, too.
    let lost = with(&replaced(&third, "agents.title", "lost.title"));
    assert_eq!(
        shown(&lost, EN, Some(PT_BR)).unwrap_err(),
        ApiError::Manifest {
            path: Pointer::root()
                .key("contributes")
                .key("panels")
                .index(1)
                .key("title"),
            problem: ManifestProblem::TextMissing,
        }
    );
}

/// Faults of [`full`], in the order of the checks: what replaces what, and the problem that
/// gives.
const IN_ORDER: [(&str, &str, &str); 18] = [
    (r#""api":"1.1""#, r#""api":"1.0""#, "/contributes Reserved"),
    (
        r#""panels":["#,
        r#""apps":[],"panels":["#,
        "/contributes/apps Reserved",
    ),
    (
        r#""widgets":["#,
        r#""commands":[],"widgets":["#,
        "/contributes/commands Reserved",
    ),
    (
        r#""category""#,
        r#""presence":1,"category""#,
        "/contributes/widgets/0/presence Reserved",
    ),
    (
        r#""name":"agents""#,
        r#""badge":1,"name":"agents""#,
        "/contributes/panels/0/badge Reserved",
    ),
    (
        r#""bind":"#,
        r#""side":"left","bind":"#,
        "/contributes/statusItems/0/side Reserved",
    ),
    (r#""icon":"list""#, r#""icon":null"#, " Malformed"),
    (
        r#""status.item""#,
        r#""status.items""#,
        "/capabilities/2/name Unknown",
    ),
    (
        r#""exposes":[]"#,
        r#""exposes":[{"kind":"thing","name":"notes","version":1,"protected":true,"purpose":{"en":"Notes."}}]"#,
        "/exposes/0/kind Unknown",
    ),
    (
        r#""consumes":[]"#,
        r#""consumes":[{"provider":{"publisher":"local","id":"acme.notes"},"kind":"thing","name":"notes","version":1,"purpose":{"en":"Notes."}}]"#,
        "/consumes/0/kind Unknown",
    ),
    ("texts/en.json", "texts/EN.json", "/texts/en Grammar"),
    (
        r#""development""#,
        r#""tools""#,
        "/contributes/widgets/0/category Unknown",
    ),
    (
        r#""activity""#,
        r#""left""#,
        "/contributes/panels/0/place Unknown",
    ),
    (
        r#""bell""#,
        r#""bells""#,
        "/contributes/statusItems/0/icon Unknown",
    ),
    (
        r#""ui.panel""#,
        r#""ui.widget""#,
        "/capabilities/1/name Duplicate",
    ),
    (
        r#""name":"agents""#,
        r#""name":"conversation""#,
        "/contributes/panels/0/name Duplicate",
    ),
    (
        r#"{"name":"ui.widget""#,
        r#"{"name":"background.persistent""#,
        "/contributes/widgets CapabilityMissing",
    ),
    (
        r#""texts":{"en":"texts/en.json","pt-BR":"texts/pt-br.json"},"#,
        "",
        "/texts TextMissing",
    ),
];

#[test]
fn of_two_faults_the_first_in_order_is_named() {
    for (from, to, expected) in IN_ORDER {
        assert_eq!(named(&replaced(&full(), from, to)), expected);
    }
    for (index, (from, to, later)) in IN_ORDER.iter().enumerate().skip(1) {
        let (first, with, expected) = IN_ORDER[index - 1];
        let both = replaced(&replaced(&full(), from, to), first, with);
        assert_eq!(named(&both), expected, "before {later}");
    }
}

#[test]
fn each_list_and_side_ends_at_its_limit() {
    let widgets = |n: usize| -> String {
        let one = |i: usize| WIDGET.replace(r#""conversation","#, &format!(r#""w{i}","#));
        (0..n).map(one).collect::<Vec<_>>().join(",")
    };
    // The list's length is the problem before its items: each copy has a word nobody knows, and
    // the name of the others.
    let copies = |text: &str, n: usize| alloc::vec![text; n].join(",");
    let (widget, panel, item) = (
        replaced(WIDGET, "development", "tools"),
        replaced(PANEL, "activity", "left"),
        replaced(STATUS_ITEM, "bell", "bells"),
    );
    for (text, list, max) in [
        (
            manifest(&copies(&widget, 33), "", ""),
            "widgets",
            limits::WIDGETS,
        ),
        (
            manifest("", &copies(&panel, 9), ""),
            "panels",
            limits::PANELS,
        ),
        (
            manifest("", "", &copies(&item, 2)),
            "statusItems",
            limits::STATUS_ITEMS,
        ),
    ] {
        assert_eq!(
            problem(&text),
            (
                format!("/contributes/{list}"),
                ManifestProblem::TooMany { max }
            )
        );
    }
    assert_eq!(
        read(&manifest(&widgets(32), "", ""))
            .contributions()
            .widgets()
            .len(),
        32
    );
    let four = replaced(
        &full(),
        r#"["main","sidebar"]"#,
        r#"["main","sidebar","bottom","main"]"#,
    );
    assert_eq!(
        problem(&four),
        (
            "/contributes/widgets/0/regions".into(),
            ManifestProblem::TooMany { max: 3 }
        )
    );
    // The largest side is read; one more is not, nor what fits no 32-bit number.
    assert_eq!(limits::WIDGET_SIDE, 1..=4_096);
    let largest = *limits::WIDGET_SIDE.end();
    let wide = |side: u64| replaced(&full(), r#""width":480"#, &format!(r#""width":{side}"#));
    assert!(parse(wide(largest).as_bytes()).is_ok());
    for side in [largest + 1, 1 << 32, u64::MAX] {
        assert_eq!(
            problem(&wide(side)),
            (
                "/contributes/widgets/0/sizes/default/width".into(),
                ManifestProblem::Range
            )
        );
    }
}

#[test]
fn a_reserved_contribution_is_refused_as_reserved() {
    let lists = [
        ("", r#""widgets":["#, RESERVED_MEMBERS),
        ("/widgets/0", r#""name":"conversation""#, RESERVED_IN_WIDGET),
        ("/panels/0", r#""name":"agents""#, RESERVED_IN_PANEL),
        (
            "/statusItems/0",
            r#""name":"status""#,
            RESERVED_IN_STATUS_ITEM,
        ),
    ];
    for (object, before, names) in lists {
        // In the bytes' order, so the first one found is the first one named.
        assert!(names.is_sorted_by(|a, b| a < b), "{names:?}");
        for name in names {
            for value in ["true", "{}", "[]", "null"] {
                let text = replaced(&full(), before, &format!(r#""{name}":{value},{before}"#));
                let expected = (
                    format!("/contributes{object}/{name}"),
                    ManifestProblem::Reserved,
                );
                assert_eq!(problem(&text), expected, "{value}");
                // Whatever else is wrong: a fault of the record, of a field and of the texts.
                let other = replaced(&text, r#""entry":"main.js""#, r#""entry":7"#);
                assert_eq!(problem(&other), expected, "{value}");
                let other = replaced(&text, r#""development""#, r#""tools""#);
                assert_eq!(problem(&other), expected, "{value}");
                let other = replaced(&text, r#""texts/en.json""#, "7");
                assert_eq!(problem(&other), expected, "{value}");
            }
        }
    }
    // The first by its place: the members of `contributes` before those of an item.
    let two = replaced(&full(), r#""widgets":["#, r#""windows":[],"widgets":["#);
    let two = replaced(&two, r#""name":"agents""#, r#""badge":1,"name":"agents""#);
    assert_eq!(problem(&two).0, "/contributes/windows");
    // An escape in a name changes nothing.
    let escaped = r#""\u0077indows":[],"widgets":["#;
    let escaped = replaced(&full(), r#""widgets":["#, escaped);
    assert_eq!(named(&escaped), "/contributes/windows Reserved");
    // Members of another kind of contribution are not reserved in this one: unknown.
    let other = replaced(
        &full(),
        r#""name":"agents""#,
        r#""side":"left","name":"agents""#,
    );
    assert_eq!(problem(&other), (String::new(), ManifestProblem::Malformed));
    for place in RESERVED_PLACES {
        assert_eq!(Place::parse(place), None);
    }
}

#[test]
fn a_word_of_a_later_minor_is_refused_below_it() {
    // As if minor 2 had brought the bell.
    let word = |minor: u16, reserved: &[&str]| {
        let (path, level) = (Pointer::root().key("icon"), ApiLevel::new(1, minor));
        let read = super::read::word("bell", path, level, Icon::parse, |_| 2, reserved);
        read.map_err(|error| match error {
            ApiError::Manifest { problem, .. } => problem,
            other => panic!("a problem of the manifest: {other:?}"),
        })
    };
    assert_eq!(word(2, &["bell"]), Ok(Icon::Bell));
    assert_eq!(word(2, &[]), Ok(Icon::Bell));
    // Below it a name once reserved still is, as a host of that minor answers.
    assert_eq!(word(1, &["bell"]), Err(ManifestProblem::Reserved));
    assert_eq!(word(1, &[]), Err(ManifestProblem::NotInApi { since: 2 }));
}

#[test]
fn a_contribution_without_its_capability_is_refused() {
    for (name, list) in [
        ("ui.widget", "widgets"),
        ("ui.panel", "panels"),
        ("status.item", "statusItems"),
    ] {
        // Another capability in its place, so the declaration alone is missing.
        let text = replaced(
            &full(),
            &format!(r#""{name}""#),
            r#""background.persistent""#,
        );
        assert_eq!(
            problem(&text),
            (
                format!("/contributes/{list}"),
                ManifestProblem::CapabilityMissing
            )
        );
    }
    // The other way round is no problem: a capability may be declared and not used.
    assert!(read(&manifest("", "", "")).contributions().is_empty());
}

#[test]
fn a_contribution_without_texts_is_refused() {
    let texts = r#""texts":{"en":"texts/en.json","pt-BR":"texts/pt-br.json"},"#;
    assert_eq!(
        problem(&replaced(&full(), texts, "")),
        ("/texts".into(), ManifestProblem::TextMissing)
    );
    // Without a contribution they are not needed.
    assert!(parse(replaced(&manifest("", "", ""), texts, "").as_bytes()).is_ok());
}

/// The texts the host shows for `text`'s contributions from these tables.
fn shown(text: &str, en: &str, pt_br: Option<&str>) -> Result<Vec<(String, Shown)>, ApiError> {
    let texts = Texts::parse(en.as_bytes(), pt_br.map(str::as_bytes)).unwrap();
    let shown = read(text).shown(&texts)?;
    Ok(shown
        .into_iter()
        .map(|(name, shown)| (name.as_str().into(), shown))
        .collect())
}

#[test]
fn the_host_shows_a_contribution_in_the_persons_language() {
    let both = shown(&full(), EN, Some(PT_BR)).unwrap();
    let names: Vec<&str> = both.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["agents", "conversation", "status"]);
    let (_, conversation) = &both[1];
    assert_eq!(conversation.title().get(Locale::En), "Conversation");
    assert_eq!(conversation.title().get(Locale::PtBr), "Conversa");
    let sentence = conversation.description().unwrap();
    assert_eq!(sentence.get(Locale::PtBr), "Mostra uma conversa.");
    assert_eq!(conversation.text(), None);
    let (_, status) = &both[2];
    assert_eq!(status.text().unwrap().get(Locale::PtBr), "Parado");
    // Without a pt-BR table, English.
    let english = shown(&full(), EN, None).unwrap();
    assert_eq!(english[0].1.title().get(Locale::PtBr), "Agents");
    assert_eq!(english[0].1.title().pt_br(), None);
    // Nothing contributed, nothing shown.
    assert!(shown(&manifest("", "", ""), EN, None).unwrap().is_empty());
}

fn in_table(locale: Locale, key: &str, problem: ManifestProblem) -> ApiError {
    ApiError::Texts {
        locale,
        path: Pointer::root().key("texts").key(key),
        problem,
    }
}

#[test]
fn a_title_that_names_the_host_is_refused() {
    for title in ["GeppIO", "Notes for geppio", "gepplabs chat"] {
        let en = replaced(EN, r#""Agents""#, &format!(r#""{title}""#));
        assert_eq!(
            shown(&full(), &en, Some(PT_BR)).unwrap_err(),
            in_table(Locale::En, "agents.title", ManifestProblem::Reserved)
        );
    }
    let pt_br = replaced(PT_BR, r#""Conversa""#, r#""Conversa do GeppIO""#);
    assert_eq!(
        shown(&full(), EN, Some(&pt_br)).unwrap_err(),
        in_table(
            Locale::PtBr,
            "conversation.title",
            ManifestProblem::Reserved
        )
    );
    // A description may: it is shown beside the plugin's name.
    let en = replaced(EN, "Shows one conversation.", "Shows it inside GeppIO.");
    assert!(shown(&full(), &en, Some(PT_BR)).is_ok());
}

#[test]
fn a_status_text_that_names_the_host_is_refused() {
    let reserved = |locale| in_table(locale, "status.idle", ManifestProblem::Reserved);
    let en = replaced(EN, r#""Idle""#, r#""GeppIO: idle""#);
    assert_eq!(
        shown(&full(), &en, Some(PT_BR)).unwrap_err(),
        reserved(Locale::En)
    );
    let pt_br = replaced(PT_BR, r#""Parado""#, r#""Parado (gepplabs)""#);
    assert_eq!(
        shown(&full(), EN, Some(&pt_br)).unwrap_err(),
        reserved(Locale::PtBr)
    );
}

#[test]
fn a_description_and_a_status_text_keep_the_display_rules_too() {
    // Each of them reads in the table: it is a text a plugin may draw in its own area.
    for (text, key) in [
        ("Shows one conversation.", "conversation.description"),
        ("Idle", "status.idle"),
    ] {
        for (other, problem) in [
            (format!("\u{201c}{text}\u{201d}"), TextProblem::Character),
            (format!(r"{text}\nand more"), TextProblem::Character),
            (format!("{text} "), TextProblem::Edge),
        ] {
            let en = replaced(EN, text, &other);
            assert_eq!(
                shown(&full(), &en, Some(PT_BR)).unwrap_err(),
                in_table(Locale::En, key, ManifestProblem::Text(problem)),
                "{other:?}"
            );
        }
    }
}

#[test]
fn a_title_with_a_host_quotation_mark_is_refused() {
    let character = ManifestProblem::Text(TextProblem::Character);
    for refused in ["\u{201c}Agents\u{201d}", "Agents\u{200d}", "Age\u{ab}nts"] {
        let en = replaced(EN, r#""Agents""#, &format!(r#""{refused}""#));
        // The table reads: these are texts a plugin may draw in its own area.
        assert_eq!(
            shown(&full(), &en, Some(PT_BR)).unwrap_err(),
            in_table(Locale::En, "agents.title", character)
        );
    }
}

#[test]
fn what_the_host_shows_ends_at_its_limit() {
    for (text, key, limit) in [
        ("Agents", "agents.title", limits::NAME_UNITS),
        (
            "Shows one conversation.",
            "conversation.description",
            limits::PURPOSE_UNITS,
        ),
        ("Idle", "status.idle", limits::NAME_UNITS),
    ] {
        let en = |units: usize| replaced(EN, text, &"a".repeat(units));
        assert!(shown(&full(), &en(limit), Some(PT_BR)).is_ok(), "{key}");
        assert_eq!(
            shown(&full(), &en(limit + 1), Some(PT_BR)).unwrap_err(),
            in_table(Locale::En, key, ManifestProblem::Text(TextProblem::TooLong))
        );
    }
}

/// The rule a title and a status text keep, asked of a text that stands in their place later:
/// the value a status item shows.
#[test]
fn a_label_keeps_the_same_rule_wherever_it_comes_from() {
    let longest = "a".repeat(limits::NAME_UNITS);
    for good in ["Idle", "3 agents running", &longest] {
        assert_eq!(check_label(good), Ok(()), "{good:?}");
    }
    let text = |problem| Err(ManifestProblem::Text(problem));
    let longer = "a".repeat(limits::NAME_UNITS + 1);
    for (bad, refused) in [
        ("", text(TextProblem::Empty)),
        (&longer, text(TextProblem::TooLong)),
        ("two\nlines", text(TextProblem::Character)),
        ("\u{201c}Idle\u{201d}", text(TextProblem::Character)),
        (" Idle", text(TextProblem::Edge)),
        ("geppIO needs you", Err(ManifestProblem::Reserved)),
    ] {
        assert_eq!(check_label(bad), refused, "{bad:?}");
    }
}

#[test]
fn a_key_no_table_has_is_named_by_its_place() {
    for (key, path) in [
        ("agents.title", "/contributes/panels/0/title"),
        ("conversation.title", "/contributes/widgets/0/title"),
        (
            "conversation.description",
            "/contributes/widgets/0/description",
        ),
        ("status.title", "/contributes/statusItems/0/title"),
        ("status.idle", "/contributes/statusItems/0/text"),
    ] {
        let other = |table: &str| replaced(table, &format!(r#""{key}""#), r#""other""#);
        match shown(&full(), &other(EN), Some(&other(PT_BR))) {
            Err(ApiError::Manifest { path: at, problem }) => {
                assert_eq!((at.as_str(), problem), (path, ManifestProblem::TextMissing));
            }
            result => panic!("{key}: {result:?}"),
        }
    }
}
