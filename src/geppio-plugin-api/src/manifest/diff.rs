//! What changes between two versions of a plugin's manifest, item by item: the broker keeps a
//! grant across an update only for an item that is kept, never for one that is widened, and
//! decides itself what a changed purpose means for a grant.

use alloc::vec::Vec;

use super::Manifest;
use crate::capability::Capability;
use crate::endpoint::EndpointKey;
use crate::id::PluginRef;
use crate::scope::ProgramName;

/// An item a manifest declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A capability declaration.
    Capability(Capability),
    /// An exposure.
    Exposure(EndpointKey),
    /// A consumption of a provider's endpoint.
    Consumption(PluginRef, EndpointKey),
    /// A program that the scope of `programs.run` names.
    Program(ProgramName),
}

/// The items of an update. Every item of either manifest is in exactly one of `kept`,
/// `widened`, `added` and `removed`; an item in both whose purpose changed is also in
/// `purpose_changed`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diff {
    /// In both, the new one no wider: a capability whose new scope is within the old one or whose
    /// scope the person allows one by one, an exposure still protected or newly protected, a
    /// consumption, a program.
    pub kept: Vec<Item>,
    /// In both, the new one wider: a scope not within the old one, an exposure no longer
    /// protected.
    pub widened: Vec<Item>,
    /// Only in the new manifest.
    pub added: Vec<Item>,
    /// Only in the old manifest.
    pub removed: Vec<Item>,
    /// In both, with another purpose (in any language): what the person was told the item is
    /// for changed. Each entry is that one item by its full key (a capability by name, an
    /// exposure by kind, name and version, a consumption by provider and endpoint), so the
    /// broker can ask again for that item alone and keep the rest; it reads the new purpose
    /// from `new` ([`Manifest::declaration`], [`Manifest::exposure`],
    /// [`Manifest::consumption`]). An item whose key changed is removed and added instead.
    /// What a changed purpose means for a grant is the broker's decision.
    ///
    /// A program is here too when its variables changed: they are in the same question.
    pub purpose_changed: Vec<Item>,
}

/// The items of `new` against `old`: kept, widened, added and purpose-changed in `new`'s
/// order, removed in `old`'s. The name, the activation, the text files and the contributions
/// are not items: they grant nothing. A contribution allows nothing beyond the capability of
/// its kind, whose declaration is compared; a later kind that does more than its capability
/// says needs a capability of its own or a place here.
pub fn diff(old: &Manifest, new: &Manifest) -> Diff {
    let mut out = Diff::default();
    for declaration in &new.declarations {
        let item = Item::Capability(declaration.capability);
        let Some(before) = old.declaration(declaration.capability) else {
            out.added.push(item);
            continue;
        };
        if before.purpose != declaration.purpose {
            out.purpose_changed.push(item.clone());
        }
        let narrower = match (&declaration.scope, &before.scope) {
            // What it names is compared below, each by itself.
            _ if declaration.capability.one_by_one() => true,
            (None, None) => true,
            (Some(now), Some(then)) => now.within(then),
            _ => false,
        };
        if narrower {
            out.kept.push(item);
        } else {
            out.widened.push(item);
        }
    }
    for declaration in &old.declarations {
        if new.declaration(declaration.capability).is_none() {
            out.removed.push(Item::Capability(declaration.capability));
        }
    }
    for program in new.programs() {
        let item = Item::Program(program.name().clone());
        let Some(before) = old.program(program.name()) else {
            out.added.push(item);
            continue;
        };
        if before != program {
            out.purpose_changed.push(item.clone());
        }
        out.kept.push(item);
    }
    for program in old.programs() {
        if new.program(program.name()).is_none() {
            out.removed.push(Item::Program(program.name().clone()));
        }
    }
    for exposure in &new.exposures {
        let item = Item::Exposure(exposure.key.clone());
        let Some(before) = old.exposure(&exposure.key) else {
            out.added.push(item);
            continue;
        };
        if before.purpose != exposure.purpose {
            out.purpose_changed.push(item.clone());
        }
        if before.protected && !exposure.protected {
            out.widened.push(item);
        } else {
            out.kept.push(item);
        }
    }
    for exposure in &old.exposures {
        if new.exposure(&exposure.key).is_none() {
            out.removed.push(Item::Exposure(exposure.key.clone()));
        }
    }
    for consumption in &new.consumptions {
        let item = Item::Consumption(consumption.provider.clone(), consumption.key.clone());
        let Some(before) = old.consumption(&consumption.provider, &consumption.key) else {
            out.added.push(item);
            continue;
        };
        if before.purpose != consumption.purpose {
            out.purpose_changed.push(item.clone());
        }
        out.kept.push(item);
    }
    for consumption in &old.consumptions {
        if new
            .consumption(&consumption.provider, &consumption.key)
            .is_none()
        {
            let item = Item::Consumption(consumption.provider.clone(), consumption.key.clone());
            out.removed.push(item);
        }
    }
    out
}
