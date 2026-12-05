//! Embedded GeppUI assets: Heroicons v2.2.0 24/outline icons with stroke width 1.8
//! (MIT, see docs/legal/heroicons-LICENSE.txt).
use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        /// Every embedded icon name.
        pub const ICON_NAMES: &[&str] = &[$($name),*];
        fn icon_bytes(name: &str) -> Option<&'static [u8]> {
            match name {
                $($name => Some(include_bytes!(concat!("../assets/icons/", $name, ".svg"))),)*
                _ => None,
            }
        }
    };
}

icons!(
    "adjustments-horizontal",
    "archive-box",
    "arrow-down-tray",
    "arrow-path",
    "arrows-pointing-in",
    "arrows-pointing-out",
    "bell",
    "calendar-days",
    "chart-bar",
    "chat-bubble-left-right",
    "check",
    "chevron-down",
    "chevron-right",
    "clipboard-document-list",
    "clipboard-document",
    "clock",
    "code-bracket",
    "cog-6-tooth",
    "command-line",
    "cube",
    "document-arrow-down",
    "document-chart-bar",
    "document-duplicate",
    "document-magnifying-glass",
    "document-plus",
    "document-text",
    "document",
    "ellipsis-horizontal",
    "folder-open",
    "folder-plus",
    "folder",
    "funnel",
    "home",
    "information-circle",
    "link",
    "magnifying-glass",
    "minus",
    "moon",
    "pencil-square",
    "photo",
    "plus",
    "queue-list",
    "rectangle-stack",
    "squares-2x2",
    "star",
    "stop",
    "sun",
    "swatch",
    "x-mark",
);

/// Serves `icons/<name>.svg`. Hosts can chain it after their own assets.
#[derive(Clone, Copy, Debug, Default)]
pub struct GeppuiAssets;

impl GeppuiAssets {
    /// The SVG bytes for an `icons/<name>.svg` path, or `None` when no such icon is embedded.
    pub fn get(path: &str) -> Option<&'static [u8]> {
        path.strip_prefix("icons/")
            .and_then(|rest| rest.strip_suffix(".svg"))
            .and_then(icon_bytes)
    }
    /// Every embedded `icons/<name>.svg` path that starts with `prefix`.
    pub fn list(prefix: &str) -> Vec<SharedString> {
        ICON_NAMES
            .iter()
            .map(|name| SharedString::from(format!("icons/{name}.svg")))
            .filter(|path| path.starts_with(prefix))
            .collect()
    }
}

impl AssetSource for GeppuiAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(Self::get(path).map(Cow::Borrowed))
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Self::list(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_a_stroked_svg() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons");
        let mut files: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| {
                e.unwrap()
                    .file_name()
                    .to_string_lossy()
                    .trim_end_matches(".svg")
                    .to_string()
            })
            .collect();
        files.sort();
        let mut names: Vec<String> = ICON_NAMES.iter().map(|n| n.to_string()).collect();
        names.sort();
        assert_eq!(files, names);
        for name in ICON_NAMES {
            let svg = std::str::from_utf8(GeppuiAssets::get(&format!("icons/{name}.svg")).unwrap())
                .unwrap();
            assert!(
                svg.starts_with("<svg") && svg.contains("stroke-width=\"1.8\""),
                "{name}"
            );
        }
        assert!(GeppuiAssets::get("icons/missing.svg").is_none());
        assert!(GeppuiAssets::get("other/bell.svg").is_none());
    }
}
