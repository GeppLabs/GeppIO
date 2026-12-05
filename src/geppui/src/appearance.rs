//! The host-wide presentation state every primitive reads: the shown theme and the themes
//! that can be chosen, the font families, the interface zoom, reduced motion and the motion
//! clock.
//!
//! A host installs it with [`init`]. Nothing depends on the order of setup: a primitive
//! drawn before [`init`] reads the defaults ([`Appearance::default`]: the built-in dark
//! theme, the default fonts, zoom 1, full motion).
use std::sync::LazyLock;
use std::time::Instant;

use gpui::{
    App, Font, FontFallbacks, FontFeatures, FontStyle, FontWeight, Global, SharedString, Window,
};

use crate::metrics::Metrics;
use crate::motion;
use crate::theme::{Theme, ThemeName};

/// Milliseconds since the host started. Test builds can also freeze it at an instant (for
/// deterministic captures) or drive it (view tests).
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    origin: Instant,
    frozen: Option<f64>,
    /// The time a view test sets ([`Clock::drive`]); `None` outside tests.
    driven: Option<f64>,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            origin: Instant::now(),
            frozen: None,
            driven: None,
        }
    }
}

impl Clock {
    /// The motion time in milliseconds: the frozen or driven time, else the time since the
    /// clock started.
    pub fn now(&self) -> f64 {
        self.frozen
            .or(self.driven)
            .unwrap_or_else(|| self.origin.elapsed().as_secs_f64() * 1000.0)
    }
    /// Test builds: holds the clock at `at_ms` (`None` releases it). Motion then shows that
    /// instant and asks for no further frame.
    #[cfg(any(test, feature = "test-support", feature = "automation"))]
    pub fn freeze(&mut self, at_ms: Option<f64>) {
        self.frozen = at_ms;
    }
    /// Whether a test build froze the clock (`Clock::freeze`); always `false` otherwise.
    pub fn frozen(&self) -> bool {
        self.frozen.is_some()
    }
    /// View tests: the clock reads `at_ms` until the next call. Unlike [`Clock::freeze`], a
    /// driven clock does not count as frozen, so views behave as they do in normal use.
    #[cfg(any(test, feature = "test-support"))]
    pub fn drive(&mut self, at_ms: f64) {
        self.driven = Some(at_ms);
    }
}

/// A font family and the families tried, in order, for a glyph it lacks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFamily {
    /// The family's name.
    pub name: SharedString,
    /// The families tried after it.
    pub fallbacks: Vec<String>,
}

impl FontFamily {
    /// The family `name` without fallbacks.
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            fallbacks: Vec::new(),
        }
    }
    /// The same family with `fallbacks` tried after it.
    pub fn with_fallbacks(
        mut self,
        fallbacks: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.fallbacks = fallbacks.into_iter().map(Into::into).collect();
        self
    }
    /// The family's upright font of `weight`.
    pub fn font(&self, weight: FontWeight) -> Font {
        Font {
            family: self.name.clone(),
            features: FontFeatures::default(),
            fallbacks: (!self.fallbacks.is_empty())
                .then(|| FontFallbacks::from_fonts(self.fallbacks.clone())),
            weight,
            style: FontStyle::Normal,
        }
    }
}

/// The font families GeppUI draws text with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fonts {
    /// The interface: labels, buttons, menus, fields and dialogs.
    pub ui: FontFamily,
    /// Fixed-width text: the code editor.
    pub mono: FontFamily,
}

impl Default for Fonts {
    /// The interface in Segoe UI; fixed-width text in Consolas, then Cascadia Mono and
    /// Courier New.
    fn default() -> Self {
        Self {
            ui: FontFamily::new("Segoe UI"),
            mono: FontFamily::new("Consolas").with_fallbacks(["Cascadia Mono", "Courier New"]),
        }
    }
}

/// Host-wide presentation state read by every primitive (a GPUI global).
///
/// It keeps the built-in light and dark themes and any number of custom themes the host
/// registers, and shows the chosen one. Choosing a theme never changes or forgets another.
#[derive(Clone, Debug)]
pub struct Appearance {
    /// The shown theme, resolved from `name`.
    theme: Theme,
    name: ThemeName,
    /// The registered custom themes, by name, in registration order.
    custom: Vec<(SharedString, Theme)>,
    /// The font families.
    pub fonts: Fonts,
    /// The interface zoom: every CSS length is multiplied by it before the window's scale
    /// factor (1 in normal use).
    pub zoom: f32,
    /// Motion takes its reduced durations ([`motion::reduce`]).
    pub reduced_motion: bool,
    /// The motion clock.
    pub clock: Clock,
}

impl Global for Appearance {}

impl Default for Appearance {
    /// The built-in dark theme, the default fonts, zoom 1 and full motion.
    fn default() -> Self {
        Self::new(ThemeName::default())
    }
}

impl Appearance {
    /// An appearance showing the theme `name`, with the default fonts, zoom 1 and full
    /// motion. A custom name shows the built-in dark theme until a theme is registered
    /// under it ([`Appearance::register_theme`]).
    pub fn new(name: ThemeName) -> Self {
        let mut appearance = Self {
            theme: Theme::dark(),
            name,
            custom: Vec::new(),
            fonts: Fonts::default(),
            zoom: 1.0,
            reduced_motion: false,
            clock: Clock::default(),
        };
        appearance.theme = appearance.resolve();
        appearance
    }

