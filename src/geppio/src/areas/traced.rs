//! What the test build says of the areas (`docs/development/testing.md`, "Automation channel"):
//! which widgets are listed, where each area is and whose tree it shows. Names that the plugins'
//! manifests give and counts, never what an area holds.

use geppio_plugin_host::broker::Placement;
use geppio_plugin_ui::Run;
use serde_json::{Value, json};

use super::Areas;
use super::record::Area;

impl Areas {
    pub(crate) fn traced(&self) -> Value {
        let listed = self.listed().iter().map(|own| own.key.1.as_str());
        let owners = self.owners.values();
        let areas = owners.clone().flat_map(|owner| &owner.areas);
        let areas = areas.map(|(surface, area)| {
            json!({
                "surface": surface.as_str(),
                "at": placed(area.wanted),
                "told": placed(area.told),
                "shows": shows(area),
            })
        });
        json!({
            "listed": listed.collect::<Vec<_>>(),
            "areas": areas.collect::<Vec<_>>(),
            "locked": self.locked,
            // A file is being read, or a tree prepared: what shows is about to change.
            "busy": self.under.is_some() || owners.into_iter().any(|own| own.awaited || own.reading),
        })
    }
}

fn placed(at: Placement) -> &'static str {
    match at {
        Placement::Shown => "shown",
        Placement::Kept => "kept",
        Placement::Hidden => "hidden",
        Placement::Closed => "closed",
    }
}

/// Whose tree is on screen: the plugin's, that of its view file, or none.
fn shows(area: &Area) -> &'static str {
    match &area.latest {
        Some(latest) if area.shown == area.came => {
            if latest.run.number == Run::FILE.number {
                "file"
            } else {
                "plugin"
            }
        }
        Some(_) => "prepares",
        None => "nothing",
    }
}
