//! Interface language.
//! - Texts come from the catalogs of `geppio-i18n` by message id ([`Msg`]).
//! - "Idioma do sistema" follows the Windows display language: Portuguese gives pt-BR,
//!   anything else English.
//! - User content (bar and layout names) is never translated.
use std::sync::atomic::{AtomicU8, Ordering};

pub use geppio_i18n::{Locale, Msg};
use gpui::{App, Global, SharedString};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preference {
    #[default]
    Auto,
    PtBr,
    En,
}

impl Preference {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "pt-BR" => Some(Self::PtBr),
            "en" => Some(Self::En),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::PtBr => "pt-BR",
            Self::En => "en",
        }
    }
}

/// The app-wide language choice.
#[derive(Clone, Copy, Debug, Default)]
pub struct I18n {
    pub preference: Preference,
    pub system: Locale,
}

impl Global for I18n {}

impl I18n {
    pub fn locale(&self) -> Locale {
        match self.preference {
            Preference::Auto => self.system,
            Preference::PtBr => Locale::PtBr,
            Preference::En => Locale::En,
        }
    }
}

/// A translator bound to one locale; cheap to copy into render helpers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tr(pub Locale);

impl Tr {
    /// The message in the current language; the static text itself, never a copy.
    pub fn t(self, msg: Msg) -> SharedString {
        SharedString::new_static(geppio_i18n::text(self.0, msg))
    }
    /// The message with `{0}`, `{1}`… replaced by `params` in one pass, so a parameter that
    /// contains `{1}` stays literal.
    pub fn f(self, msg: Msg, params: &[&str]) -> SharedString {
        geppio_i18n::format(self.0, msg, params).into()
    }
    /// Transitional, removed by the last slice of the text Issue: a pt-BR sentence held as
    /// data (a model message, a default name, a notice) in the current language, or the
    /// sentence itself when no catalog entry has it as its pt-BR text.
    pub fn legacy(self, sentence: &str) -> SharedString {
        match geppio_i18n::from_pt_br(sentence) {
            Some(msg) => self.t(msg),
            None => SharedString::from(sentence.to_owned()),
        }
    }
    /// Transitional, like [`Tr::legacy`]: the sentence in the current language with
    /// `{0}`, `{1}`… replaced by `params`.
    pub fn legacy_f(self, sentence: &str, params: &[&str]) -> SharedString {
        let template = geppio_i18n::from_pt_br(sentence)
            .map_or(sentence, |msg| geppio_i18n::text(self.0, msg));
        geppio_i18n::fill(template, params).into()
    }
}

/// The translator for the current language.
pub fn tr(cx: &App) -> Tr {
    Tr(cx.try_global::<I18n>().map_or(Locale::PtBr, I18n::locale))
}

/// The language of the one window, mirrored for render helpers that have no `App`.
static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Installs the language choice as the app global and the render-helper mirror.
pub fn install(cx: &mut App, i18n: I18n) {
    preset(i18n.locale());
    cx.set_global(i18n);
}

/// The translator for the current language, for code that has no `App`.
pub fn current() -> Tr {
    Tr(if CURRENT.load(Ordering::Relaxed) == 1 {
        Locale::En
    } else {
        Locale::PtBr
    })
}

/// Sets the language before the application exists, so that early messages use it.
pub fn preset(locale: Locale) {
    CURRENT.store(u8::from(locale == Locale::En), Ordering::Relaxed);
}

/// The message in the current language, for render helpers.
pub fn t(msg: Msg) -> SharedString {
    current().t(msg)
}

/// Transitional, see [`Tr::legacy`]: a pt-BR sentence held as data, for render helpers.
pub fn legacy(sentence: &str) -> SharedString {
    current().legacy(sentence)
}

/// The system language: Portuguese display language → pt-BR, otherwise English.
pub fn system_locale() -> Locale {
    if crate::platform::portuguese_ui() {
        Locale::PtBr
    } else {
        Locale::En
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_come_from_the_catalogs_by_id() {
        let en = Tr(Locale::En);
        assert_eq!(en.t(Msg::SettingsTitle), "Settings");
        assert_eq!(en.t(Msg::NotificationsTitle), "Notifications");
        assert_eq!(Tr(Locale::PtBr).t(Msg::SettingsTitle), "Configurações");
        assert_eq!(
            Tr(Locale::PtBr).f(Msg::CommonDeleteConfirmTitle, &["Foco"]),
            "Excluir Foco?"
        );
        assert_eq!(Preference::parse("pt-BR"), Some(Preference::PtBr));
        assert_eq!(Preference::parse("fr"), None);
    }

    #[test]
    fn static_text_is_not_copied() {
        for tr in [Tr(Locale::PtBr), Tr(Locale::En)] {
            let shared = tr.t(Msg::CommonClose);
            let text = geppio_i18n::text(tr.0, Msg::CommonClose);
            assert!(std::ptr::eq(shared.as_ref().as_ptr(), text.as_ptr()));
        }
    }

    #[test]
    fn legacy_sentences_resolve_through_their_pt_br_text() {
        let en = Tr(Locale::En);
        assert_eq!(en.legacy("Configurações"), "Settings");
        assert_eq!(en.legacy("Texto que não existe"), "Texto que não existe");
        assert_eq!(Tr(Locale::PtBr).legacy("Configurações"), "Configurações");
        assert_eq!(en.legacy_f("Excluir {0}?", &["Foco"]), "Delete Foco?");
        assert_eq!(
            Tr(Locale::PtBr).legacy_f("{0} e {1}", &["{1}", "b"]),
            "{1} e b"
        );
    }
}
