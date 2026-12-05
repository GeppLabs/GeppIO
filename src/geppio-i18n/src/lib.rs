//! The interface text of GeppIO: message ids, the English and pt-BR catalogs, and positional
//! formatting.
//!
//! The catalogs are `locales/en.json` (the reference) and `locales/pt-BR.json`: flat JSON
//! objects from an id such as `bars.archive_title` to its text. The build script checks
//! them and generates [`Msg`], one variant per id, with one static text table per language,
//! so a missing or mistyped id does not compile and a lookup is an array index that
//! allocates nothing.
//!
//! Placeholders are positional, `{0}`, `{1}`…; both texts of an id hold the same ones.

mod format;
mod reverse;

mod messages {
    include!(concat!(env!("OUT_DIR"), "/messages.rs"));
}

pub use format::fill;
pub use messages::Msg;

/// A language the interface is offered in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Locale {
    #[default]
    PtBr,
    En,
}

impl Msg {
    /// The message's id, such as `common.close`.
    pub fn id(self) -> &'static str {
        messages::IDS[self as usize]
    }

    /// The message with this id, if there is one.
    pub fn from_id(id: &str) -> Option<Self> {
        messages::IDS
            .binary_search(&id)
            .ok()
            .map(|index| Self::ALL[index])
    }
}

/// The text of `msg` in `locale`.
pub fn text(locale: Locale, msg: Msg) -> &'static str {
    match locale {
        Locale::PtBr => messages::PT_BR[msg as usize],
        Locale::En => messages::EN[msg as usize],
    }
}

/// The text of `msg` in `locale` with its placeholders replaced by `args` (see [`fill`]).
pub fn format(locale: Locale, msg: Msg, args: &[&str]) -> String {
    fill(text(locale, msg), args)
}

/// The message whose pt-BR text is exactly `sentence`.
///
/// Transitional: it serves the lookups whose key is still a pt-BR sentence held as data,
/// and goes away with them.
pub fn from_pt_br(sentence: &str) -> Option<Msg> {
    reverse::lookup(sentence)
}

#[cfg(test)]
mod tests;
