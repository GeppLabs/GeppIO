//! How a code editor looks: its monospace font and metrics, its colours, the syntax palette
//! and the find widget's colours.
use gpui::{Hsla, SharedString, rgb, rgba};

use super::syntax::{Language, TokenKind};
use crate::theme::{Theme, ThemeName};

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}
fn hexa(value: u32) -> Hsla {
    rgba(value).into()
}

/// Token colours, plus calls and properties in their own colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyntaxColors {
    pub comment: Hsla,
    pub string: Hsla,
    pub escape: Hsla,
    pub number: Hsla,
    pub keyword: Hsla,
    pub type_name: Hsla,
    pub function: Hsla,
    pub property: Hsla,
    pub operator: Hsla,
    pub tag: Hsla,
    pub attribute: Hsla,
    pub attribute_value: Hsla,
    pub html_delimiter: Hsla,
    pub constant: Hsla,
    pub regex: Hsla,
    pub variable: Hsla,
    pub meta: Hsla,
    pub json_key: Hsla,
    pub json_value: Hsla,
}

impl SyntaxColors {
    /// The default light and dark token colours.
    pub fn standard(name: ThemeName) -> Self {
        match name {
            ThemeName::Dark => Self {
                comment: hex(0x608b4e),
                string: hex(0xce9178),
                escape: hex(0xd7ba7d),
                number: hex(0xb5cea8),
                keyword: hex(0x569cd6),
                type_name: hex(0x3dc9b0),
                function: hex(0xdcdcaa),
                property: hex(0x9cdcfe),
                operator: hex(0xdcdcdc),
                tag: hex(0x569cd6),
                attribute: hex(0x9cdcfe),
                attribute_value: hex(0xce9178),
                html_delimiter: hex(0x808080),
                constant: hex(0x569cd6),
                regex: hex(0xb46695),
                variable: hex(0x74b0df),
                meta: hex(0xcc6666),
                json_key: hex(0x9cdcfe),
                json_value: hex(0xce9178),
            },
            ThemeName::Light => Self {
                comment: hex(0x008000),
                string: hex(0xa31515),
                escape: hex(0xee0000),
                number: hex(0x098658),
                keyword: hex(0x0000ff),
                type_name: hex(0x008080),
                function: hex(0x795e26),
                property: hex(0x001080),
                operator: hex(0x000000),
                tag: hex(0x800000),
                attribute: hex(0xff0000),
                attribute_value: hex(0x0451a5),
                html_delimiter: hex(0x383838),
                constant: hex(0x0000ff),
                regex: hex(0x800000),
                variable: hex(0x001188),
                meta: hex(0x808080),
                json_key: hex(0xa31515),
                json_value: hex(0x0451a5),
            },
        }
    }

    /// The colour of `kind` in `language` (`text` for plain emphasis); JSON, CSS, HTML, YAML
    /// and Markdown use language-specific rules.
    pub fn color(&self, language: Language, kind: TokenKind, text: Hsla) -> Hsla {
        use Language as L;
        use TokenKind as K;
        match (language, kind) {
            (L::Json, K::Property) => self.json_key,
            (L::Json, K::String | K::Constant) => self.json_value,
            (L::Css, K::Constant | K::Function) => self.attribute_value,
            (L::Html, K::String) => self.attribute_value,
            (L::Html, K::Operator) => self.html_delimiter,
            (L::Yaml, K::Property) => self.type_name,
            (L::Yaml, K::Constant) => self.keyword,
            (_, K::Comment) => self.comment,
            (_, K::String | K::Link) => self.string,
            (_, K::Escape) => self.escape,
            (_, K::Number) => self.number,
            (_, K::Keyword | K::Heading) => self.keyword,
            (_, K::Type) => self.type_name,
            (_, K::Function) => self.function,
            (_, K::Property) => self.property,
            (_, K::Operator) => self.operator,
            (_, K::Tag) => self.tag,
            (_, K::Attribute) => self.attribute,
            (_, K::Constant) => self.constant,
            (_, K::Regex) => self.regex,
            (_, K::Variable | K::Code) => self.variable,
            (_, K::Meta) => self.meta,
            (_, K::Emphasis | K::Strong) => text,
        }
    }
}

