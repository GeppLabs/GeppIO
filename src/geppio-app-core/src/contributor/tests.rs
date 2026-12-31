use geppio_plugin_api::{PluginId, PluginRef, Publisher, SurfaceName};
use geppio_plugin_host::{Installation, InstallationId};

use super::*;

const LOCAL: &str = "local";

/// The owner for the installation `number` of the plugin `id` of `publisher`.
fn owner(publisher: &str, id: &str, number: u8) -> Owner {
    let plugin = PluginRef {
        publisher: Publisher::parse(publisher).expect("a publisher"),
        id: PluginId::parse(id).expect("a plugin id"),
    };
    let installation = InstallationId::from_bytes([number; 16]);
    Owner::of(&Installation::new(plugin, installation))
}

/// The hash is SHA-256 of `geppio-plugin-widget`, the publisher, the plugin id and the 32 digits
/// of the installation id, each ended by a zero byte.
#[test]
fn the_name_in_the_layout_is_made_of_the_whole_identity() {
    let own = owner(LOCAL, "acme.notes", 1).widget_type("board");
    let whole = [
        "geppio-plugin-widget",
        LOCAL,
        "acme.notes",
        &"01".repeat(16),
        "",
    ];
    let hash = geppio_core::digest::sha256_hex(whole.join("\0").as_bytes());
    assert_eq!(own, format!("plugin:{}:board", &hash[..32]));
    // The same identity has the same name each time that GeppIO starts.
    assert_eq!(own, owner(LOCAL, "acme.notes", 1).widget_type("board"));
}

#[test]
fn two_identities_never_share_a_name() {
    let key = format!("key:{}", "ab".repeat(32));
    let owners = [
        owner(LOCAL, "acme.notes", 1),
        owner(LOCAL, "acme.notes", 2),
        owner(LOCAL, "acme.tasks", 1),
        // Another publisher's plugin with the ids of the first one.
        owner(&key, "acme.notes", 1),
    ];
    for (at, one) in owners.iter().enumerate() {
        for other in &owners[at + 1..] {
            assert_ne!(one, other);
            assert_ne!(one.widget_type("board"), other.widget_type("board"));
        }
        assert_ne!(one.widget_type("board"), one.widget_type("boards"));
    }
}

/// A layout may have a widget that its plugin does not declare any more: it is the plugin's still, and
/// no other's.
#[test]
fn a_type_of_the_layout_is_known_by_whose_it_is() {
    let key = format!("key:{}", "ab".repeat(32));
    let own = owner(LOCAL, "acme.notes", 1);
    let others = [
        owner(LOCAL, "acme.notes", 2),
        owner(LOCAL, "acme.tasks", 1),
        owner(&key, "acme.notes", 1),
    ];
    let board = SurfaceName::parse("board").expect("a name");
    let stored = own.widget_type("board");
    assert!(own.has_type(&stored) && own.is_type(&board, &stored));
    assert!(others.iter().all(|other| !other.has_type(&stored)));
    let gone = own.widget_type("boards");
    assert!(own.has_type(&gone) && !own.is_type(&board, &gone));
    for of_geppio in ["host:terminal", "plugin:board", ""] {
        assert!(!own.has_type(of_geppio), "{of_geppio}");
    }
}

/// An element's id goes to assistive technology: it is not the name that the layout has.
#[test]
fn an_element_has_a_name_of_its_own_for_each_identity() {
    let key = format!("key:{}", "ab".repeat(32));
    let (own, other) = (owner(LOCAL, "acme.notes", 1), owner(&key, "acme.notes", 1));
    assert_eq!(own.installation(), other.installation());
    assert_ne!(own.element(), other.element());
    let layout = own.widget_type("board");
    assert!(!layout.contains(&own.element()), "{layout}");
    assert_eq!(own.element().len(), 32);
}

/// The longest name leaves room in an id of 160 bytes for the views of the type.
#[test]
fn a_name_is_an_id_of_the_layout_and_tells_nothing_of_the_plugin() {
    let longest = "n".repeat(32);
    let name = owner(LOCAL, "acme.notes", 7).widget_type(&longest);
    assert_eq!(name.len(), 72);
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == ':' || c == '-';
    assert!(name.starts_with(PLUGIN_TYPE) && name.chars().all(allowed));
    assert!(!name.contains("acme") && !name.contains(&"07".repeat(16)));
}
