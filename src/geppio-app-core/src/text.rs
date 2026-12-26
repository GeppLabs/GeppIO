//! Interface language.
//! - Texts come from the catalogs of `geppio-i18n` by message id ([`Msg`]).
//! - "Idioma do sistema" follows the Windows display language: Portuguese gives pt-BR,
//!   anything else English.
//! - User content (bar and layout names) is never translated.
pub use geppio_i18n::{Locale, Msg, Text, TextArg};
use geppui::editor::words::{blank, unseen};
use geppui::{own_lines, own_order};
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

/// The app-wide language choice: [`install`] sets it and [`choice`] says it.
#[derive(Clone, Copy, Debug, Default)]
pub struct I18n {
    pub preference: Preference,
    pub system: Locale,
}

/// The choice as the application's global. Its type is this module's, so [`install`] is the only
/// way to change it, with the mirror and GeppUI's texts.
struct Installed(I18n);

impl Global for Installed {}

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
    /// contains `{1}` stays literal. One can come from outside, such as a file's name: what could
    /// move, cover or hide the text around it is a mark ([`own_order`]), here and in the two below.
    /// Only the message's own words begin a new line.
    pub fn f(self, msg: Msg, params: &[&str]) -> SharedString {
        if !params
            .iter()
            .any(|p| p.contains(|c: char| unseen(c) || blank(c)))
        {
            return geppio_i18n::format(self.0, msg, params).into();
        }
        let params = params.iter().map(|param| own_order(param.to_string()));
        self.filled(msg, params.collect())
    }
    /// A letter that nobody sees and that is harmless in its argument can move something beside
    /// the letters of another one, so the whole is looked at too.
    fn filled(self, msg: Msg, args: Vec<SharedString>) -> SharedString {
        let args: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
        own_lines(geppio_i18n::format(self.0, msg, &args))
    }
    /// A message with its arguments (from the model) in the current language; a text
    /// without arguments is the static text itself, never a copy.
    pub fn text(self, text: &Text) -> SharedString {
        if text.args().is_empty() {
            self.t(text.msg())
        } else {
            let args = text.args().iter().map(|arg| self.arg(arg));
            self.filled(text.msg(), args.collect())
        }
    }
    /// A message or a plain value (a widget title that is either a catalog message or a
    /// plugin's own text) in the current language.
    pub fn arg(self, arg: &TextArg) -> SharedString {
        match arg {
            TextArg::Plain(value) => own_order(value.clone()),
            TextArg::Text(text) => self.text(text),
            TextArg::Number(_) => arg.render(self.0).into(),
        }
    }
    /// A local date and time as the current language writes it.
    pub fn date_time(self, at: geppio_i18n::DateTime) -> SharedString {
        geppio_i18n::date_time(self.0, at).into()
    }
}

/// The translator for the current language.
pub fn tr(cx: &App) -> Tr {
    let installed = cx.try_global::<Installed>();
    Tr(installed.map_or(Locale::PtBr, |choice| choice.0.locale()))
}

/// The language choice installed last; the default before the first.
pub fn choice(cx: &App) -> I18n {
    cx.try_global::<Installed>()
        .map_or_else(I18n::default, |choice| choice.0)
}

/// The language of the one window, mirrored for render helpers that have no `App`: `1` for
/// English, `0` for pt-BR. In the unit tests it belongs to the thread, so code that reads it
/// on a thread of its own gets the window's language in the application (its automation
/// build included) but pt-BR in the unit tests.
mod mirror {
    #[cfg(not(any(test, feature = "test-support")))]
    use std::sync::atomic::{AtomicU8, Ordering};

    #[cfg(not(any(test, feature = "test-support")))]
    static CURRENT: AtomicU8 = AtomicU8::new(0);

    #[cfg(any(test, feature = "test-support"))]
    thread_local! {
        /// In the tests, the mirror belongs to the thread: each test's application runs on
        /// its own test thread, and tests open windows in either language side by side.
        static CURRENT: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    }

