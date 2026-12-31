//! Who adds something to a window: GeppIO itself, or one installation of a plugin. The lists of
//! what the window can show ([`crate::surfaces`]) and of what its status bar shows
//! ([`crate::status`]) name their contributors by it.
use geppio_core::digest::{Sha256, hex};
use geppio_core::workbench::registry::PLUGIN_TYPE;
use geppio_plugin_api::SurfaceName;
use geppio_plugin_host::{Installation, InstallationId};

#[cfg(test)]
mod tests;

/// What the hash of an owner's mark starts with, so that no other name made of an installation is
/// the same.
const DOMAIN: &str = "geppio-plugin-widget";
/// What the hash of the mark itself starts with, for the ids of elements.
const ELEMENT: &str = "geppio-plugin-element";

/// Who contributed something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Contributor {
    /// GeppIO itself.
    BuiltIn,
    /// A plugin, by its installation.
    Plugin(Owner),
}

/// The installation of a plugin, as the owner of what it contributes to a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Owner {
    installation: InstallationId,
    /// Half of the hash of the whole identity: publisher, plugin id and installation id.
    mark: [u8; 16],
}

/// Half of the hash of `parts`, none of which can have the byte that ends each.
pub(crate) fn half_hash(parts: &[&[u8]]) -> [u8; 16] {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
        hash.update(&[0]);
    }
    let mut half = [0; 16];
    for (own, byte) in half.iter_mut().zip(hash.finish()) {
        *own = byte;
    }
    half
}

impl Owner {
    pub fn of(installation: &Installation) -> Self {
        let plugin = installation.plugin();
        let mark = half_hash(&[
            DOMAIN.as_bytes(),
            plugin.publisher.to_string().as_bytes(),
            plugin.id.to_string().as_bytes(),
            installation.id().to_string().as_bytes(),
        ]);
        Self {
            installation: installation.id(),
            mark,
        }
    }

    pub fn installation(&self) -> InstallationId {
        self.installation
    }

    /// The end of the id of an element that a window draws for this installation.
    ///
    /// What a window keeps for an element, such as a press that has not ended, the focus and an
    /// open tooltip, goes by its id. An update can bring another publisher's plugin to the same
    /// installation: it has another id here, and takes none of them over. Assistive technology can
    /// read the id, so it is not the mark that the layout has.
    pub(crate) fn element(&self) -> String {
        let mark = hex(&self.mark);
        hex(&half_hash(&[ELEMENT.as_bytes(), mark.as_bytes()]))
    }

    /// The type that the layout stores for this installation's widget `name`.
    ///
    /// Nothing else makes it. It is compared, never read back into an identity, and never logged or
    /// shown as a text. The layout of this computer has it, and no composition saved here goes to
    /// another computer with it; one that came from a file goes out again as it came, whatever
    /// names it has. Another publisher's plugin gets another one even with the ids of this one.
    pub(crate) fn widget_type(&self, name: &str) -> String {
        format!("{PLUGIN_TYPE}{}:{name}", hex(&self.mark))
    }

    /// Whether `type_id`, which a layout stores, is of a widget of this installation, whatever the
    /// installation declares now. It is compared with what this one's types begin with.
    pub fn has_type(&self, type_id: &str) -> bool {
        type_id.starts_with(&self.widget_type(""))
    }

    /// Whether `type_id`, which a layout stores, is of this installation's widget `name`.
    pub fn is_type(&self, name: &SurfaceName, type_id: &str) -> bool {
        type_id == self.widget_type(name.as_str())
    }
}
