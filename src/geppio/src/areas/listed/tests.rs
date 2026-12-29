use std::sync::Arc;

use geppio_core::workbench::registry::plugin_may_declare;
use geppio_plugin_api::{DataPath, PluginId, PluginRef, Publisher, manifest};
use geppio_plugin_host::{Installation, InstallationId};
use serde_json::{Value, json};

use super::*;
use crate::catalog_category;

/// The files of a plugin with one widget, `category` and `sizes` as it declares them, whose title
/// is `title`; `None` when they are refused.
fn files(title: &'static str, category: Category, sizes: &Value) -> Option<Files> {
    let id = "acme.notes";
    let widget = json!({
        "name": "board", "title": "board.title", "description": "board.description",
        "category": category.name(), "sizes": sizes,
        "regions": ["bottom", "main", "sidebar"],
    });
    let text = json!({
        "kind": "geppio-plugin", "version": 1, "api": "1.1", "id": id,
        "name": {"en": "Notes", "pt-BR": "Notas"}, "pluginVersion": "1.0.0",
        "entry": "main.js", "activation": "onDemand", "texts": {"en": "texts/en.json"},
        "capabilities": [{"name": "ui.widget", "purpose": {"en": "Shows what it has."}}],
        "exposes": [], "consumes": [], "contributes": {"widgets": [widget]},
    });
    let manifest = manifest::parse(text.to_string().as_bytes()).expect("a manifest of the tests");
    let plugin = PluginRef {
        publisher: Publisher::Local,
        id: PluginId::parse(id).expect("an id of the tests"),
    };
    let installation = Installation::new(plugin, InstallationId::from_bytes([1; 16]));
    let read = move |_: &DataPath| {
        let texts = json!({"board.title": title, "board.description": "What is to be done."});
        let table = json!({"kind": "geppio-plugin-texts", "version": 1, "texts": texts});
        Some(table.to_string().into_bytes())
    };
    Files::of(0, (&installation, &manifest), Arc::new(read))
}

fn square(side: u32) -> Value {
    json!({"width": side, "height": side})
}

/// Whatever a manifest may say of a widget, a layout that has it opens at the next start, before
/// its plugin is known.
#[test]
fn a_layout_keeps_any_widget_that_a_manifest_declares() {
    let (least, most) = (square(1), square(4_096));
    let sizes = [
        json!({"min": least, "default": least}),
        json!({"min": least, "default": most}),
        json!({"min": most, "default": most}),
    ];
    for category in Category::ALL {
        for sizes in &sizes {
            let files = files("Board", *category, sizes).expect("they are its files");
            let mut listed = files.lists(Locale::En);
            let own = listed.next().expect("its widget");
            assert!(listed.next().is_none());
            let declared = &own.widget.declared;
            assert!(plugin_may_declare(declared), "{category:?} {sizes}");
            assert_eq!(declared.constraint.regions.len(), Region::ALL.len());
            assert_eq!(declared.title, "Board".to_owned().into());
            assert_eq!(own.id.contributor(), own.surface().id.contributor());
            assert_eq!(
                own.surface().plugin().map(|plugin| &**plugin),
                Some("Notes")
            );
        }
    }
}

#[test]
fn each_category_is_one_of_the_catalog() {
    let all: Vec<_> = Category::ALL.iter().map(|own| category(*own)).collect();
    for (n, msg) in all.iter().enumerate() {
        assert!(!all[..n].contains(msg), "{msg:?}");
        assert_ne!(
            catalog_category::key(Some(*msg)),
            msg.id(),
            "it is known there"
        );
    }
}

/// A title that would pass for GeppIO's is refused with all that the plugin has.
#[test]
fn no_widget_is_called_as_the_application_is() {
    let size = square(300);
    let sizes = json!({"min": size, "default": size});
    assert!(files("GeppIO", Category::Notes, &sizes).is_none());
    assert!(files("Board", Category::Notes, &sizes).is_some());
}
