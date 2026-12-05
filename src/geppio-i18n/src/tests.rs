use std::collections::HashSet;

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
fn the_reverse_lookup_finds_pt_br_texts_only() {
    assert_eq!(from_pt_br("Fechar"), Some(Msg::CommonClose));
    assert_eq!(from_pt_br("Configurações"), Some(Msg::SettingsTitle));
    assert_eq!(from_pt_br("Close"), None);
    assert_eq!(from_pt_br("Texto que não existe"), None);
    assert_eq!(from_pt_br(""), None);
}

#[test]
fn pt_br_texts_are_unique_while_the_reverse_lookup_exists() {
    let mut seen = HashSet::new();
    for msg in Msg::ALL {
        assert!(seen.insert(text(Locale::PtBr, msg)), "{}", msg.id());
        assert_eq!(from_pt_br(text(Locale::PtBr, msg)), Some(msg));
    }
}
