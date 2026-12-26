//! How a node looks: the theme's colour of each meaning, the glyph of each icon and the sizes of
//! texts. The sizes are CSS pixels at zoom 1, those of the application's own panels.

use geppio_plugin_api::icon::Icon;
use geppio_plugin_api::view::Color;
use geppio_plugin_api::view::kind::{ColorToken, TextVariant};
use geppui::{FontFamily, Metrics, Theme};
use gpui::{App, FontWeight, Hsla, Rgba, Window};

/// The look of the window an area is drawn in.
pub(crate) struct Look {
    pub(crate) theme: Theme,
    pub(crate) metrics: Metrics,
    /// The font of what is written with characters of one width.
    pub(crate) mono: FontFamily,
}

/// The size of an icon.
pub(crate) const ICON: f32 = 16.0;

/// How the text of a variant is drawn.
pub(crate) struct Letters {
    /// Its size and the height of its lines.
    pub(crate) size: f32,
    pub(crate) line: f32,
    pub(crate) weight: FontWeight,
    pub(crate) color: Hsla,
    pub(crate) mono: bool,
}

impl Look {
    pub(crate) fn of(window: &Window, cx: &App) -> Look {
        Look {
            theme: geppui::theme(cx),
            metrics: geppui::metrics(window, cx),
            mono: geppui::fonts(cx).mono.clone(),
        }
    }

    /// A colour of a tree: the person's theme says what a token is, and nothing changes a literal.
    pub(crate) fn color(&self, color: Color) -> Hsla {
        match color {
            Color::Token(token) => match token {
                ColorToken::Text => self.theme.text,
                ColorToken::Muted => self.theme.text_muted,
                ColorToken::Accent => self.theme.accent,
                ColorToken::Success => self.theme.success,
                ColorToken::Warning => self.theme.warning,
                ColorToken::Danger => self.theme.destructive,
            },
            Color::Literal(channels) => {
                let [r, g, b, a] = channels.map(|channel| f32::from(channel) / 255.0);
                Rgba { r, g, b, a }.into()
            }
        }
    }

    pub(crate) fn letters(&self, variant: TextVariant) -> Letters {
        let body = Letters {
            size: 12.0,
            line: 18.0,
            weight: FontWeight::NORMAL,
            color: self.theme.text,
            mono: false,
        };
        match variant {
            TextVariant::Body => body,
            TextVariant::Caption => Letters {
                size: 11.0,
                line: 16.0,
                color: self.theme.text_muted,
                ..body
            },
            TextVariant::Heading => Letters {
                size: 13.0,
                line: 20.0,
                weight: FontWeight::BOLD,
                ..body
            },
            TextVariant::Code => Letters { mono: true, ..body },
        }
    }
}

/// The icons that the library does not have: the application's own, in its assets.
pub const OWN_GLYPHS: [&str; 3] = ["git", "move", "pin"];

/// The glyph of each meaning: an icon of the library, or one of [`OWN_GLYPHS`].
pub fn glyph(icon: Icon) -> &'static str {
    match icon {
        Icon::Add => "plus",
        Icon::Archive => "archive-box",
        Icon::Bell => "bell",
        Icon::Chart => "chart-bar",
        Icon::Check => "check",
        Icon::ChevronDown => "chevron-down",
        Icon::ChevronRight => "chevron-right",
        Icon::Clipboard => "clipboard-document",
        Icon::Close => "x-mark",
        Icon::Code => "code-bracket",
        Icon::Copy => "document-duplicate",
        Icon::Download => "arrow-down-tray",
        Icon::Edit => "pencil-square",
        Icon::File => "document",
        Icon::Folder => "folder",
        Icon::FolderOpen => "folder-open",
        Icon::Git => "git",
        Icon::Grid => "squares-2x2",
        Icon::Info => "information-circle",
        Icon::List => "queue-list",
        Icon::More => "ellipsis-horizontal",
        Icon::Move => "move",
        Icon::Pin => "pin",
        Icon::Refresh => "arrow-path",
        Icon::Search => "magnifying-glass",
        Icon::Settings => "cog-6-tooth",
        Icon::Terminal => "command-line",
    }
}

#[cfg(test)]
mod tests {
    use geppui::assets::ICON_NAMES;

    use super::*;

    #[test]
    fn every_icon_has_a_glyph_and_no_two_the_same() {
        let mut glyphs: Vec<_> = Icon::ALL.iter().map(|icon| glyph(*icon)).collect();
        for glyph in &glyphs {
            assert!(
                ICON_NAMES.contains(glyph) != OWN_GLYPHS.contains(glyph),
                "{glyph}"
            );
        }
        glyphs.sort_unstable();
        glyphs.dedup();
        assert_eq!(glyphs.len(), Icon::ALL.len());
    }
}