    /// The shown theme.
    pub fn theme(&self) -> Theme {
        self.theme
    }

    /// The name of the chosen theme.
    pub fn theme_name(&self) -> &ThemeName {
        &self.name
    }

    /// Chooses the theme `name`: a built-in theme or a registered custom one. A custom name
    /// with no registered theme shows the built-in dark theme until one is registered under
    /// it. The registered themes stay as they are.
    pub fn set_theme(&mut self, name: ThemeName) {
        self.name = name;
        self.theme = self.resolve();
    }

    /// Registers `theme` as the custom theme `name`, replacing an earlier one of that name.
    /// When `name` is the chosen theme, it shows at once.
    pub fn register_theme(&mut self, name: impl Into<SharedString>, theme: Theme) {
        let name = name.into();
        match self.custom.iter_mut().find(|(n, _)| *n == name) {
            Some(entry) => entry.1 = theme,
            None => self.custom.push((name, theme)),
        }
        self.theme = self.resolve();
    }

    /// The theme registered or built in under `name`, if any.
    pub fn theme_named(&self, name: &ThemeName) -> Option<Theme> {
        match name {
            ThemeName::Light => Some(Theme::light()),
            ThemeName::Dark => Some(Theme::dark()),
            ThemeName::Custom(custom) => self
                .custom
                .iter()
                .find(|(n, _)| n == custom)
                .map(|(_, theme)| *theme),
        }
    }

    /// The names of the registered custom themes, in registration order.
    pub fn custom_themes(&self) -> impl Iterator<Item = &SharedString> {
        self.custom.iter().map(|(name, _)| name)
    }

    /// A CSS duration in milliseconds after the reduced-motion rule.
    pub fn duration(&self, ms: f64) -> f64 {
        motion::reduce(ms, self.reduced_motion)
    }

    fn resolve(&self) -> Theme {
        self.theme_named(&self.name).unwrap_or_else(Theme::dark)
    }
}

/// What a primitive reads when no appearance was installed.
static DEFAULT: LazyLock<Appearance> = LazyLock::new(Appearance::default);

/// Installs the appearance, at startup or again to replace it.
pub fn init(cx: &mut App, appearance: Appearance) {
    cx.set_global(appearance);
}

/// The installed appearance, or the defaults when none was installed.
pub fn appearance(cx: &App) -> &Appearance {
    cx.try_global::<Appearance>().unwrap_or(&DEFAULT)
}

/// The installed appearance to change (its observers are notified), installing the
/// defaults first when none was installed.
pub fn appearance_mut(cx: &mut App) -> &mut Appearance {
    cx.default_global::<Appearance>()
}

/// The shown theme.
pub fn theme(cx: &App) -> Theme {
    appearance(cx).theme
}

/// The font families.
pub fn fonts(cx: &App) -> &Fonts {
    &appearance(cx).fonts
}

/// The CSS-pixel metrics of `window` at the appearance's zoom.
pub fn metrics(window: &Window, cx: &App) -> Metrics {
    Metrics::new(appearance(cx).zoom, window.scale_factor())
}

/// The motion clock's time in milliseconds.
pub fn now(cx: &App) -> f64 {
    appearance(cx).clock.now()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Brightness;

    #[test]
    fn choosing_a_theme_keeps_every_custom_theme() {
        let mut ocean = Theme::dark();
        ocean.accent = gpui::rgb(0x3399ff).into();
        let mut appearance = Appearance::new(ThemeName::Light);
        appearance.register_theme("ocean", ocean);
        assert_eq!(appearance.theme(), Theme::light());
        let three = [
            ThemeName::custom("ocean"),
            ThemeName::Dark,
            ThemeName::Light,
            ThemeName::custom("ocean"),
        ];
        let shown: Vec<Theme> = three
            .into_iter()
            .map(|name| {
                appearance.set_theme(name);
                appearance.theme()
            })
            .collect();
        assert_eq!(shown, [ocean, Theme::dark(), Theme::light(), ocean]);
        assert_eq!(appearance.theme_name(), &ThemeName::custom("ocean"));
        assert_eq!(appearance.custom_themes().count(), 1);
    }

    #[test]
    fn a_custom_name_shows_once_registered() {
        let mut appearance = Appearance::new(ThemeName::custom("paper"));
        assert_eq!(appearance.theme(), Theme::dark());
        let mut paper = Theme::light();
        paper.canvas = gpui::rgb(0xffffff).into();
        appearance.register_theme("paper", paper);
        assert_eq!(appearance.theme(), paper);
        assert_eq!(appearance.theme().brightness, Brightness::Light);
        let mut warmer = paper;
        warmer.accent = gpui::rgb(0xff0000).into();
        appearance.register_theme("paper", warmer);
        assert_eq!(appearance.theme(), warmer);
        assert_eq!(appearance.theme_named(&ThemeName::custom("none")), None);
    }

    #[test]
    fn defaults_hold_without_an_installed_appearance() {
        let appearance = Appearance::default();
        assert_eq!(appearance.theme(), Theme::dark());
        assert_eq!(appearance.fonts.ui.name.as_ref(), "Segoe UI");
        assert_eq!(appearance.fonts.mono.fallbacks.len(), 2);
        assert_eq!(appearance.zoom, 1.0);
    }
}
