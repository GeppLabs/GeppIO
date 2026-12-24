use super::*;

#[test]
fn every_icon_is_found_by_its_name_and_no_other() {
    assert_eq!(Icon::ALL.len(), 27);
    let names: alloc::vec::Vec<&str> = Icon::ALL.iter().map(|icon| icon.name()).collect();
    assert!(names.is_sorted_by(|a, b| a < b), "{names:?}");
    for icon in Icon::ALL.iter().copied() {
        assert_eq!(Icon::parse(icon.name()), Some(icon));
    }
    for other in ["", "List", "list ", "lists", "x-mark", "arrow-path"] {
        assert_eq!(Icon::parse(other), None, "{other:?}");
    }
}

#[test]
fn a_reserved_icon_is_no_icon_yet() {
    assert!(RESERVED_ICONS.is_sorted_by(|a, b| a < b));
    for name in RESERVED_ICONS {
        assert_eq!(Icon::parse(name), None, "{name}");
    }
}