/// Colours of the find widget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidgetColors {
    pub background: Hsla,
    pub foreground: Hsla,
    /// The 2px edge on the widget's left (its resize sash).
    pub sash: Hsla,
    pub shadow: Hsla,
    pub input_background: Hsla,
    pub input_foreground: Hsla,
    pub input_placeholder: Hsla,
    /// The focused input's outline.
    pub focus_border: Hsla,
    pub option_active_background: Hsla,
    pub option_active_border: Hsla,
    pub option_active_foreground: Hsla,
    pub option_hover: Hsla,
    pub toolbar_hover: Hsla,
    pub icon: Hsla,
    pub disabled: Hsla,
    pub error_foreground: Hsla,
    pub error_border: Hsla,
    /// The read-only message's border (`inputValidation.infoBorder`).
    pub info_border: Hsla,
}

impl WidgetColors {
    pub fn standard(name: ThemeName) -> Self {
        match name {
            ThemeName::Dark => Self {
                background: hex(0x252526),
                foreground: hex(0xcccccc),
                sash: hex(0x474747),
                shadow: hexa(0x0000005c),
                input_background: hex(0x3c3c3c),
                input_foreground: hex(0xcccccc),
                input_placeholder: hexa(0xcccccc80),
                focus_border: hex(0x007fd4),
                option_active_background: hexa(0x007fd466),
                option_active_border: hex(0x007acc),
                option_active_foreground: hex(0xffffff),
                option_hover: hexa(0x5a5d5e80),
                toolbar_hover: hexa(0x5a5d5e50),
                icon: hex(0xcccccc),
                disabled: hexa(0xcccccc80),
                error_foreground: hex(0xf48771),
                error_border: hex(0xbe1100),
                info_border: hex(0x007acc),
            },
            ThemeName::Light => Self {
                background: hex(0xf3f3f3),
                foreground: hex(0x616161),
                sash: hex(0xd5d5d5),
                shadow: hexa(0x00000029),
                input_background: hex(0xffffff),
                input_foreground: hex(0x616161),
                input_placeholder: hexa(0x61616180),
                focus_border: hex(0x0090f1),
                option_active_background: hexa(0x0090f133),
                option_active_border: hex(0x007acc),
                option_active_foreground: hex(0x000000),
                option_hover: hexa(0xb8b8b850),
                toolbar_hover: hexa(0xb8b8b850),
                icon: hex(0x616161),
                disabled: hexa(0x61616180),
                error_foreground: hex(0xa1260d),
                error_border: hex(0xbe1100),
                info_border: hex(0x007acc),
            },
        }
    }

    /// From the GeppUI tokens of `theme`.
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            background: theme.elevated,
            foreground: theme.text,
            sash: theme.border,
            shadow: theme.shadow_popover.color,
            input_background: theme.input,
            input_foreground: theme.text,
            input_placeholder: theme.text_muted,
            focus_border: theme.ring,
            option_active_background: theme.ring.opacity(0.3),
            option_active_border: theme.ring,
            option_active_foreground: theme.text,
            option_hover: theme.control_hover,
            toolbar_hover: theme.control_hover,
            icon: theme.text_muted,
            disabled: theme.text_muted.opacity(0.5),
            error_foreground: theme.destructive,
            error_border: theme.destructive,
            info_border: theme.ring,
        }
    }
}

/// Colours of the editing surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorColors {
    pub background: Hsla,
    pub text: Hsla,
    pub gutter_background: Hsla,
    pub line_number: Hsla,
    pub active_line_number: Hsla,
    /// Fill of the caret's line while the selection is empty.
    pub current_line: Hsla,
    /// A 2px frame around the caret's line instead of (or with) the fill.
    pub current_line_border: Option<Hsla>,
    pub selection: Hsla,
    /// The selection while the editor is not focused.
    pub inactive_selection: Hsla,
    pub cursor: Hsla,
    pub scrollbar_thumb: Hsla,
    pub scrollbar_thumb_hover: Hsla,
    /// The current find match and the other matches.
    pub find_match: Hsla,
    pub find_match_highlight: Hsla,
    /// The whole lines of the current find match.
    pub range_highlight: Hsla,
    /// Find in Selection's scope.
    pub find_scope: Hsla,
    /// The box around a matching bracket pair.
    pub bracket_match: Hsla,
    pub bracket_match_border: Hsla,
    /// Bracket pair colours by nesting level, and an unexpected closing bracket.
    pub bracket_levels: [Hsla; 3],
    pub bracket_unexpected: Hsla,
    /// Textual occurrences of the word at the caret (`wordHighlightTextBackground`).
    pub word_highlight: Hsla,
    /// Other occurrences of a one-line selection (`selectionHighlightBackground`).
    pub selection_highlight: Hsla,
    /// A folded line's background and its `⋯` placeholder.
    pub fold_background: Hsla,
    pub fold_placeholder: Hsla,
    /// The folding chevrons in the gutter (`editorGutter.foldingControlForeground`).
    pub folding_control: Hsla,
    /// Whitespace shown inside selections (`editorWhitespace.foreground`).
    pub whitespace: Hsla,
    /// Indentation guides and the active one.
    pub indent_guide: Hsla,
    pub indent_guide_active: Hsla,
    pub ruler: RulerColors,
    pub syntax: SyntaxColors,
    pub widget: WidgetColors,
}

