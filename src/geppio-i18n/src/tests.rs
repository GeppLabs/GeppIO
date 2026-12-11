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
fn numbers_are_grouped_in_threes_as_each_language_writes_them() {
    let both = |n: u64| (number(Locale::En, n), number(Locale::PtBr, n));
    let pair = |en: &str, pt: &str| (en.to_owned(), pt.to_owned());
    assert_eq!(both(0), pair("0", "0"));
    assert_eq!(both(999), pair("999", "999"));
    assert_eq!(both(1_000), pair("1,000", "1.000"));
    assert_eq!(both(100_000), pair("100,000", "100.000"));
    assert_eq!(both(1_000_000), pair("1,000,000", "1.000.000"));
    assert_eq!(both(12_345), pair("12,345", "12.345"));
    assert_eq!(
        both(u64::MAX),
        pair("18,446,744,073,709,551,615", "18.446.744.073.709.551.615")
    );
}

#[test]
fn a_grouped_count_renders_in_the_language_of_its_text() {
    let (one, other) = (Msg::ExplorerListingOne, Msg::ExplorerListingOther);
    let many = Text::count_grouped(100_000, one, other);
    assert_eq!(many.args(), &[TextArg::Number(100_000)]);
    let filled = |locale, n: &str| format(locale, other, &[n]);
    assert_eq!(many.render(Locale::En), filled(Locale::En, "100,000"));
    assert_eq!(many.render(Locale::PtBr), filled(Locale::PtBr, "100.000"));
    assert_eq!(Text::count_grouped(1, one, other).msg(), one);
    assert_eq!(TextArg::grouped(1_000).render(Locale::PtBr), "1.000");
    // A plain count stays as written.
    assert_eq!(
        Text::count(1_000, one, other).render(Locale::En),
        filled(Locale::En, "1000")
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
