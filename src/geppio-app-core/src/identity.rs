//! Identities: fresh random ids for new records, and the automation id form of a model id.

/// An identity for a new record, random enough to be its own (a bar is `bar:<uuid>`). It comes
/// from the clock and the hasher's seed: never for what somebody must not guess, which is
/// `geppio_platform::random`.
pub fn uuid() -> String {
    use std::hash::{BuildHasher, Hasher};
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(nanos);
    let a = h.finish();
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(a ^ 0x9e37_79b9_7f4a_7c15);
    let b = h.finish();
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        (a >> 32) as u32,
        (a >> 16) as u16,
        a as u16 & 0x0fff,
        ((b >> 48) as u16 & 0x3fff) | 0x8000,
        b & 0xffff_ffff_ffff
    )
}

/// A model id (a bar, view or widget type id) as words of an automation id
/// ([`geppui::automation::id_part`]): `bar:1f0c-…` becomes `bar-1f0c-…`.
pub fn kebab(id: &str) -> String {
    geppui::automation::id_part(id)
}

#[cfg(test)]
mod tests {
    use super::{kebab, uuid};

    #[test]
    fn model_ids_become_automation_words() {
        assert_eq!(kebab("home"), "home");
        assert_eq!(kebab("host:file-explorer"), "host-file-explorer");
        assert_eq!(
            kebab("plugin:geppio.workspace-essentials:notes"),
            "plugin-geppio-workspace-essentials-notes"
        );
        let bar = kebab(&format!("bar:{}", uuid()));
        assert!(bar.split('-').all(|w| {
            !w.is_empty()
                && w.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        }));
    }
}
