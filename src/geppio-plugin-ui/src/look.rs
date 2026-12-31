//! How a node looks: the theme's colour of each meaning, the glyph of each icon and the sizes of
//! texts. The sizes are CSS pixels at zoom 1, those of the application's own panels.

use geppio_plugin_api::icon::Icon;
use geppio_plugin_api::view::Color;
use geppio_plugin_api::view::kind::{ColorToken, TextVariant};
use geppui::rich_text::{Block, BlockKind, Level};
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
/// The height of a control.
pub(crate) const CONTROL: f32 = 28.0;
/// A button is never wider: past it, its text is cut.
pub(crate) const WIDEST: f32 = 280.0;
/// The least width of a field beside others.
pub(crate) const FIELD_WIDTH: f32 = 120.0;
/// The width of a `select` that has the room.
pub(crate) const SELECT_WIDTH: f32 = 180.0;
/// The least width of a written text beside others.
pub(crate) const WRITTEN_WIDTH: f32 = 120.0;
/// The height of a badge.
pub(crate) const BADGE: f32 = 18.0;
/// The library never has one wider: past it, its text is cut.
pub(crate) const WIDEST_BADGE: f32 = 160.0;
/// The height of a switch or a checkbox with its label.
pub(crate) const SWITCH: f32 = 18.0;
/// The height of a row of a list before it was drawn once, and the least of any.
pub(crate) const ROW: f32 = 28.0;
/// The height of a `segmented`.
pub(crate) const SEGMENTED: f32 = geppui::segmented::TRACK_HEIGHT;

/// How far the ring of a control goes around it: what cuts what is in it keeps as much free at its
/// edges.
pub(crate) const RING: f32 = 3.0;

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
        let (size, line) = line_of(variant);
        let body = Letters {
            size,
            line,
            weight: FontWeight::NORMAL,
            color: self.theme.text,
            mono: false,
        };
        match variant {
            TextVariant::Body => body,
            TextVariant::Caption => Letters {
                color: self.theme.text_muted,
                ..body
            },
            TextVariant::Heading => Letters {
                weight: FontWeight::BOLD,
                ..body
            },
            TextVariant::Code => Letters { mono: true, ..body },
        }
    }
}

/// The size of the letters of a variant and the height of its lines.
pub(crate) fn line_of(variant: TextVariant) -> (f32, f32) {
    match variant {
        TextVariant::Body | TextVariant::Code => (12.0, 18.0),
        TextVariant::Caption => (11.0, 16.0),
        TextVariant::Heading => (13.0, 20.0),
    }
}

/// The same of a block of a written text, as the library draws it; none for one whose lines do not go
/// on in others.
pub(crate) fn line_of_block(block: &Block) -> Option<(f32, f32)> {
    match block.kind {
        BlockKind::Heading(1) => Some((17.0, 24.0)),
        BlockKind::Heading(2) => Some((15.0, 22.0)),
        BlockKind::Paragraph | BlockKind::Heading(_) => Some((13.0, 20.0)),
        BlockKind::Code(_) | BlockKind::Table | BlockKind::Rule => None,
    }
}

/// How much room the lines of its quotations and the marks of its items take beside such a block.
pub(crate) fn beside_a_block(block: &Block) -> f32 {
    let room = |level: &Level| match level {
        Level::Quote => 12.0,
        Level::Item(_) => 24.0,
    };
    block.inside.iter().map(room).sum()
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
    use geppui::RichText;
    use geppui::assets::ICON_NAMES;
    use geppui::rich_text::Reader;

    use super::*;

    /// The library keeps the sizes of a block to itself, but says how high one is in a place so wide.
    #[test]
    fn a_block_has_the_sizes_of_the_library() {
        for before in ["", "# ", "## ", "### ", "> ", "- ", "> 1. > "] {
            let mut reader = Reader::new();
            reader.push(&format!("{before}{}", "x".repeat(100)));
            reader.read();
            let text = RichText::new("text");
            text.set_from(0, reader.blocks().iter().cloned());
            let [block] = reader.blocks() else {
                panic!("{before} is one block");
            };
            let (size, line) = line_of_block(block).expect("its lines go on in others");
            assert_eq!(text.height(0, f32::INFINITY), line, "{before}");
            // Room for fifty of its letters: two lines, and three with a little less.
            let width = beside_a_block(block) + 25.0 * size;
            assert_eq!(text.height(0, width), 2.0 * line, "{before}");
            assert_eq!(text.height(0, width - 1.0), 3.0 * line, "{before}");
        }
    }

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
