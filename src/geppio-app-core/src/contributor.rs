//! Who adds something to a window: GeppIO itself, or one installation of a plugin. The lists of
//! what the window can show ([`crate::surfaces`]) name their contributors by it.
use geppio_core::digest::{Sha256, hex};
use geppio_core::workbench::registry::PLUGIN_TYPE;
use geppio_plugin_host::Installation;

#[cfg(test)]
mod tests;

/// What the hash of an owner's mark starts with, so that no other name made of an installation is
/// the same.
const DOMAIN: &str = "geppio-plugin-widget";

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
    /// Half of the hash of the whole identity: publisher, plugin id and installation id.
    mark: [u8; 16],
}

impl Owner {
    pub fn of(installation: &Installation) -> Self {
        let plugin = installation.plugin();
        let mut hash = Sha256::new();
        for part in [
            DOMAIN,
            &plugin.publisher.to_string(),
            &plugin.id.to_string(),
            &installation.id().to_string(),
        ] {
            // None of them can have the byte that ends each.
            hash.update(part.as_bytes());
            hash.update(&[0]);
        }
        let mut mark = [0; 16];
        for (own, byte) in mark.iter_mut().zip(hash.finish()) {
            *own = byte;
        }
        Self { mark }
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
}
