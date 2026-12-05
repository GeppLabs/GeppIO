//! Themes: the colour tokens every primitive reads, the two built-in themes and the names
//! themes are chosen by. Every theme defines the same tokens, so switching one swaps the
//! table in one frame. Values are resolved colours.
use gpui::{Hsla, Rgba, SharedString, rgb, rgba};

/// Whether a theme is light or dark. Primitives that draw a light and a dark form of a
/// detail (a check mark, the code editor's colours) pick it by the shown theme's brightness.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub enum Brightness {
    /// Dark text on light surfaces.
    Light,
    /// Light text on dark surfaces; the default.
    #[default]
    Dark,
}

impl Brightness {
    /// The other brightness.
    pub fn toggled(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }
}

/// The name a theme is chosen by: one of the two built-in themes, or a custom theme the
/// host registered ([`crate::Appearance::register_theme`]). The built-in dark theme is the
/// default.
#[derive(Clone, PartialEq, Eq, Debug, Default, Hash)]
pub enum ThemeName {
    /// The built-in light theme ([`Theme::light`]).
    Light,
    /// The built-in dark theme ([`Theme::dark`]).
    #[default]
    Dark,
    /// A theme the host registered under this name.
    Custom(SharedString),
}

impl ThemeName {
    /// The name of a custom theme.
    pub fn custom(name: impl Into<SharedString>) -> Self {
        Self::Custom(name.into())
    }
    /// `light`, `dark` or the custom theme's name.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Custom(name) => name,
        }
    }
    /// The built-in theme named `light` or `dark`; any other value is `None`.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }
}

impl From<Brightness> for ThemeName {
    /// The built-in theme of that brightness.
    fn from(brightness: Brightness) -> Self {
        match brightness {
            Brightness::Light => Self::Light,
            Brightness::Dark => Self::Dark,
        }
    }
}

/// A CSS `box-shadow` in CSS pixels. [`crate::Metrics::shadow`] converts it for GPUI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// Horizontal offset.
    pub x: f32,
    /// Vertical offset.
    pub y: f32,
    /// Blur radius (twice GPUI's Gaussian sigma).
    pub blur: f32,
    /// Spread: grows (or, negative, shrinks) the shadow's box.
    pub spread: f32,
    /// The shadow's colour.
    pub color: Hsla,
}

