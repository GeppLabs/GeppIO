//! Who a plugin is to the host: an installation, the pair (publisher, plugin id) the contract
//! defines plus an id the host gives each installation. Grants, advanced modes and activity
//! bind to an installation. A plugin never names an installation: the host stamps it on every
//! request from the instance it created.
//!
//! **Installing again.** The host may give a plugin installed again the installation id it
//! had before, so that the plugin's own data (keyed by that id) comes back. Its grants and its
//! advanced mode never come back: an uninstall ends them
//! ([`GrantStore::uninstall`](crate::GrantStore::uninstall)), and a load keeps only what
//! concerns the plugins that were installed before the start
//! ([`GrantStore::retain_installed`](crate::GrantStore::retain_installed)), so what an
//! interrupted uninstall left is dropped at the next start. A plugin installed again,
//! including one loaded from a folder with the id of an uninstalled one, therefore starts with
//! no grant and its advanced mode off; the person grants again.

use core::fmt;

use geppio_plugin_api::PluginRef;

use crate::error::HostError;

/// The id the host gives one installation of a plugin: 128 bits, written as 32 lowercase
/// hexadecimal digits. Made by the host (its installer, from a random source it injects);
/// never derived from anything a plugin wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstallationId([u8; 16]);

impl InstallationId {
    /// The id made of these 16 bytes.
    pub fn from_bytes(bytes: [u8; 16]) -> InstallationId {
        InstallationId(bytes)
    }

    /// Reads 32 lowercase hexadecimal digits; any other spelling is refused.
    pub fn parse(text: &str) -> Result<InstallationId, HostError> {
        let digits = text.as_bytes();
        if digits.len() != 32 {
            return Err(HostError::InstallationId);
        }
        let mut out = [0u8; 16];
        for (slot, pair) in out.iter_mut().zip(digits.chunks(2)) {
            let high = hex(pair.first().copied())?;
            let low = hex(pair.get(1).copied())?;
            *slot = (high << 4) | low;
        }
        Ok(InstallationId(out))
    }

    /// The 16 bytes.
    pub fn bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

fn hex(digit: Option<u8>) -> Result<u8, HostError> {
    match digit {
        Some(d @ b'0'..=b'9') => Ok(d - b'0'),
        Some(d @ b'a'..=b'f') => Ok(d - b'a' + 10),
        _ => Err(HostError::InstallationId),
    }
}

impl fmt::Display for InstallationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// One installation of a plugin: the plugin (publisher and id, as the host established them)
/// and the installation's id. Two installations of the same plugin are two installations.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Installation {
    plugin: PluginRef,
    id: InstallationId,
}

impl Installation {
    /// The installation `id` of `plugin`.
    pub fn new(plugin: PluginRef, id: InstallationId) -> Installation {
        Installation { plugin, id }
    }

    /// The plugin: its publisher and id.
    pub fn plugin(&self) -> &PluginRef {
        &self.plugin
    }

    /// The installation's id.
    pub fn id(&self) -> InstallationId {
        self.id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installation_id_has_one_spelling() {
        let text = "00112233445566778899aabbccddeeff";
        let id = InstallationId::parse(text).unwrap();
        assert_eq!(id.to_string(), text);
        assert_eq!(id.bytes()[15], 0xff);
        for refused in [
            "",
            "00112233445566778899aabbccddeef",
            "00112233445566778899aabbccddeeff0",
            "00112233445566778899AABBCCDDEEFF",
            "00112233445566778899aabbccddeefg",
            "0x112233445566778899aabbccddeeff",
            " 0112233445566778899aabbccddeeff",
            "00112233445566778899aabbccddee\u{e9}",
        ] {
            assert_eq!(
                InstallationId::parse(refused),
                Err(HostError::InstallationId),
                "{refused:?}"
            );
        }
    }
}
