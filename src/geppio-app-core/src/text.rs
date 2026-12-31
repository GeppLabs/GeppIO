//! Interface language.
//! - Texts come from the catalogs of `geppio-i18n` by message id ([`Msg`]).
//! - "Idioma do sistema" follows the Windows display language: Portuguese gives pt-BR,
//!   anything else English.
//! - User content (bar and layout names) is never translated.
pub use geppio_i18n::{Locale, Msg, Text, TextArg};
use geppui::editor::words::{blank, turns, unseen};
use geppui::own_order;
use gpui::{App, Global, SharedString, Subscription};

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

/// What follows a name with a right-to-left letter where more text comes after it: a letter that
/// goes from the left to the right, as the messages of both languages do, and that nobody sees.
/// Without it such a name takes the numbers and the signs after it along, and another such name.
const AFTER: char = '\u{200e}';

/// `text`, already as it is shown ([`own_order`]), with [`AFTER`] right after it if it has a
/// right-to-left letter. In a path each part is such a name, or its parts would trade places.
fn followed(text: &str) -> String {
    let mut shown = String::with_capacity(text.len() + AFTER.len_utf8());
    for piece in text.split_inclusive(['/', '\\']) {
        let part = piece.trim_end_matches(['/', '\\']);
        shown.push_str(part);
        if part.contains(turns) && !part.ends_with(AFTER) {
            shown.push(AFTER);
        }
        shown.push_str(&piece[part.len()..]);
    }
    shown
}

/// `texts`, each already as it is shown, as they stand in one line with others. Without a
/// right-to-left letter in any, they are the same. With one, a letter that nobody sees ([`blank`])
/// could move what is beside it, in another text too, and is a mark; and see [`followed`].
fn apart(texts: Vec<SharedString>) -> Vec<SharedString> {
    if !texts.iter().any(|text| text.contains(turns)) {
        return texts;
    }
    let apart = |text: SharedString| followed(&text.replace(blank, "\u{fffd}")).into();
    texts.into_iter().map(apart).collect()
}

/// Names from outside as they are shown in one line with each other, where no message holds them.
pub fn beside(names: &[&str]) -> Vec<SharedString> {
    let names = names.iter().map(|name| own_order(name.to_string()));
    apart(names.collect())
}

/// [`beside`], with `between` between them.
pub fn joined(names: &[&str], between: &str) -> SharedString {
    beside(names).join(between).into()
}

