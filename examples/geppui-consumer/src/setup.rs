//! What this host chooses through GeppUI's public API: a theme of its own besides the
//! built-in ones, the texts GeppUI shows in this host's language, and one rebound key.
use geppui::keymap::text_field;
use geppui::{Appearance, Keymap, Labels, Theme, ThemeName};

/// The name of the host's own theme.
pub const OCEAN: &str = "ocean";

/// A dark theme with a blue accent: the built-in dark theme with a few tokens changed.
pub fn ocean() -> Theme {
    let mut theme = Theme::dark();
    theme.accent = gpui::rgb(0x4fa3e0).into();
    theme.accent_soft = gpui::rgb(0x1d3347).into();
    theme.accent_border = gpui::rgb(0x2f5878).into();
    theme.brand_soft_hover = gpui::rgb(0x24405a).into();
    theme.primary_hover = gpui::rgb(0x6db8ec).into();
    theme.ring = gpui::rgb(0x7cc4f5).into();
    theme.canvas = gpui::rgb(0x0e1a24).into();
    theme.region = gpui::rgb(0x13222f).into();
    theme
}

/// The appearance: the built-in light theme, with the host's own theme registered.
pub fn appearance() -> Appearance {
    let mut appearance = Appearance::new(ThemeName::Light);
    appearance.register_theme(OCEAN, ocean());
    appearance
}

/// The theme after `current`: light, dark, the host's own, then light again. Choosing a
/// built-in theme keeps the host's theme registered.
pub fn next_theme(current: &ThemeName) -> ThemeName {
    match current {
        ThemeName::Light => ThemeName::Dark,
        ThemeName::Dark => ThemeName::custom(OCEAN),
        ThemeName::Custom(_) => ThemeName::Light,
    }
}

/// GeppUI's own texts in this host's language: the dialog's close button and the board's
/// spacing guide among them.
pub fn labels() -> Labels {
    Labels {
        close: "Fechar".into(),
        value_missing: "Preencha este campo.".into(),
        spacing: "{0} px".into(),
        ..Labels::default()
    }
}

/// GeppUI's default keys with one change: Ctrl+Shift+A selects a field's whole text, and
/// Ctrl+A no longer does.
pub fn keymap() -> Keymap {
    let mut keymap = Keymap::defaults();
    keymap.rebind(&text_field::SelectAll, "ctrl-shift-a");
    keymap
}
