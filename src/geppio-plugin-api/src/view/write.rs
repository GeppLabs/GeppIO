//! The canonical form of a tree, which reads back to an equal one: a node's kind, its key and
//! whether it shows, its fields in the order of the vocabulary, then its children. What holds
//! its default is left out, so a tree has one canonical form.

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

use super::kind::{Align, ButtonVariant, Justify, TextVariant};
use super::node::{ButtonNode, Choice, ChoiceNode, Content, Node, Stack, SwitchNode};
use super::value::{Color, Data, Flag, Language, Length, NodeKey, Text, Written};

impl Serialize for Node {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let kind = self.kind();
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("kind", kind.word())?;
        given(&mut map, "key", self.key.as_ref())?;
        unless(&mut map, "visible", &self.visible, &Flag::Fixed(true))?;
        content(&mut map, &self.content)?;
        let children = kind.spec().children;
        if children.is_some_and(|rule| rule.required || !self.children.is_empty()) {
            map.serialize_entry("children", &self.children)?;
        }
        map.end()
    }
}

/// The member `name`, if there is a value.
fn given<M: SerializeMap, T: Serialize>(
    map: &mut M,
    name: &'static str,
    value: Option<&T>,
) -> Result<(), M::Error> {
    match value {
        Some(value) => map.serialize_entry(name, value),
        None => Ok(()),
    }
}

/// The member `name`, unless it holds its default.
fn unless<M: SerializeMap, T: Serialize + PartialEq>(
    map: &mut M,
    name: &'static str,
    value: &T,
    default: &T,
) -> Result<(), M::Error> {
    given(map, name, (value != default).then_some(value))
}

/// The word of the member `name`, unless it is the default's.
fn word<M: SerializeMap>(
    map: &mut M,
    name: &'static str,
    value: &'static str,
    default: &'static str,
) -> Result<(), M::Error> {
    unless(map, name, &value, &default)
}

fn content<M: SerializeMap>(map: &mut M, content: &Content) -> Result<(), M::Error> {
    match content {
        Content::Column(n) => stack(map, n, Align::Stretch),
        Content::Row(n) => stack(map, n, Align::Center),
        Content::Scroll | Content::Divider => Ok(()),
        Content::Text(n) => {
            map.serialize_entry("text", &n.text)?;
            word(map, "variant", n.variant.word(), TextVariant::Body.word())?;
            given(map, "color", n.color.as_ref())?;
            unless(map, "wrap", &n.wrap, &false)
        }
        Content::RichText(n) => {
            map.serialize_entry("text", &n.text)?;
            unless(map, "growing", &n.growing, &Flag::Fixed(false))
        }
        Content::CodeBlock(n) => {
            map.serialize_entry("text", &n.text)?;
            given(map, "language", n.language.as_ref())?;
            unless(map, "growing", &n.growing, &Flag::Fixed(false))
        }
        Content::CopyButton(n) => map.serialize_entry("of", &n.of),
        Content::Icon(n) => {
            map.serialize_entry("icon", &n.icon)?;
            given(map, "color", n.color.as_ref())?;
            given(map, "label", n.label.as_ref())
        }
        Content::Badge(n) => {
            map.serialize_entry("text", &n.text)?;
            given(map, "color", n.color.as_ref())
        }
        Content::Empty(n) => {
            map.serialize_entry("title", &n.title)?;
            given(map, "body", n.body.as_ref())?;
            given(map, "icon", n.icon.as_ref())
        }
        Content::Button(n) => button(map, n),
        Content::TextField(n) => {
            map.serialize_entry("label", &n.label)?;
            unless(map, "value", &n.value, &Data::default())?;
            given(map, "placeholder", n.placeholder.as_ref())?;
            unless(map, "disabled", &n.disabled, &Flag::Fixed(false))?;
            unless(map, "revision", &n.revision, &0)
        }
        Content::Toggle(n) | Content::Checkbox(n) => switch(map, n),
        Content::Select(n) | Content::Segmented(n) => choice(map, n),
        Content::List(n) => {
            map.serialize_entry("label", &n.label)?;
            given(map, "selected", n.selected.as_ref())?;
            unless(map, "revision", &n.revision, &0)
        }
        Content::ListItem(n) => map.serialize_entry("name", &n.name),
        Content::Tabs(n) => {
            map.serialize_entry("label", &n.label)?;
            map.serialize_entry("value", &n.value)?;
            unless(map, "revision", &n.revision, &0)
        }
        Content::Tab(n) => map.serialize_entry("label", &n.label),
    }
}

