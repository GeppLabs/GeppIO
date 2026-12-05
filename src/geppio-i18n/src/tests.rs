use super::*;

#[test]
fn every_id_has_both_texts() {
    for msg in Msg::ALL {
        assert!(!text(Locale::En, msg).is_empty(), "{}", msg.id());
        assert!(!text(Locale::PtBr, msg).is_empty(), "{}", msg.id());
        assert_eq!(Msg::from_id(msg.id()), Some(msg));
    }
    assert_eq!(text(Locale::En, Msg::CommonClose), "Close");
    assert_eq!(text(Locale::PtBr, Msg::CommonClose), "Fechar");
    assert_eq!(Msg::CommonClose.id(), "common.close");
    assert_eq!(Msg::from_id("common.nothing"), None);
}

#[test]
fn ids_are_sorted_and_unique() {
    let ids: Vec<&str> = Msg::ALL.iter().map(|msg| msg.id()).collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(ids, sorted);
}

#[test]
fn lookup_returns_the_static_text_without_copying() {
    for msg in [Msg::CommonClose, Msg::SettingsTitle] {
        assert!(std::ptr::eq(
            text(Locale::En, msg),
            messages::EN[msg as usize]
        ));
        assert!(std::ptr::eq(
            text(Locale::PtBr, msg),
            messages::PT_BR[msg as usize]
        ));
    }
}

#[test]
fn placeholders_are_filled_in_one_pass() {
    assert_eq!(
        format(Locale::PtBr, Msg::CommonDeleteConfirmTitle, &["Foco"]),
        "Excluir Foco?"
    );
    assert_eq!(
        format(Locale::En, Msg::CommonDeleteConfirmTitle, &["Focus"]),
        "Delete Focus?"
    );
    assert_eq!(fill("{0} e {1}", &["{1}", "b"]), "{1} e b");
    assert_eq!(fill("{1}{0}", &["a", "b"]), "ba");
    assert_eq!(fill("{0} {0}", &["x"]), "x x");
}

#[test]
fn braces_that_open_no_placeholder_stay() {
    assert_eq!(fill("{x} {9} {", &["a"]), "{x} {9} {");
    assert_eq!(fill("{0", &["a"]), "{0");
    assert_eq!(fill("{}", &["a"]), "{}");
    assert_eq!(fill("plain", &[]), "plain");
    assert_eq!(fill("ação {0}", &["ü"]), "ação ü");
}

#[test]
fn a_text_renders_its_arguments_in_the_same_language() {
    let plain = Text::new(Msg::CommonClose);
    assert_eq!(plain.render(Locale::PtBr), "Fechar");
    assert_eq!(plain.render(Locale::En), "Close");
    assert_eq!(Text::from(Msg::CommonClose), plain);
    let named = Text::new(Msg::CommonDeleteConfirmTitle).arg("Foco");
    assert_eq!(named.render(Locale::PtBr), "Excluir Foco?");
    assert_eq!(named.render(Locale::En), "Delete Foco?");
    // A nested message follows the language of the text that holds it.
    let nested = Text::new(Msg::CommonDeleteConfirmTitle).arg(Msg::CommonClose);
    assert_eq!(nested.render(Locale::PtBr), "Excluir Fechar?");
    assert_eq!(nested.render(Locale::En), "Delete Close?");
    let built = Text::with(Msg::CommonDeleteConfirmTitle, ["{0}"]);
    assert_eq!(built.render(Locale::En), "Delete {0}?");
    assert_eq!(built.msg(), Msg::CommonDeleteConfirmTitle);
    assert_eq!(built.args(), &[TextArg::Plain("{0}".to_owned())]);
    assert_eq!(
        Text::new(Msg::CommonDeleteConfirmTitle)
            .arg(12_usize)
            .render(Locale::En),
        "Delete 12?"
    );
}

#[test]
fn plural_forms_split_at_one() {
    let (one, other) = (Msg::CommonClose, Msg::CommonDeleteConfirmTitle);
    assert_eq!(plural(1, one, other), one);
    assert_eq!(plural(0, one, other), other);
    assert_eq!(plural(2, one, other), other);
    assert_eq!(Text::count(1, one, other), Text::new(one).arg(1_usize));
    assert_eq!(
        Text::count(3, one, other).render(Locale::PtBr),
        "Excluir 3?"
    );
}

#[test]
fn dates_follow_the_language() {
    let t = DateTime {
        year: 2026,
        month: 11,
        day: 29,
        hour: 21,
        minute: 15,
        second: 21,
    };
    assert_eq!(date_time(Locale::PtBr, t), "29/11/2026, 21:15:21");
    assert_eq!(date_time(Locale::En, t), "2026-11-29 21:15:21");
    let early = DateTime {
        year: 2027,
        month: 1,
        day: 2,
        hour: 3,
        minute: 4,
        second: 5,
    };
    assert_eq!(date_time(Locale::PtBr, early), "02/01/2027, 03:04:05");
    assert_eq!(date_time(Locale::En, early), "2027-01-02 03:04:05");
    assert_eq!(clock(9, 7), "09:07");
    assert_eq!(clock(21, 15), "21:15");
}