    #[cfg(not(any(test, feature = "test-support")))]
    pub(super) fn get() -> u8 {
        CURRENT.load(Ordering::Relaxed)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn get() -> u8 {
        CURRENT.get()
    }

    #[cfg(not(any(test, feature = "test-support")))]
    pub(super) fn set(value: u8) {
        CURRENT.store(value, Ordering::Relaxed);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn set(value: u8) {
        CURRENT.set(value);
    }
}

/// Installs the language choice as the app global and the render-helper mirror, and gives
/// the libraries their texts in that language.
pub fn install(cx: &mut App, i18n: I18n) {
    preset(i18n.locale());
    cx.set_global(Installed(i18n));
    labels(Tr(i18n.locale())).install(cx);
}

/// GeppUI's own texts in `tr`'s language: a dialog's close button, a framed text input's
/// clear button, the message of a required field left empty, a spacing guide's measure and
/// the code editor's texts.
fn labels(tr: Tr) -> geppui::Labels {
    geppui::Labels {
        close: tr.t(Msg::CommonClose),
        clear: tr.t(Msg::CommonClear),
        value_missing: tr.t(Msg::CommonFieldRequired),
        spacing: tr.t(Msg::EditGuideSpacing),
        editor: editor_labels(tr),
    }
}

/// The code editor's find widget and read-only notice in `tr`'s language.
fn editor_labels(tr: Tr) -> geppui::EditorLabels {
    geppui::EditorLabels {
        find: tr.t(Msg::EditorFind),
        replace: tr.t(Msg::CommonReplace),
        find_replace: tr.t(Msg::EditorFindReplace),
        match_case: tr.t(Msg::EditorMatchCase),
        whole_word: tr.t(Msg::EditorWholeWord),
        regex: tr.t(Msg::EditorRegex),
        previous: tr.t(Msg::EditorPreviousMatch),
        next: tr.t(Msg::EditorNextMatch),
        in_selection: tr.t(Msg::EditorFindInSelection),
        close: tr.t(Msg::EditorCloseFind),
        toggle_replace: tr.t(Msg::EditorToggleReplace),
        replace_one: tr.t(Msg::EditorReplaceOne),
        replace_all: tr.t(Msg::EditorReplaceAll),
        preserve_case: tr.t(Msg::EditorPreserveCase),
        no_results: tr.t(Msg::EditorNoResults),
        count: tr.t(Msg::EditorMatchCount),
        history_hint: tr.t(Msg::EditorHistoryHint),
        read_only: tr.t(Msg::EditorReadOnly),
        match_case_glyph: tr.t(Msg::EditorMatchCaseGlyph),
        whole_word_glyph: tr.t(Msg::EditorWholeWordGlyph),
        regex_glyph: tr.t(Msg::EditorRegexGlyph),
        preserve_case_glyph: tr.t(Msg::EditorPreserveCaseGlyph),
    }
}

/// The translator for the current language, for code that has no `App`; in the tests, the
/// language last set on the calling thread.
pub fn current() -> Tr {
    Tr(if mirror::get() == 1 {
        Locale::En
    } else {
        Locale::PtBr
    })
}

/// Sets the language before the application exists, so that early messages use it. Once it exists,
/// [`install`] does: this alone would leave the choice and GeppUI's texts in the old one.
pub fn preset(locale: Locale) {
    mirror::set(u8::from(locale == Locale::En));
}

/// The message in the current language, for render helpers.
pub fn t(msg: Msg) -> SharedString {
    current().t(msg)
}

/// The message with its parameters in the current language, for render helpers ([`Tr::f`]).
pub fn f(msg: Msg, params: &[&str]) -> SharedString {
    current().f(msg, params)
}

/// A message with its arguments in the current language, for render helpers.
pub fn text(text: &Text) -> SharedString {
    current().text(text)
}

/// The system language: Portuguese display language → pt-BR, otherwise English.
pub fn system_locale() -> Locale {
    if geppio_platform::portuguese_ui() {
        Locale::PtBr
    } else {
        Locale::En
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name can hold a character that turns the text after it, the message's own words too.
    #[test]
    fn a_name_does_not_turn_the_message_around_it() {
        let en = Tr(Locale::En);
        let (name, shown) = ("photo\u{202e}gpj.txt", "photo\u{fffd}gpj.txt");
        let expected = format!("Delete {shown}?");
        assert_eq!(en.f(Msg::CommonDeleteConfirmTitle, &[name]), expected);
        let text = Text::with(Msg::CommonDeleteConfirmTitle, [name]);
        assert_eq!(en.text(&text), expected);
        assert_eq!(en.arg(&TextArg::Text(text)), expected);
        assert_eq!(en.arg(&TextArg::Plain(name.into())), shown);
        // A name has one line, whatever is in it; the message's own line breaks stay.
        let path = "a\nb\u{85}c";
        let text = Text::new(Msg::DocumentsUnsavedDetailFile).arg(path);
        for detail in [
            en.f(Msg::DocumentsUnsavedDetailFile, &[path]),
            en.text(&text),
        ] {
            let first = detail.split("\n\n").next();
            assert_eq!(first, Some("File: a\u{fffd}b\u{fffd}c"), "{detail:?}");
        }
        // A blank letter is one beside a right-to-left letter, also of another argument.
        let msg = Msg::CompositionsDependencyReason;
        let filled = |args: [&str; 2]| (en.f(msg, &args), en.text(&Text::with(msg, args)));
        let (one, other) = filled(["\u{5d0}", "\u{3164}1 - 2"]);
        assert!(one.contains("\u{fffd}1 - 2") && one == other, "{one:?}");
        let (one, other) = filled(["a", "\u{3164}1 - 2"]);
        assert!(one.contains("\u{3164}1 - 2") && one == other, "{one:?}");
    }

    /// The contract of the plugins calls more characters invisible, and marks them in a plugin's
    /// text: they are blank, join letters or have no meaning of their own. They neither cover
    /// nor break what is beside them, nor move it, but for the controls of Egyptian hieroglyphs,
    /// which are rare. So a name from outside keeps them.
    #[test]
    fn what_is_a_mark_in_a_name_is_one_in_a_plugin_s_text() {
        for c in ('\0'..=char::MAX).filter(|c| unseen(*c)) {
            assert!(geppio_plugin_api::text::invisible(c), "{c:?}");
        }
    }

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
    fn a_language_set_on_another_thread_leaves_this_threads_language() {
        for (here, there) in [(Locale::En, Locale::PtBr), (Locale::PtBr, Locale::En)] {
            preset(here);
            std::thread::spawn(move || preset(there))
                .join()
                .expect("the other thread sets its language");
            assert_eq!(current(), Tr(here));
        }
    }
}
