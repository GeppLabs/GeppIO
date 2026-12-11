//! A message with its arguments: what model code hands to a view instead of a sentence.

use crate::{Locale, Msg, fill, number, text};

/// A message and the values of its placeholders, rendered in a language only at the view.
///
/// `Text::new(Msg::GitStaged)` is a fixed text; `Text::new(Msg::SearchResults).arg(3)`
/// fills `{0}` with `3`; an argument can itself be a `Text` (or a `Msg`), rendered in the
/// same language, or a [`TextArg::Number`], written with that language's digit grouping.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Text {
    msg: Msg,
    args: Vec<TextArg>,
}

/// The value of one placeholder: a plain string shown as written (a name, a number, a
/// path), or another message rendered in the same language. A field that holds either (a
/// widget title: a message for a built-in widget, the plugin's own text for a plugin
/// widget) uses it too.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TextArg {
    Plain(String),
    Text(Text),
    /// A whole number written with the language's digit grouping ([`number`]): `100,000` in
    /// English, `100.000` in pt-BR.
    Number(u64),
}

impl Text {
    /// The message without arguments.
    pub const fn new(msg: Msg) -> Self {
        Self {
            msg,
            args: Vec::new(),
        }
    }

    /// The message with `args` for `{0}`, `{1}`… in order.
    pub fn with<A: Into<TextArg>>(msg: Msg, args: impl IntoIterator<Item = A>) -> Self {
        Self {
            msg,
            args: args.into_iter().map(Into::into).collect(),
        }
    }

    /// `one` when `count` is exactly 1, else `other`, with the count as `{0}`.
    pub fn count(count: usize, one: Msg, other: Msg) -> Self {
        Self::new(plural(count, one, other)).arg(count)
    }

    /// [`Self::count`] with the count written in the language's digit grouping
    /// ([`TextArg::Number`]).
    pub fn count_grouped(count: usize, one: Msg, other: Msg) -> Self {
        Self::new(plural(count, one, other)).arg(TextArg::grouped(count))
    }

    /// This text with one more argument, for the next placeholder.
    #[must_use]
    pub fn arg(mut self, arg: impl Into<TextArg>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn msg(&self) -> Msg {
        self.msg
    }

    pub fn args(&self) -> &[TextArg] {
        &self.args
    }

    /// The sentence in `locale`: the message's text with each `{n}` replaced, in one pass,
    /// by the `n`th argument rendered in the same language.
    pub fn render(&self, locale: Locale) -> String {
        let args: Vec<String> = self.args.iter().map(|arg| arg.render(locale)).collect();
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        fill(text(locale, self.msg), &refs)
    }
}

impl TextArg {
    /// `count` as a [`TextArg::Number`].
    pub fn grouped(count: usize) -> Self {
        Self::Number(u64::try_from(count).unwrap_or(u64::MAX))
    }

    pub fn render(&self, locale: Locale) -> String {
        match self {
            Self::Plain(value) => value.clone(),
            Self::Text(text) => text.render(locale),
            Self::Number(value) => number(locale, *value),
        }
    }
}

/// The plural form for `count`: `one` when it is exactly 1, else `other` (0 included). Both
/// languages the interface is offered in split their forms this way.
pub fn plural(count: usize, one: Msg, other: Msg) -> Msg {
    if count == 1 { one } else { other }
}

impl From<Msg> for Text {
    fn from(msg: Msg) -> Self {
        Self::new(msg)
    }
}

impl From<Text> for TextArg {
    fn from(text: Text) -> Self {
        Self::Text(text)
    }
}

impl From<Msg> for TextArg {
    fn from(msg: Msg) -> Self {
        Self::Text(Text::new(msg))
    }
}

impl From<String> for TextArg {
    fn from(value: String) -> Self {
        Self::Plain(value)
    }
}

impl From<&str> for TextArg {
    fn from(value: &str) -> Self {
        Self::Plain(value.to_owned())
    }
}

impl From<&String> for TextArg {
    fn from(value: &String) -> Self {
        Self::Plain(value.clone())
    }
}

impl From<char> for TextArg {
    fn from(value: char) -> Self {
        Self::Plain(value.to_string())
    }
}

/// Numbers are shown as Rust writes them: digits only, no grouping.
macro_rules! numbers {
    ($($number:ty),*) => {$(
        impl From<$number> for TextArg {
            fn from(value: $number) -> Self {
                Self::Plain(value.to_string())
            }
        }
    )*};
}

numbers!(u8, u16, u32, u64, usize, i32, i64);
