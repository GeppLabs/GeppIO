//! Names the workbench views show, as data: a built-in composition is named by a message id
//! and shown in the interface language only at display time (any other library entry shows
//! the user's text); a widget count picks its plural form.
use geppio_i18n::{Locale, Msg, Text, TextArg};

use super::model::Composition;

/// The built-in compositions (`system:<id>`) and the message naming each, in library order.
pub const PRESETS: [(&str, Msg); 3] = [
    ("default", Msg::CompositionsPresetStandard),
    ("focus", Msg::CompositionsPresetFocus),
    ("balanced", Msg::CompositionsPresetBalanced),
];

/// A character that leaves no mark in a name: Unicode white space and the zero-width
/// no-break space U+FEFF. A name made only of them is blank.
pub(crate) fn blank_char(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// The length of a name as its limits count it: characters (Unicode scalar values), what a
/// person counts.
pub(crate) fn name_len(name: &str) -> usize {
    name.chars().count()
}

/// The languages the interface is offered in.
const LOCALES: [Locale; 2] = [Locale::PtBr, Locale::En];

/// The name a library entry shows: a built-in composition's message, else the user's text.
pub fn composition_name(composition: &Composition) -> TextArg {
    match Msg::from_id(&composition.name).filter(|_| composition.system) {
        Some(msg) => msg.into(),
        None => TextArg::Plain(composition.name.clone()),
    }
}

/// The names of the built-in compositions in every interface language, lowercase: an
/// imported composition never takes one of them, whichever language the library shows.
pub fn reserved_names() -> Vec<String> {
    let mut names = Vec::new();
    for (_, msg) in PRESETS {
        for locale in LOCALES {
            names.push(geppio_i18n::text(locale, msg).to_lowercase());
        }
    }
    names
}

/// `count` widgets ("1 widget", "3 widgets").
pub fn widget_count(count: usize) -> Text {
    Text::count(
        count,
        Msg::CommonWidgetCountOne,
        Msg::CommonWidgetCountOther,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::compositions::system_compositions;

    #[test]
    fn presets_are_named_at_display_time() {
        let presets = system_compositions();
        assert_eq!(presets[0].name, "compositions.preset_standard");
        let name = composition_name(&presets[1]).render(Locale::PtBr);
        assert_eq!(name, "Foco");
        assert_eq!(composition_name(&presets[1]).render(Locale::En), "Focus");
        let saved = Composition {
            system: false,
            ..presets[1].clone()
        };
        assert_eq!(
            composition_name(&saved),
            TextArg::Plain("compositions.preset_focus".into())
        );
        let reserved = reserved_names();
        assert!(reserved.contains(&"padrão".to_owned()));
        assert!(reserved.contains(&"balanced".to_owned()));
    }

    #[test]
    fn widget_counts_take_the_singular_for_one() {
        assert_eq!(widget_count(1).render(Locale::PtBr), "1 widget");
        assert_eq!(widget_count(0).render(Locale::PtBr), "0 widgets");
        assert_eq!(widget_count(3).render(Locale::En), "3 widgets");
    }
}
