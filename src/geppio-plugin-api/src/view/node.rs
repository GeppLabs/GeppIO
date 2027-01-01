//! A checked node: what it is ([`Content`]), its key, whether it shows and its children. A field
//! that was left out holds its default. Only the reader builds a node and nothing changes one
//! after; no name of the interface framework appears here, so a renderer may draw it node by
//! node or as one drawing.

use alloc::vec::Vec;

use super::kind::{Align, ButtonVariant, Justify, Kind, TextVariant};
use super::value::{Color, Data, Flag, Language, Length, NodeKey, Text, Written};
use crate::icon::Icon;

/// A node of a tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub(super) key: Option<NodeKey>,
    pub(super) visible: Flag,
    pub(super) content: Content,
    pub(super) children: Vec<Node>,
}

/// What a node is, with the fields of its kind. Not `#[non_exhaustive]`: the renderer draws
/// every kind.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// `column`.
    Column(Stack),
    /// `row`.
    Row(Stack),
    /// `scroll`.
    Scroll,
    /// `divider`.
    Divider,
    /// `text`.
    Text(TextNode),
    /// `richText`.
    RichText(RichTextNode),
    /// `codeBlock`.
    CodeBlock(CodeBlockNode),
    /// `copyButton`.
    CopyButton(CopyButtonNode),
    /// `icon`.
    Icon(IconNode),
    /// `badge`.
    Badge(BadgeNode),
    /// `empty`.
    Empty(EmptyNode),
    /// `button`.
    Button(ButtonNode),
    /// `textField`.
    TextField(TextFieldNode),
    /// `toggle`.
    Toggle(SwitchNode),
    /// `checkbox`.
    Checkbox(SwitchNode),
    /// `select`.
    Select(ChoiceNode),
    /// `segmented`.
    Segmented(ChoiceNode),
    /// `list`.
    List(ListNode),
    /// `listItem`.
    ListItem(ListItemNode),
    /// `tabs`.
    Tabs(TabsNode),
    /// `tab`.
    Tab(TabNode),
}

/// The fields of `column` and `row`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Stack {
    /// Between two children.
    pub gap: Length,
    /// Inside its four sides.
    pub padding: Length,
    /// Across its direction: `stretch` in a column and `center` in a row, unless it says.
    pub align: Align,
    /// Along its direction.
    pub justify: Justify,
    /// Whether it takes the free space of the stack it is in.
    pub grow: bool,
    /// Whether children that do not fit go on in another line (`row` only).
    pub wrap: bool,
}

/// The fields of `text`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextNode {
    /// What it says.
    pub text: Text,
    /// What it is for.
    pub variant: TextVariant,
    /// Its colour, if not that of its variant.
    pub color: Option<Color>,
    /// Whether a line that does not fit goes on in another; if not, it is cut at its end. A
    /// line feed starts another line in both.
    pub wrap: bool,
}

/// The fields of `richText`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RichTextNode {
    /// What it says, with the signs of its format.
    pub text: Written,
    /// Whether more of it is to come: a code at its end is then not whole, and is not copied.
    pub growing: Flag,
}

/// The fields of `codeBlock`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct CodeBlockNode {
    /// The code.
    pub text: Written,
    /// What it is written in, if that is said.
    pub language: Option<Language>,
    /// Whether more of it is to come: it is then not whole, and is not copied.
    pub growing: Flag,
}

/// The fields of `copyButton`. What it is called and what it copies are the host's.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct CopyButtonNode {
    /// The key of the `richText` that it copies, in the same row, or outside all rows.
    pub of: NodeKey,
}

/// The fields of `icon`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct IconNode {
    /// The icon.
    pub icon: Icon,
    /// Its colour, if not that of the text around it.
    pub color: Option<Color>,
    /// What it says to who does not see it; without one it is decoration.
    pub label: Option<Text>,
}

/// The fields of `badge`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct BadgeNode {
    /// What it says.
    pub text: Text,
    /// Its colour, if not the usual one.
    pub color: Option<Color>,
}

/// The fields of `empty`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct EmptyNode {
    /// What is missing.
    pub title: Text,
    /// What to do about it.
    pub body: Option<Text>,
    /// An icon above.
    pub icon: Option<Icon>,
}

/// The fields of `button`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ButtonNode {
    /// What it does: its text, and its accessible name.
    pub label: Text,
    /// An icon before the text.
    pub icon: Option<Icon>,
    /// Whether only the icon shows, with the label as its tooltip. Never without an icon.
    pub icon_only: bool,
    /// How much it stands out.
    pub variant: ButtonVariant,
    /// Whether it does nothing now.
    pub disabled: Flag,
}

/// The fields of `textField`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextFieldNode {
    /// Its accessible name.
    pub label: Text,
    /// What it holds when the tree sets it; nothing, if left out.
    pub value: Data,
    /// What it shows while it is empty.
    pub placeholder: Option<Text>,
    /// Whether nobody can write in it now.
    pub disabled: Flag,
    /// Another number sets the value again.
    pub revision: u64,
}

/// The fields of `toggle` and `checkbox`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SwitchNode {
    /// Its text, and its accessible name.
    pub label: Text,
    /// Whether it is on when the tree sets it.
    pub value: bool,
    /// Whether nobody can change it now.
    pub disabled: Flag,
    /// Another number sets the value again.
    pub revision: u64,
}