/// Every colour a GeppUI primitive or a host screen reads. A custom theme is any value of
/// this type, usually one of the built-in themes with some tokens changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Whether the theme is light or dark.
    pub brightness: Brightness,
    /// The window's backdrop behind every surface.
    pub canvas: Hsla,
    /// A large panel laid on the canvas.
    pub region: Hsla,
    /// The main working surface.
    pub workspace: Hsla,
    /// The status line's surface.
    pub status_surface: Hsla,
    /// Cards, buttons and other raised controls.
    pub surface: Hsla,
    /// Surface of popovers, menus and dialogs.
    pub elevated: Hsla,
    /// Body text.
    pub text: Hsla,
    /// Secondary text: descriptions, hints, inactive labels.
    pub text_muted: Hsla,
    /// The quietest text: separators and earlier steps of a path.
    pub breadcrumb_muted: Hsla,
    /// Borders and separators.
    pub border: Hsla,
    /// The border of a floating panel.
    pub floating_border: Hsla,
    /// The background of text inputs.
    pub input: Hsla,
    /// The border of text inputs and of the tool button.
    pub input_border: Hsla,
    /// The accent: primary actions, the selected item, the focus of attention.
    pub accent: Hsla,
    /// A soft accent background (a selected item, a pressed toggle).
    pub accent_soft: Hsla,
    /// The border that goes with [`Theme::accent_soft`].
    pub accent_border: Hsla,
    /// Success marks.
    pub success: Hsla,
    /// A control's background under the pointer.
    pub control_hover: Hsla,
    /// A window-frame control's background under the pointer.
    pub chrome_hover: Hsla,
    /// [`Theme::accent_soft`] under the pointer.
    pub brand_soft_hover: Hsla,
    /// The badge of unread notifications.
    pub notification: Hsla,
    /// Text on the accent (a primary button's label).
    pub primary_foreground: Hsla,
    /// A primary button's border.
    pub primary_border: Hsla,
    /// A primary button's background under the pointer.
    pub primary_hover: Hsla,
    /// Destructive actions and errors.
    pub destructive: Hsla,
    /// The keyboard focus ring.
    pub ring: Hsla,
    /// Text of the status line.
    pub status_foreground: Hsla,
    /// The thumb of the custom scrollbar.
    pub scroll_thumb: Hsla,
    /// The thumb of the custom scrollbar under the pointer.
    pub scroll_thumb_hover: Hsla,
    /// The custom scrollbar's arrow buttons.
    pub scroll_arrow: Hsla,
    /// An arrow button under the pointer.
    pub scroll_arrow_hover: Hsla,
    /// An arrow button that cannot scroll further.
    pub scroll_arrow_disabled: Hsla,
    /// The track of the thin scrollbar of embedded content.
    pub thin_track: Hsla,
    /// The thumb of the thin scrollbar of embedded content.
    pub thin_thumb: Hsla,
    /// The light backdrop behind a panel that slides in over the content.
    pub peek_backdrop: Hsla,
    /// The backdrop behind a modal dialog.
    pub dialog_backdrop: Hsla,
    /// Layout thumbnails: the side cell.
    pub composition_sidebar: Hsla,
    /// Layout thumbnails: the bottom cell.
    pub composition_bottom: Hsla,
    /// Layout thumbnails: the main cell.
    pub composition_main: Hsla,
    /// The shadow a side panel casts on the content.
    pub shadow_side: Shadow,
    /// The shadow of popovers and menus.
    pub shadow_popover: Shadow,
    /// The shadow of dialogs.
    pub shadow_dialog: Shadow,
    /// The shadow of an item carried by the pointer.
    pub shadow_flight: Shadow,
}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}
fn hexa(value: u32) -> Hsla {
    rgba(value).into()
}
/// `color-mix(in srgb, a p, b)`, keeping fractional channels.
pub fn mix(a: u32, b: u32, p: f32) -> Hsla {
    let a = rgb(a);
    let b = rgb(b);
    Rgba {
        r: a.r * p + b.r * (1.0 - p),
        g: a.g * p + b.g * (1.0 - p),
        b: a.b * p + b.b * (1.0 - p),
        a: 1.0,
    }
    .into()
}
fn text_alpha(text: u32, alpha: f32) -> Hsla {
    hex(text).opacity(alpha)
}

impl Theme {
    /// The built-in light theme.
    pub fn light() -> Self {
        let text = 0x132b4e;
        Self {
            brightness: Brightness::Light,
            canvas: hex(0xfbf9f6),
            region: hex(0xfbf9f7),
            workspace: hex(0xfdfcfb),
            status_surface: hex(0xfefbf7),
            surface: hex(0xffffff),
            elevated: hex(0xffffff),
            text: hex(text),
            text_muted: hex(0x59718d),
            breadcrumb_muted: hex(0xa5afbd),
            border: hex(0xe8e4de),
            floating_border: mix(0xe8e4de, 0xfbf9f7, 0.7),
            input: hex(0xf5f7fa),
            input_border: hex(0xdfe5ed),
            accent: hex(0xf58a30),
            accent_soft: hex(0xfff0e4),
            accent_border: hex(0xf6d4ba),
            success: hex(0x1bb77e),
            control_hover: hex(0xf7f3eb),
            chrome_hover: hex(0xeceae6),
            brand_soft_hover: hex(0xffe8d4),
            notification: hex(0xee8c33),
            primary_foreground: hex(0xffffff),
            primary_border: hex(0xe68435),
            primary_hover: hex(0xe67720),
            destructive: hex(0xe81123),
            ring: hex(text),
            status_foreground: hex(0x526a87),
            scroll_thumb: text_alpha(text, 0.18),
            scroll_thumb_hover: text_alpha(text, 0.36),
            scroll_arrow: text_alpha(text, 0.14),
            scroll_arrow_hover: text_alpha(text, 0.36),
            scroll_arrow_disabled: text_alpha(text, 0.08),
            thin_track: hex(0xfcfcfc),
            thin_thumb: hex(0x8b8b8b),
            peek_backdrop: hexa(0x0000000a),
            dialog_backdrop: hexa(0x00000024),
            composition_sidebar: hex(0x8d99a8),
            composition_bottom: hex(0xbac3ce),
            composition_main: hex(0xdfe5ed),
            shadow_side: Shadow {
                x: 10.,
                y: 0.,
                blur: 24.,
                spread: -9.,
                color: hexa(0x132b4e3d),
            },
            shadow_popover: Shadow {
                x: 0.,
                y: 12.,
                blur: 32.,
                spread: -10.,
                color: hexa(0x132b4e38),
            },
            shadow_dialog: Shadow {
                x: 0.,
                y: 18.,
                blur: 60.,
                spread: -18.,
                color: hexa(0x0000004d),
            },
            shadow_flight: Shadow {
                x: 0.,
                y: 18.,
                blur: 48.,
                spread: -14.,
                color: hexa(0x00000052),
            },
        }
    }

