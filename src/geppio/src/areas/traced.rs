//! What the test build says of the areas (`docs/development/testing.md`, "Automation channel"):
//! which widgets are listed, where each area is and whose tree it shows. Names that the plugins'
//! manifests give and counts, never what an area holds.

use geppio_plugin_host::broker::Placement;
use geppio_plugin_ui::Run;
use serde_json::{Value, json};

use super::record::Area;
use super::{Areas, Why};

impl Areas {
    pub(crate) fn traced(&self) -> Value {
        let listed = self.listed().iter().map(|own| own.key.1.as_str());
        let owners = self.owners.values();
        let areas = self.owners.iter().flat_map(|(of, owner)| {
            let own = owner.areas.iter();
            own.map(|(surface, area)| ((*of, surface.clone()), area))
        });
        let areas = areas.map(|(key, area)| {
            json!({
                "surface": key.1.as_str(),
                "at": placed(area.wanted),
                "told": placed(area.told),
                "shows": match self.place(&key) {
                    Err(why) if why != Why::Loading => "reason",
                    _ => shows(area),
                },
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

/// Whose tree is on screen where no reason is: the plugin's, that of its view file, or none.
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