/// A path or a branch from outside as it is shown alone: [`own_order`], with its parts in their
/// order.
pub fn own_path(path: &str) -> SharedString {
    let path = own_order(path.to_owned());
    if path.contains(turns) {
        followed(&path).into()
    } else {
        path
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
    /// move, cover or hide the text around it is a mark ([`own_order`]), here and in the two below,
    /// and one from right to left moves nothing after it ([`AFTER`]). Only the message's own words
    /// begin a new line. A message is no parameter: what this module put into it would be a mark.
    /// It is an argument of a [`Text`].
    pub fn f(self, msg: Msg, params: &[&str]) -> SharedString {
        let looked_at = |c: char| unseen(c) || turns(c);
        if !params.iter().any(|param| param.contains(looked_at)) {
            return geppio_i18n::format(self.0, msg, params).into();
        }
        let params = params.iter().map(|param| own_order(param.to_string()));
        self.filled(msg, params.collect())
    }
    /// [`Self::f`] with arguments that are already as they are shown.
    fn filled(self, msg: Msg, args: Vec<SharedString>) -> SharedString {
        let args = apart(args);
        let args: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
        geppio_i18n::format(self.0, msg, &args).into()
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
    /// [`Self::arg`] where a plain value is a path ([`own_path`]).
    pub fn path(self, arg: &TextArg) -> SharedString {
        match arg {
            TextArg::Plain(path) => own_path(path),
            _ => self.arg(arg),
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
/// clear button, the message of a required field left empty, a spacing guide's measure, the
/// code editor's texts and those beside a formatted text.
fn labels(tr: Tr) -> geppui::Labels {
    geppui::Labels {
        close: tr.t(Msg::CommonClose),
        clear: tr.t(Msg::CommonClear),
        value_missing: tr.t(Msg::CommonFieldRequired),
        spacing: tr.t(Msg::EditGuideSpacing),
        to_the_end: tr.t(Msg::CommonToTheEnd),
        new_below: tr.t(Msg::CommonNewBelow),
        editor: editor_labels(tr),
        rich_text: rich_text_labels(tr),
    }
}

/// The controls of a code in a formatted text and what is said of its parts, in `tr`'s language.
/// The lines that they count are never fewer than 24, so the texts have no form for one.
fn rich_text_labels(tr: Tr) -> geppui::RichTextLabels {
    geppui::RichTextLabels {
        code: tr.t(Msg::RichTextCode),
        code_in: tr.t(Msg::RichTextCodeIn),
        table: tr.t(Msg::RichTextTable),
        quotation: tr.t(Msg::RichTextQuotation),
        copy: tr.t(Msg::RichTextCopy),
        copy_all: tr.t(Msg::RichTextCopyAll),
        copied: tr.t(Msg::RichTextCopied),
        show_all: tr.t(Msg::RichTextShowAll),
        show_fewer: tr.t(Msg::RichTextShowFewer),
        cut: tr.t(Msg::RichTextCut),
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

/// Calls `heard` each time a choice is installed, with its language, once what installed it is
/// over: for what keeps texts worked out in one, instead of asking for them as it draws.
pub fn on_install(cx: &mut App, mut heard: impl FnMut(Locale, &mut App) + 'static) -> Subscription {
    cx.observe_global::<Installed>(move |cx| heard(choice(cx).locale(), cx))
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

    /// What comes after a name that goes from right to left stays after it.
    #[test]
    fn what_follows_a_name_goes_as_the_message_does() {
        let en = Tr(Locale::En);
        let (one, two) = (
            Msg::CommonDeleteConfirmTitle,
            Msg::CompositionsDependencyReason,
        );
        let both = |args: [&str; 2]| {
            let filled = en.f(two, &args);
            assert_eq!(en.text(&Text::with(two, args)), filled);
            filled
        };
        assert_eq!(en.f(one, &["\u{5d0}"]), "Delete \u{5d0}\u{200e}?");
        assert_eq!(both(["\u{5d0}", "1"]), "\u{5d0}\u{200e} \u{2014} 1");
        assert_eq!(both(["1", "\u{628}"]), "1 \u{2014} \u{628}\u{200e}");
        let names = "\u{5d0}\u{200e} \u{2014} \u{628}\u{200e}";
        assert_eq!(both(["\u{5d0}", "\u{628}"]), names);
        assert_eq!(joined(&["\u{5d0}", "\u{628}"], " \u{2014} "), names);
        // The same letter in a name is not this module's, and is seen.
        let own = ["\u{5d0}\u{200e}", "a\u{200e}"];
        let shown = "\u{5d0}\u{fffd}\u{200e} \u{2014} a\u{fffd}";
        assert_eq!(both(own), shown);
        assert_eq!(joined(&own, " \u{2014} "), shown);
        // A message in another one is looked at once.
        let inner = Text::with(one, [own[0]]);
        let whole = Text::new(two).arg(inner.clone()).arg("1");
        let shown = "Delete \u{5d0}\u{fffd}\u{200e}?\u{200e} \u{2014} 1";
        assert_eq!(en.text(&whole), shown);
        assert_eq!(en.filled(two, vec![en.text(&inner), "1".into()]), shown);
        // A name that stands alone has nothing after it.
        assert_eq!(en.arg(&"\u{5d0}".into()), "\u{5d0}");
    }

    /// Each part of a path goes its own way, and the parts stand in the order of the path.
    #[test]
    fn the_parts_of_a_path_keep_their_order() {
        let en = Tr(Locale::En);
        for (path, shown) in [
            ("src/\u{5d0}/1/b.txt", "src/\u{5d0}\u{200e}/1/b.txt"),
            (
                "C:\\\u{5d0} 1\\\u{628}\\",
                "C:\\\u{5d0} 1\u{200e}\\\u{628}\u{200e}\\",
            ),
            ("/\u{5d0}", "/\u{5d0}\u{200e}"),
            // One that the path brings is seen, and so is a blank letter beside such a part.
            (
                "\u{5d0}\u{200e}/\u{3164}1",
                "\u{5d0}\u{fffd}\u{200e}/\u{fffd}1",
            ),
            ("src/a\u{200e}/1", "src/a\u{fffd}/1"),
            ("src/\u{3164}/1", "src/\u{3164}/1"),
        ] {
            assert_eq!(own_path(path), shown);
            assert_eq!(en.path(&path.into()), shown);
            assert_eq!(joined(&[path], ""), shown);
            let message = format!("Delete {shown}?");
            assert_eq!(en.f(Msg::CommonDeleteConfirmTitle, &[path]), message);
            // In another message it is followed too, unless its last part has no such letter.
            let inner = Text::with(Msg::CommonDeleteConfirmTitle, [path]);
            let after = if shown.ends_with(AFTER) {
                "\u{200e}"
            } else {
                ""
            };
            let outer = Text::new(Msg::CommonDeleteConfirmTitle).arg(inner);
            assert_eq!(en.text(&outer), format!("Delete {message}{after}?"));
        }
        assert_eq!(en.path(&Msg::CommonClose.into()), "Close");
    }

    /// No message changes but one with a name of such a script, and the messages have none.
    #[test]
    fn a_message_without_a_right_to_left_letter_is_as_it_is_written() {
        let args = ["a.txt", "1 - 2", "\u{e9}\t\u{4e00}", "b\u{3164}"];
        for locale in [Locale::En, Locale::PtBr] {
            for msg in Msg::ALL {
                let written = geppio_i18n::format(locale, msg, &args);
                assert!(!written.contains(turns), "{written}");
                assert_eq!(Tr(locale).f(msg, &args), written);
                assert_eq!(Tr(locale).text(&Text::with(msg, args)), written);
            }
        }
        assert_eq!(joined(&args, "/"), args.join("/"));
        assert_eq!(own_path("a/\u{3164}/1"), "a/\u{3164}/1");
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
    fn a_formatted_text_has_its_texts_in_both_languages() {
        let en = rich_text_labels(Tr(Locale::En));
        assert_eq!(en, geppui::RichTextLabels::default());
        let pt = rich_text_labels(Tr(Locale::PtBr));
        let some = [&pt.copy, &pt.copy_all, &pt.copied, &pt.show_fewer];
        let texts = [
            "Copiar",
            "Copiar todas as {0} linhas",
            "Copiado",
            "Mostrar {0} linhas",
        ];
        assert_eq!(some, texts);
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