fn stack<M: SerializeMap>(map: &mut M, stack: &Stack, align: Align) -> Result<(), M::Error> {
    unless(map, "gap", &stack.gap, &Length::ZERO)?;
    unless(map, "padding", &stack.padding, &Length::ZERO)?;
    word(map, "align", stack.align.word(), align.word())?;
    word(map, "justify", stack.justify.word(), Justify::Start.word())?;
    unless(map, "grow", &stack.grow, &false)?;
    unless(map, "wrap", &stack.wrap, &false)
}

fn button<M: SerializeMap>(map: &mut M, button: &ButtonNode) -> Result<(), M::Error> {
    map.serialize_entry("label", &button.label)?;
    given(map, "icon", button.icon.as_ref())?;
    unless(map, "iconOnly", &button.icon_only, &false)?;
    word(
        map,
        "variant",
        button.variant.word(),
        ButtonVariant::Default.word(),
    )?;
    unless(map, "disabled", &button.disabled, &Flag::Fixed(false))
}

fn switch<M: SerializeMap>(map: &mut M, switch: &SwitchNode) -> Result<(), M::Error> {
    map.serialize_entry("label", &switch.label)?;
    map.serialize_entry("value", &switch.value)?;
    unless(map, "disabled", &switch.disabled, &Flag::Fixed(false))?;
    unless(map, "revision", &switch.revision, &0)
}

fn choice<M: SerializeMap>(map: &mut M, choice: &ChoiceNode) -> Result<(), M::Error> {
    map.serialize_entry("label", &choice.label)?;
    map.serialize_entry("options", &choice.options)?;
    given(map, "value", choice.value.as_ref())?;
    unless(map, "disabled", &choice.disabled, &Flag::Fixed(false))?;
    unless(map, "revision", &choice.revision, &0)
}

impl Serialize for Choice {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("key", &self.key)?;
        map.serialize_entry("label", &self.label)?;
        unless(&mut map, "disabled", &self.disabled, &Flag::Fixed(false))?;
        map.end()
    }
}

impl Serialize for Text {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        match self {
            Text::Key { key, args } => {
                map.serialize_entry("text", key)?;
                given(&mut map, "args", (!args.is_empty()).then_some(args))?;
            }
            Text::Data(data) => map.serialize_entry("data", data)?,
            Text::Bound { bind, text } => {
                map.serialize_entry("bind", bind)?;
                given(&mut map, "text", text.as_ref())?;
            }
        }
        map.end()
    }
}

impl Serialize for Written {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(1))?;
        match self {
            Written::Data(data) => map.serialize_entry("data", data)?,
            Written::Bound(bind) => map.serialize_entry("bind", bind)?,
        }
        map.end()
    }
}

impl Serialize for Language {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl Serialize for Flag {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Flag::Fixed(value) => serializer.serialize_bool(*value),
            Flag::Bound(bind) => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("bind", bind)?;
                map.end()
            }
        }
    }
}

impl Serialize for NodeKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl Serialize for Data {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.raw())
    }
}

impl Serialize for Length {
    /// Without a fraction when it has none.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let pixels = self.pixels();
        // At most 4,096, so nothing is lost but the fraction, which the comparison finds.
        let whole = pixels as u32;
        if f64::from(whole) == pixels {
            serializer.serialize_u32(whole)
        } else {
            serializer.serialize_f64(pixels)
        }
    }
}

impl Serialize for Color {
    /// An opaque literal without its opacity.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Color::Token(token) => serializer.serialize_str(token.word()),
            Color::Literal([r, g, b, 0xff]) => {
                serializer.collect_str(&format_args!("#{r:02x}{g:02x}{b:02x}"))
            }
            Color::Literal([r, g, b, a]) => {
                serializer.collect_str(&format_args!("#{r:02x}{g:02x}{b:02x}{a:02x}"))
            }
        }
    }
}
