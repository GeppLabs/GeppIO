//! The vocabulary of a tree: every kind of node with its key, its fields and its children, the
//! minor of each, and the names reserved for later minors. The declaration file and most of the
//! tests go by it, and the tests hold the reader and the writer to it.
//!
//! A reserved name is refused as such, so an author learns that it will exist. When a later
//! minor defines one, a tree of an earlier level still gets `Reserved`, as from a host of
//! that level; `NotInApi` is for a name that was never reserved. The recorded vocabulary holds
//! the answer of each name at 1.1.

use super::draw::Lines;
use crate::limits;

/// A closed set of words, each a member of an enum, under the minor that introduced it.
macro_rules! words {
    ($(#[$doc:meta])* $name:ident {
        $(since $since:literal { $($(#[$member:meta])* $variant:ident = $word:literal,)+ })+
    }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($($(#[$member])* $variant,)+)+ }

        impl $name {
            /// Every member.
            pub const ALL: &[$name] = &[$($($name::$variant,)+)+];
            /// Every member's word, in the order of [`Self::ALL`].
            pub const WORDS: &[&str] = &[$($($word,)+)+];

            /// Its word in a tree.
            pub fn word(self) -> &'static str {
                match self { $($($name::$variant => $word,)+)+ }
            }

            /// The minor that introduced it.
            pub fn since(self) -> u16 {
                match self { $($($name::$variant)|+ => $since,)+ }
            }

            /// The member written `word`.
            pub fn parse(word: &str) -> Option<$name> {
                match word { $($($word => Some($name::$variant),)+)+ _ => None }
            }
        }
    };
}

words! {
    /// A kind of node. Not `#[non_exhaustive]`: the renderer draws every kind, so a new one
    /// does not compile until it does.
    Kind {
        since 1 {
            /// `column`: its children from top to bottom.
            Column = "column",
            /// `row`: its children from start to end.
            Row = "row",
            /// `scroll`: its children from top to bottom, scrolled when they do not fit.
            Scroll = "scroll",
            /// `divider`: a line between two parts.
            Divider = "divider",
            /// `text`: a text.
            Text = "text",
            /// `richText`: a text with its own format, in blocks one under the other.
            RichText = "richText",
            /// `codeBlock`: a code by itself, with the name of its language and a copy control.
            CodeBlock = "codeBlock",
            /// `copyButton`: copies the whole of a `richText`.
            CopyButton = "copyButton",
            /// `icon`: an icon; without a label it is decoration and is not announced.
            Icon = "icon",
            /// `badge`: a short text that stands out.
            Badge = "badge",
            /// `empty`: what a place shows when it has nothing, with buttons to go on.
            Empty = "empty",
            /// `button`.
            Button = "button",
            /// `textField`: one line of text to write in.
            TextField = "textField",
            /// `toggle`: on or off, at once.
            Toggle = "toggle",
            /// `checkbox`: chosen or not.
            Checkbox = "checkbox",
            /// `select`: one of some options, in a menu.
            Select = "select",
            /// `segmented`: one of a few options, side by side.
            Segmented = "segmented",
            /// `list`: rows.
            List = "list",
            /// `listItem`: a row of a list.
            ListItem = "listItem",
            /// `tabs`: parts of which one shows at a time.
            Tabs = "tabs",
            /// `tab`: a part of `tabs`.
            Tab = "tab",
        }
    }
}

words! {
    /// Where a stack puts its children across its direction.
    Align {
        since 1 {
            /// `start`.
            Start = "start",
            /// `center`.
            Center = "center",
            /// `end`.
            End = "end",
            /// `stretch`: as large as the stack.
            Stretch = "stretch",
        }
    }
}

words! {
    /// Where a stack puts its children along its direction.
    Justify {
        since 1 {
            /// `start`.
            Start = "start",
            /// `center`.
            Center = "center",
            /// `end`.
            End = "end",
            /// `between`: the free space between them.
            Between = "between",
        }
    }
}

words! {
    /// What a text is for. Named `variant` in a node: `style` is kept for free drawing.
    TextVariant {
        since 1 {
            /// `body`.
            Body = "body",
            /// `caption`: beside something more important.
            Caption = "caption",
            /// `heading`: names a part, and is announced as a heading.
            Heading = "heading",
            /// `code`: characters of one width.
            Code = "code",
        }
    }
}

words! {
    /// How much a button stands out.
    ButtonVariant {
        since 1 {
            /// `default`.
            Default = "default",
            /// `primary`: the one thing to do here.
            Primary = "primary",
            /// `danger`: what cannot be undone.
            Danger = "danger",
        }
    }
}

words! {
    /// A colour of the person's theme, by what it says.
    ColorToken {
        since 1 {
            /// `text`.
            Text = "text",
            /// `muted`.
            Muted = "muted",
            /// `accent`.
            Accent = "accent",
            /// `success`.
            Success = "success",
            /// `warning`.
            Warning = "warning",
            /// `danger`.
            Danger = "danger",
        }
    }
}

/// What a kind's key is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRule {
    /// It may be left out: a node of this kind keeps nothing from one tree to the next.
    Optional,
    /// Required: events, the focus and the place of a scroll name the node by it. Unique in
    /// the tree outside rows, and inside each row.
    Named,
    /// Required: its parent names it, as a list its rows and `tabs` its tabs. Unique among its
    /// siblings, as every key is.
    Child,
}

/// The value a field holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A [`Text`](super::Text), drawn in so many lines.
    Text(Lines),
    /// A [`Written`](super::Written).
    Written,
    /// A [`Language`](super::Language).
    Language,
    /// A [`Flag`](super::Flag).
    Flag,
    /// A [`Length`](super::Length).
    Length,
    /// A [`Color`](super::Color).
    Color,
    /// An [`Icon`](crate::Icon).
    Icon,
    /// `true` or `false`.
    Bool,
    /// A [`NodeKey`](super::NodeKey).
    Key,
    /// What a person or a program wrote ([`Data`](super::Data)).
    Data,
    /// A whole number, 0 to 2^53 - 1.
    Revision,
    /// A list of options, each with the fields of [`OPTION`].
    Options,
    /// One of these words.
    Words(&'static [&'static str]),
}

/// A field of a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    /// Its name.
    pub name: &'static str,
    /// The minor that introduced it.
    pub since: u16,
    /// Whether every node of the kind holds it.
    pub required: bool,
    /// What it holds.
    pub shape: Shape,
}

const fn required(name: &'static str, shape: Shape) -> Field {
    Field {
        name,
        since: 1,
        required: true,
        shape,
    }
}

const fn optional(name: &'static str, shape: Shape) -> Field {
    Field {
        name,
        since: 1,
        required: false,
        shape,
    }
}

/// The children of a kind that takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Children {
    /// Whether every node of the kind holds the member, empty or not.
    pub required: bool,
    /// The one kind they are, if not any.
    pub only: Option<Kind>,
}

/// A kind's row of the vocabulary.
#[derive(Clone, Copy, Debug)]
pub struct KindSpec {
    /// Its key.
    pub key: KeyRule,
    /// Its own fields, in the order they are read.
    pub fields: &'static [Field],
    /// Its children, if it takes any.
    pub children: Option<Children>,
}

/// A text of one line.
const LINE: Shape = Shape::Text(Lines::One);
/// A text that starts another line after each line feed.
const LINES: Shape = Shape::Text(Lines::Many);

const COLUMN: &[Field] = &[
    optional("gap", Shape::Length),
    optional("padding", Shape::Length),
    optional("align", Shape::Words(Align::WORDS)),
    optional("justify", Shape::Words(Justify::WORDS)),
    optional("grow", Shape::Bool),
];
const ROW: &[Field] = &[
    optional("gap", Shape::Length),
    optional("padding", Shape::Length),
    optional("align", Shape::Words(Align::WORDS)),
    optional("justify", Shape::Words(Justify::WORDS)),
    optional("grow", Shape::Bool),
    optional("wrap", Shape::Bool),
];
const TEXT: &[Field] = &[
    required("text", LINES),
    optional("variant", Shape::Words(TextVariant::WORDS)),
    optional("color", Shape::Color),
    optional("wrap", Shape::Bool),
];
const RICH_TEXT: &[Field] = &[
    required("text", Shape::Written),
    optional("growing", Shape::Flag),
];
const CODE_BLOCK: &[Field] = &[
    required("text", Shape::Written),
    optional("language", Shape::Language),
    optional("growing", Shape::Flag),
];
const COPY_BUTTON: &[Field] = &[required("of", Shape::Key)];
const ICON: &[Field] = &[
    required("icon", Shape::Icon),
    optional("color", Shape::Color),
    optional("label", LINE),
];
const BADGE: &[Field] = &[required("text", LINE), optional("color", Shape::Color)];
const EMPTY: &[Field] = &[
    required("title", LINE),
    optional("body", LINES),
    optional("icon", Shape::Icon),
];
const BUTTON: &[Field] = &[
    required("label", LINE),
    optional("icon", Shape::Icon),
    optional("iconOnly", Shape::Bool),
    optional("variant", Shape::Words(ButtonVariant::WORDS)),
    optional("disabled", Shape::Flag),
];
const TEXT_FIELD: &[Field] = &[
    required("label", LINE),
    optional("value", Shape::Data),
    optional("placeholder", LINE),
    optional("disabled", Shape::Flag),
    optional("revision", Shape::Revision),
];
const SWITCH: &[Field] = &[
    required("label", LINE),
    required("value", Shape::Bool),
    optional("disabled", Shape::Flag),
    optional("revision", Shape::Revision),
];
const CHOICE: &[Field] = &[
    required("label", LINE),
    required("options", Shape::Options),
    optional("value", Shape::Key),
    optional("disabled", Shape::Flag),
    optional("revision", Shape::Revision),
];
const LIST: &[Field] = &[
    required("label", LINE),
    optional("selected", Shape::Key),
    optional("revision", Shape::Revision),
];
const LIST_ITEM: &[Field] = &[required("name", LINE)];
const TABS: &[Field] = &[
    required("label", LINE),
    required("value", Shape::Key),
    optional("revision", Shape::Revision),
];
const TAB: &[Field] = &[required("label", LINE)];

/// The fields of an option of `select` and `segmented`.
pub const OPTION: &[Field] = &[
    required("key", Shape::Key),
    required("label", LINE),
    optional("disabled", Shape::Flag),
];

const ANY: Option<Children> = Some(Children {
    required: true,
    only: None,
});

/// The children of one kind.
const fn only(kind: Kind, required: bool) -> Option<Children> {
    Some(Children {
        required,
        only: Some(kind),
    })
}

impl Kind {
    /// Its row of the vocabulary.
    pub fn spec(self) -> KindSpec {
        use KeyRule::{Child, Named, Optional};
        let (key, fields, children): (KeyRule, &'static [Field], Option<Children>) = match self {
            Kind::Column => (Optional, COLUMN, ANY),
            Kind::Row => (Optional, ROW, ANY),
            Kind::Scroll => (Named, &[], ANY),
            Kind::Divider => (Optional, &[], None),
            Kind::Text => (Optional, TEXT, None),
            Kind::RichText => (Named, RICH_TEXT, None),
            Kind::CodeBlock => (Named, CODE_BLOCK, None),
            Kind::CopyButton => (Named, COPY_BUTTON, None),
            Kind::Icon => (Optional, ICON, None),
            Kind::Badge => (Optional, BADGE, None),
            Kind::Empty => (Optional, EMPTY, only(Kind::Button, false)),
            Kind::Button => (Named, BUTTON, None),
            Kind::TextField => (Named, TEXT_FIELD, None),
            Kind::Toggle | Kind::Checkbox => (Named, SWITCH, None),
            Kind::Select | Kind::Segmented => (Named, CHOICE, None),
            Kind::List => (Named, LIST, only(Kind::ListItem, true)),
            Kind::ListItem => (Child, LIST_ITEM, ANY),
            Kind::Tabs => (Named, TABS, only(Kind::Tab, true)),
            // Only the open tab needs its children.
            Kind::Tab => (
                Child,
                TAB,
                Some(Children {
                    required: false,
                    only: None,
                }),
            ),
        };
        KindSpec {
            key,
            fields,
            children,
        }
    }

    /// The most options or tabs that a node of it has, if it shows all of them at once. Any other
    /// kind has as many children and options as the tree has nodes.
    pub fn most(self) -> Option<usize> {
        match self {
            Kind::Segmented => Some(limits::SEGMENTS),
            Kind::Tabs => Some(limits::TABS),
            _ => None,
        }
    }
}

/// Kinds a later minor will define, or this one while it is open: those of a conversation
/// (`card`, `link`, `progress`, `section`, `textArea`, `transcript`), those of the engines
/// (`comparison`, `editor`, `terminal`, `tree`) and those of free drawing (`box`, `canvas`,
/// `image`, `shape`). One that a later minor defines stays here: a tree of an earlier minor that
/// uses it is still refused as reserved.
pub const RESERVED_KINDS: &[&str] = &[
    "box",
    "canvas",
    "card",
    "comparison",
    "editor",
    "image",
    "link",
    "progress",
    "section",
    "shape",
    "terminal",
    "textArea",
    "transcript",
    "tree",
];

/// Fields of any node a later minor will define: `style`, `states`, `transition` and `animate`
/// (free drawing), `live` (announces a change), `source` and `template` (rows from a source)
/// and `menu`. A minor that defines one reads it only from its own level on: below it the name
/// is still refused here.
pub const RESERVED_FIELDS: &[&str] = &[
    "animate",
    "live",
    "menu",
    "source",
    "states",
    "style",
    "template",
    "transition",
];

/// Members of a text a later minor will define: `time`, a moment the host writes in the
/// person's language and keeps current. Below the minor that defines one it is still refused
/// here, as a field is.
pub const RESERVED_IN_TEXT: &[&str] = &["time"];
