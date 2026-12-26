use geppio_plugin_api::{PluginId, PluginRef, Publisher};
use geppio_plugin_host::{Installation, InstallationId};

use super::*;

/// The state of a window that has nothing.
struct Nothing;

fn owner(number: u8) -> Owner {
    owner_of("local", number)
}

fn owner_of(publisher: &str, number: u8) -> Owner {
    let plugin = PluginRef {
        publisher: Publisher::parse(publisher).expect("a publisher"),
        id: PluginId::parse("acme.notes").expect("a plugin id"),
    };
    let installation = InstallationId::from_bytes([number; 16]);
    Owner::of(&Installation::new(plugin, installation))
}

fn item(number: u8, title: &'static str) -> StatusItem<Nothing> {
    StatusItem::new(owner(number), "Notes", "bell", title, |_, _, _| {})
}

const fn own(side: Side) -> OwnItem<Nothing> {
    let draw = |_: &Nothing, _: &StatusFrame, _: &mut Vec<AnyElement>, _: &mut Context<Nothing>| {};
    OwnItem { side, draw }
}

static OWN: [OwnItem<Nothing>; 4] = [
    own(Side::End),
    own(Side::Start),
    own(Side::End),
    own(Side::Start),
];

/// The titles of the plugins' items, in their order.
fn titles(items: &StatusItems<Nothing>) -> Vec<&str> {
    let plugins = items.plugins().iter();
    plugins.map(|item| item.title().as_str()).collect()
}

#[test]
fn each_end_has_its_items_in_the_order_they_are_declared() {
    let items = StatusItems::new(&OWN);
    for (side, places) in [(Side::Start, [1, 3]), (Side::End, [0, 2])] {
        let shown: Vec<_> = items.own(side).collect();
        assert_eq!(shown.len(), places.len());
        for (item, at) in shown.into_iter().zip(places) {
            assert!(std::ptr::eq(item, &OWN[at]), "{side:?}");
        }
    }
    assert!(items.plugins().is_empty());
}

#[test]
fn the_plugins_items_are_made_again_in_the_order_given() {
    let mut items = StatusItems::new(&OWN);
    assert_eq!(items.set_plugins([item(1, "a"), item(2, "b")]), []);
    assert_eq!(titles(&items), ["a", "b"]);
    // The first one was updated: it is where it was.
    assert_eq!(items.set_plugins([item(1, "new a"), item(2, "b")]), []);
    assert_eq!(titles(&items), ["new a", "b"]);
    assert_eq!(items.set_plugins([item(2, "b")]), []);
    assert_eq!(titles(&items), ["b"]);
}

/// The texts of the plugins' items, in their order.
fn texts(items: &StatusItems<Nothing>) -> Vec<Option<&str>> {
    let plugins = items.plugins().iter();
    plugins
        .map(|item| item.text().map(SharedString::as_str))
        .collect()
}

#[test]
fn a_text_changes_in_an_item_that_has_one() {
    let mut items = StatusItems::new(&OWN);
    items.set_plugins([item(1, "a").with_text("1"), item(2, "b")]);
    assert!(items.set_text(owner(1), "2"));
    assert_eq!(texts(&items), [Some("2"), None]);
    // The same text, an item that is its icon alone, and one that is not here: nothing to draw.
    assert!(!items.set_text(owner(1), "2"));
    assert!(!items.set_text(owner(2), "2"));
    assert!(!items.set_text(owner(3), "2"));
    // Nor does the plugin that was updated away have a say.
    let before = owner_of(&format!("key:{}", "ab".repeat(32)), 1);
    assert!(!items.set_text(before, "3"));
    assert_eq!(texts(&items), [Some("2"), None]);
}

#[test]
fn an_item_leaves_alone() {
    let mut items = StatusItems::new(&OWN);
    items.set_plugins([item(1, "a"), item(2, "b"), item(3, "c")]);
    let before = owner_of(&format!("key:{}", "ab".repeat(32)), 2);
    assert!(!items.remove(before));
    assert!(items.remove(owner(2)) && !items.remove(owner(2)));
    assert_eq!(titles(&items), ["a", "c"]);
}

#[test]
fn a_plugin_has_one_item() {
    let mut items = StatusItems::new(&OWN);
    let refused = items.set_plugins([item(1, "a"), item(2, "b"), item(1, "another")]);
    assert_eq!(refused, [SecondItem { owner: owner(1) }]);
    assert_eq!(titles(&items), ["a", "b"]);
    // Nor do two identities have one each in one installation.
    let other = owner_of(&format!("key:{}", "ab".repeat(32)), 1);
    let twice = [
        item(1, "a"),
        StatusItem::new(other, "Notes", "bell", "b", |_, _, _| {}),
    ];
    assert_eq!(items.set_plugins(twice), [SecondItem { owner: other }]);
    let said = refused[0].to_string();
    assert_eq!(
        said,
        format!(
            "the installation `{}` has a status item already",
            "01".repeat(16)
        )
    );
}