    /// The built-in dark theme.
    pub fn dark() -> Self {
        let text = 0xf8f8f2;
        let popover = Shadow {
            x: 0.,
            y: 16.,
            blur: 44.,
            spread: -12.,
            color: hexa(0x000000a6),
        };
        Self {
            brightness: Brightness::Dark,
            canvas: hex(0x12161e),
            region: hex(0x1a1f29),
            workspace: hex(0x141922),
            status_surface: hex(0x181d26),
            surface: hex(0x232a35),
            elevated: hex(0x2a323f),
            text: hex(text),
            text_muted: hex(0xacb7c9),
            breadcrumb_muted: hex(0x8997ae),
            border: hex(0x3c485b),
            floating_border: mix(0x3c485b, 0x1a1f29, 0.7),
            input: hex(0x1a202b),
            input_border: hex(0x5c6e89),
            accent: hex(0xf49a56),
            accent_soft: hex(0x382c27),
            accent_border: hex(0x775841),
            success: hex(0x65cba1),
            control_hover: hex(0x313c4d),
            chrome_hover: hex(0x303947),
            brand_soft_hover: hex(0x46332c),
            notification: hex(0xf49a56),
            primary_foreground: hex(0x161b23),
            primary_border: hex(0xd48750),
            primary_hover: hex(0xffad6c),
            destructive: hex(0xf38a96),
            ring: hex(0xa4bff0),
            status_foreground: hex(0xaab6c9),
            scroll_thumb: text_alpha(text, 0.18),
            scroll_thumb_hover: text_alpha(text, 0.36),
            scroll_arrow: text_alpha(text, 0.14),
            scroll_arrow_hover: text_alpha(text, 0.36),
            scroll_arrow_disabled: text_alpha(text, 0.08),
            thin_track: hex(0x2c2c2c),
            thin_thumb: hex(0x9f9f9f),
            peek_backdrop: hexa(0x0000000a),
            dialog_backdrop: hexa(0x06090f7a),
            composition_sidebar: hex(0x546173),
            composition_bottom: hex(0x7e8b9e),
            composition_main: hex(0xaab6c7),
            shadow_side: Shadow {
                x: 10.,
                y: 2.,
                blur: 30.,
                spread: -8.,
                color: hexa(0x00000099),
            },
            shadow_popover: popover,
            shadow_dialog: popover,
            shadow_flight: Shadow {
                x: 0.,
                y: 18.,
                blur: 48.,
                spread: -14.,
                color: hexa(0x00000052),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channels(color: Hsla) -> [f32; 3] {
        let rgba = color.to_rgb();
        [rgba.r * 255.0, rgba.g * 255.0, rgba.b * 255.0]
    }

    #[test]
    fn floating_border_keeps_fractional_channels() {
        // rgb(237.7, 234.3, 229.5) light and rgb(49.8, 59.7, 76.0) dark.
        let light = channels(Theme::light().floating_border);
        let dark = channels(Theme::dark().floating_border);
        for (got, want) in light
            .iter()
            .zip([237.7, 234.3, 229.5])
            .chain(dark.iter().zip([49.8, 59.7, 76.0]))
        {
            assert!((got - want).abs() < 0.06, "{got} vs {want}");
        }
    }

    #[test]
    fn both_themes_differ_and_toggle() {
        assert_ne!(Theme::light(), Theme::dark());
        assert_eq!(Brightness::Dark.toggled(), Brightness::Light);
        assert_eq!(ThemeName::from(Brightness::Light), ThemeName::Light);
        assert_eq!(ThemeName::parse("light"), Some(ThemeName::Light));
        assert_eq!(ThemeName::parse("x"), None);
        assert_eq!(ThemeName::custom("ocean").as_str(), "ocean");
    }
}