/// The fields of `select` and `segmented`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ChoiceNode {
    /// Its accessible name.
    pub label: Text,
    /// The options, in order.
    pub options: Vec<Choice>,
    /// The key of the option chosen when the tree sets it; none, if left out.
    pub value: Option<NodeKey>,
    /// Whether nobody can change it now.
    pub disabled: Flag,
    /// Another number sets the value again.
    pub revision: u64,
}

/// An option.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Choice {
    /// Its key, unique in its node.
    pub key: NodeKey,
    /// Its text.
    pub label: Text,
    /// Whether nobody can choose it now.
    pub disabled: Flag,
}

/// The fields of `list`; its children are its rows.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ListNode {
    /// Its accessible name.
    pub label: Text,
    /// The key of the row selected when the tree sets it; none, if left out.
    pub selected: Option<NodeKey>,
    /// Another number sets the selected row again.
    pub revision: u64,
}

/// The fields of `listItem`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ListItemNode {
    /// How the row is announced, and found by typing.
    pub name: Text,
}

/// The fields of `tabs`; its children are its tabs.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TabsNode {
    /// Its accessible name.
    pub label: Text,
    /// The key of the tab open when the tree sets it.
    pub value: NodeKey,
    /// Another number sets the value again.
    pub revision: u64,
}

/// The fields of `tab`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TabNode {
    /// Its text.
    pub label: Text,
}

impl Node {
    /// Its key. Kinds that events name always have one.
    pub fn key(&self) -> Option<&NodeKey> {
        self.key.as_ref()
    }

    /// Whether it shows. A node that does not takes no room.
    pub fn visible(&self) -> &Flag {
        &self.visible
    }

    /// What it is.
    pub fn content(&self) -> &Content {
        &self.content
    }

    /// Its children, in order; none for a kind that takes none.
    pub fn children(&self) -> &[Node] {
        &self.children
    }

    /// Its kind.
    pub fn kind(&self) -> Kind {
        match &self.content {
            Content::Column(_) => Kind::Column,
            Content::Row(_) => Kind::Row,
            Content::Scroll => Kind::Scroll,
            Content::Divider => Kind::Divider,
            Content::Text(_) => Kind::Text,
            Content::RichText(_) => Kind::RichText,
            Content::CodeBlock(_) => Kind::CodeBlock,
            Content::CopyButton(_) => Kind::CopyButton,
            Content::Icon(_) => Kind::Icon,
            Content::Badge(_) => Kind::Badge,
            Content::Empty(_) => Kind::Empty,
            Content::Button(_) => Kind::Button,
            Content::TextField(_) => Kind::TextField,
            Content::Toggle(_) => Kind::Toggle,
            Content::Checkbox(_) => Kind::Checkbox,
            Content::Select(_) => Kind::Select,
            Content::Segmented(_) => Kind::Segmented,
            Content::List(_) => Kind::List,
            Content::ListItem(_) => Kind::ListItem,
            Content::Tabs(_) => Kind::Tabs,
            Content::Tab(_) => Kind::Tab,
        }
    }

    /// Its options, for a kind that has them.
    pub fn options(&self) -> &[Choice] {
        match &self.content {
            Content::Select(choice) | Content::Segmented(choice) => &choice.options,
            _ => &[],
        }
    }

    /// The flag that says whether nobody can use it now, for a kind that has one.
    pub fn disabled(&self) -> Option<&Flag> {
        match &self.content {
            Content::Button(n) => Some(&n.disabled),
            Content::TextField(n) => Some(&n.disabled),
            Content::Toggle(n) | Content::Checkbox(n) => Some(&n.disabled),
            Content::Select(n) | Content::Segmented(n) => Some(&n.disabled),
            _ => None,
        }
    }

    /// The revision of the value, the row or the tab it sets, for a kind that sets one.
    pub fn revision(&self) -> Option<u64> {
        match &self.content {
            Content::TextField(n) => Some(n.revision),
            Content::Toggle(n) | Content::Checkbox(n) => Some(n.revision),
            Content::Select(n) | Content::Segmented(n) => Some(n.revision),
            Content::List(n) => Some(n.revision),
            Content::Tabs(n) => Some(n.revision),
            _ => None,
        }
    }

    /// Its own texts, each with the field that holds it; those of its options are theirs. What is
    /// [`Written`] is none of them.
    pub fn texts(&self) -> impl Iterator<Item = (&'static str, &Text)> {
        let (first, second) = match &self.content {
            Content::Text(n) => (Some(("text", &n.text)), None),
            Content::Icon(n) => (n.label.as_ref().map(|text| ("label", text)), None),
            Content::Badge(n) => (Some(("text", &n.text)), None),
            Content::Empty(n) => (
                Some(("title", &n.title)),
                n.body.as_ref().map(|text| ("body", text)),
            ),
            Content::Button(n) => (Some(("label", &n.label)), None),
            Content::TextField(n) => (
                Some(("label", &n.label)),
                n.placeholder.as_ref().map(|text| ("placeholder", text)),
            ),
            Content::Toggle(n) | Content::Checkbox(n) => (Some(("label", &n.label)), None),
            Content::Select(n) | Content::Segmented(n) => (Some(("label", &n.label)), None),
            Content::List(n) => (Some(("label", &n.label)), None),
            Content::ListItem(n) => (Some(("name", &n.name)), None),
            Content::Tabs(n) => (Some(("label", &n.label)), None),
            Content::Tab(n) => (Some(("label", &n.label)), None),
            Content::Column(_)
            | Content::Row(_)
            | Content::Scroll
            | Content::Divider
            | Content::RichText(_)
            | Content::CodeBlock(_)
            | Content::CopyButton(_) => (None, None),
        };
        first.into_iter().chain(second)
    }
}