/// Colours of the overview ruler inside the vertical scrollbar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RulerColors {
    pub border: Hsla,
    /// The carets (the cursor colour at 70 %).
    pub cursor: Hsla,
    pub bracket: Hsla,
    /// Word and selection occurrences.
    pub occurrence: Hsla,
    pub find_match: Hsla,
}

impl RulerColors {
    pub fn standard(name: ThemeName) -> Self {
        let cursor = match name {
            ThemeName::Dark => hex(0xaeafad),
            ThemeName::Light => hex(0x000000),
        };
        Self {
            border: hexa(0x7f7f7f4d),
            cursor: cursor.opacity(0.7),
            bracket: hex(0xa0a0a0),
            occurrence: hexa(0xa0a0a0cc),
            find_match: hexa(0xd186167e),
        }
    }
}

impl EditorColors {
    /// From the GeppUI tokens of `theme`: the surface, its text, muted gutter numbers, a
    /// ring-tinted selection and the GeppUI scrollbar thumb.
    pub fn from_theme(theme: &Theme) -> Self {
        let base = Self::standard(theme.name);
        Self {
            background: theme.surface,
            text: theme.text,
            gutter_background: theme.surface,
            line_number: theme.breadcrumb_muted,
            active_line_number: theme.text_muted,
            current_line: theme.text.opacity(0.05),
            current_line_border: None,
            selection: theme.ring.opacity(0.3),
            inactive_selection: theme.text.opacity(0.1),
            cursor: theme.text,
            scrollbar_thumb: theme.scroll_thumb,
            scrollbar_thumb_hover: theme.scroll_thumb_hover,
            widget: WidgetColors::from_theme(theme),
            ..base
        }
    }

    /// The built-in light and dark palettes.
    pub fn standard(name: ThemeName) -> Self {
        let syntax = SyntaxColors::standard(name);
        let widget = WidgetColors::standard(name);
        let ruler = RulerColors::standard(name);
        let bracket_unexpected = hexa(0xff1212cc);
        match name {
            ThemeName::Dark => Self {
                bracket_match: hexa(0x0064001a),
                bracket_match_border: hex(0x888888),
                bracket_levels: [hex(0xffd700), hex(0xda70d6), hex(0x179fff)],
                bracket_unexpected,
                word_highlight: hexa(0x575757b8),
                selection_highlight: hexa(0xadd6ff26),
                fold_background: hex(0x264f78).opacity(0.3),
                fold_placeholder: hex(0x808080),
                folding_control: hex(0xc5c5c5),
                whitespace: hexa(0xe3e4e229),
                indent_guide: hex(0x404040),
                indent_guide_active: hex(0x707070),
                ruler,
                background: hex(0x1e1e1e),
                text: hex(0xd4d4d4),
                gutter_background: hex(0x1e1e1e),
                line_number: hex(0x858585),
                active_line_number: hex(0xc6c6c6),
                current_line: rgba(0x00000000).into(),
                current_line_border: Some(hex(0x282828)),
                selection: hex(0x264f78),
                inactive_selection: hex(0x3a3d41),
                cursor: hex(0xaeafad),
                scrollbar_thumb: hexa(0x79797966),
                scrollbar_thumb_hover: hexa(0x646464b3),
                find_match: hex(0x515c6a),
                find_match_highlight: hexa(0xea5c0055),
                range_highlight: hexa(0xffffff0b),
                find_scope: hexa(0x3a3d4166),
                syntax,
                widget,
            },
            ThemeName::Light => Self {
                bracket_match: hexa(0x0064001a),
                bracket_match_border: hex(0xb9b9b9),
                bracket_levels: [hex(0x0431fa), hex(0x319331), hex(0x7b3814)],
                bracket_unexpected,
                word_highlight: hexa(0x57575740),
                selection_highlight: hexa(0xadd6ff4d),
                fold_background: hex(0xadd6ff).opacity(0.3),
                fold_placeholder: hex(0x808080),
                folding_control: hex(0x424242),
                whitespace: hexa(0x33333333),
                indent_guide: hex(0xd3d3d3),
                indent_guide_active: hex(0x939393),
                ruler,
                background: hex(0xfffffe),
                text: hex(0x000000),
                gutter_background: hex(0xfffffe),
                line_number: hex(0x237893),
                active_line_number: hex(0x0b216f),
                current_line: rgba(0x00000000).into(),
                current_line_border: Some(hex(0xeeeeee)),
                selection: hex(0xadd6ff),
                inactive_selection: hex(0xe5ebf1),
                cursor: hex(0x000000),
                scrollbar_thumb: hexa(0x64646466),
                scrollbar_thumb_hover: hexa(0x646464b3),
                find_match: hex(0xa8ac94),
                find_match_highlight: hexa(0xea5c0055),
                range_highlight: hexa(0xfdff0033),
                find_scope: hexa(0xb4b4b44d),
                syntax,
                widget,
            },
        }
    }
}

/// Font, metrics and colours. Lengths are CSS pixels (the GeppUI zoom applies).
#[derive(Clone, Debug, PartialEq)]
pub struct EditorStyle {
    pub font_family: SharedString,
    pub font_fallbacks: Vec<String>,
    pub font_size: f32,
    pub line_height: f32,
    pub line_numbers: bool,
    /// Digits the number column always fits.
    pub min_number_digits: usize,
    /// Space before and after the number column.
    pub gutter_before: f32,
    pub gutter_after: f32,
    pub cursor_width: f32,
    pub vertical_scrollbar: f32,
    pub horizontal_scrollbar: f32,
    /// Fixed colours; `None` follows the GeppUI theme ([`EditorColors::from_theme`]).
    pub colors: Option<EditorColors>,
}

impl Default for EditorStyle {
    /// Consolas 14px, 19px lines (14 × 1.35), no glyph margin, five number digits
    /// ending at the margin, then 26px of line decorations (10 plus 16 for folding) before
    /// the text, a 2px caret and 14/12px scrollbars.
    fn default() -> Self {
        Self {
            font_family: "Consolas".into(),
            font_fallbacks: vec!["Cascadia Mono".into(), "Courier New".into()],
            font_size: 14.0,
            line_height: 19.0,
            line_numbers: true,
            min_number_digits: 5,
            gutter_before: 0.0,
            gutter_after: 26.0,
            cursor_width: 2.0,
            vertical_scrollbar: 14.0,
            horizontal_scrollbar: 12.0,
            colors: None,
        }
    }
}

impl EditorStyle {
    pub fn colors(&self, theme: &Theme) -> EditorColors {
        self.colors
            .unwrap_or_else(|| EditorColors::from_theme(theme))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_themes_give_distinct_readable_colours() {
        let (light, dark) = (
            EditorColors::from_theme(&Theme::light()),
            EditorColors::from_theme(&Theme::dark()),
        );
        assert_ne!(light, dark);
        for c in [light, dark] {
            assert_ne!(c.text, c.background);
            assert!(
                c.selection.a > 0.0 && c.selection.a < 1.0,
                "a translucent selection"
            );
        }
        assert_eq!(EditorStyle::default().line_height, 19.0);
        assert!(
            EditorColors::standard(ThemeName::Dark)
                .current_line_border
                .is_some()
        );
    }

    #[test]
    fn syntax_colours_follow_language_rules() {
        let light = SyntaxColors::standard(ThemeName::Light);
        let dark = SyntaxColors::standard(ThemeName::Dark);
        let text = hex(0);
        // Markdown headings are keywords; JSON keys and values swap red and blue in light.
        assert_eq!(
            dark.color(Language::Markdown, TokenKind::Heading, text),
            hex(0x569cd6)
        );
        assert_eq!(
            light.color(Language::Markdown, TokenKind::Heading, text),
            hex(0x0000ff)
        );
        assert_eq!(
            light.color(Language::Json, TokenKind::Property, text),
            hex(0xa31515)
        );
        assert_eq!(
            light.color(Language::Json, TokenKind::String, text),
            hex(0x0451a5)
        );
        assert_eq!(
            light.color(Language::TypeScript, TokenKind::String, text),
            hex(0xa31515)
        );
        assert_eq!(
            dark.color(Language::Markdown, TokenKind::Emphasis, text),
            text
        );
        for kind in [TokenKind::Comment, TokenKind::Keyword, TokenKind::String] {
            assert_ne!(
                light.color(Language::Rust, kind, text),
                dark.color(Language::Rust, kind, text)
            );
        }
    }
}
