//! The strict reading of a tree from a value the walk of `geppio-format` already checked (its
//! size, its nesting, no repeated key). The order is that of the module comment of
//! [`view`](super): the depth and the count on the way down, so nothing past a limit is
//! visited or kept, then one node at a time, stopping at the first problem.

use alloc::collections::BTreeSet;
use alloc::vec::Vec;

use serde_json::Value;

use super::at::At;
use super::field::{
    Fields, boolean, color, data, flag, icon, kind, language, length, node_key, revision, text,
    word, written,
};
use super::kind::{
    Align, ButtonVariant, Justify, KeyRule, Kind, KindSpec, OPTION, RESERVED_FIELDS, TextVariant,
};
use super::node::{
    BadgeNode, ButtonNode, Choice, ChoiceNode, CodeBlockNode, Content, CopyButtonNode, EmptyNode,
    IconNode, ListItemNode, ListNode, Node, RichTextNode, Stack, SwitchNode, TabNode, TabsNode,
    TextFieldNode, TextNode,
};
use super::value::{Data, Flag, Length, NodeKey};
use crate::error::{ApiError, Pointer, ViewProblem};
use crate::level::ApiLevel;
use crate::limits;

/// Reads the tree `value`, which is at `start` in its document.
pub(super) fn tree(value: &Value, level: ApiLevel, start: &Pointer) -> Result<Node, ApiError> {
    let mut reader = Reader {
        level,
        nodes: 0,
        tree: Names::default(),
        row: None,
    };
    let root = At::Start(start);
    let root = reader.node(value, &root, 1, None, &mut BTreeSet::new())?;
    reader.tree.end()?;
    Ok(root)
}

/// What the nodes outside rows, or those of one row, are called.
#[derive(Default)]
struct Names<'v> {
    /// The keys that events may name.
    all: BTreeSet<&'v str>,
    /// Those of the texts that are copied whole.
    texts: BTreeSet<&'v str>,
    /// The text that each `copyButton` names, and what is wrong when there is none.
    copied: Vec<(&'v str, ApiError)>,
}

impl Names<'_> {
    /// There are no more of them: a `copyButton` may name a text that comes after it.
    fn end(self) -> Result<(), ApiError> {
        let mut copied = self.copied.into_iter();
        let astray = copied.find(|(of, _)| !self.texts.contains(of));
        astray.map_or(Ok(()), |(_, wrong)| Err(wrong))
    }
}

/// What a tree's reading carries from node to node.
struct Reader<'v> {
    level: ApiLevel,
    /// The nodes and options met.
    nodes: usize,
    /// Those outside rows.
    tree: Names<'v>,
    /// Those of the row being read. A list is never in a row, so there is one at a time.
    row: Option<Names<'v>>,
}

impl<'v> Reader<'v> {
    /// Refuses the child or the option `index` of a node of `kind` that has no room for so many.
    fn room(kind: Kind, index: usize, at: &At<'_>) -> Result<(), ApiError> {
        match kind.most() {
            Some(max) if index >= max => Err(at.refuse(ViewProblem::TooMany { max })),
            _ => Ok(()),
        }
    }

    /// One more node or option.
    fn count(&mut self, at: &At<'_>) -> Result<(), ApiError> {
        self.nodes += 1;
        if self.nodes > limits::TREE_NODES {
            let max = limits::TREE_NODES;
            return Err(at.refuse(ViewProblem::TooMany { max }));
        }
        Ok(())
    }

    fn node(
        &mut self,
        value: &'v Value,
        at: &At<'_>,
        depth: usize,
        parent: Option<Kind>,
        siblings: &mut BTreeSet<&'v str>,
    ) -> Result<Node, ApiError> {
        if depth > limits::TREE_DEPTH {
            let max = limits::TREE_DEPTH;
            return Err(at.refuse(ViewProblem::TooDeep { max }));
        }
        self.count(at)?;
        let members = value
            .as_object()
            .ok_or_else(|| at.refuse(ViewProblem::Malformed))?;
        let fields = Fields { members, at };
        let kind = fields.required("kind", |value, at| kind(value, at, self.level))?;
        let spec = kind.spec();
        if !self.place(kind, parent) {
            return Err(at.refuse(ViewProblem::Place));
        }
        if let Some(name) = RESERVED_FIELDS.iter().find(|n| members.contains_key(**n)) {
            return Err(at.member(name).refuse(ViewProblem::Reserved));
        }
        let own: &[&str] = match spec.children {
            Some(_) => &["kind", "key", "visible", "children"],
            None => &["kind", "key", "visible"],
        };
        fields.check(own, spec.fields, self.level)?;
        let key = self.key(&fields, spec.key, siblings)?;
        let visible = fields.or("visible", flag, Flag::Fixed(true))?;
        let content = self.content(kind, &fields)?;
        let children = self.children(kind, &spec, &fields, depth)?;
        let named = |key: &NodeKey| children.iter().any(|child| child.key() == Some(key));
        let astray = match &content {
            Content::Tabs(tabs) if !named(&tabs.value) => Some("value"),
            Content::List(list) if list.selected.as_ref().is_some_and(|key| !named(key)) => {
                Some("selected")
            }
            _ => None,
        };
        if let Some(name) = astray {
            return Err(at.member(name).refuse(ViewProblem::Unknown));
        }
        Ok(Node {
            key,
            visible,
            content,
            children,
        })
    }

    /// Whether a node of `kind` may be here: rows and tabs only in their parent, only the
    /// children a parent takes, and no list or tabs inside a row.
    fn place(&self, kind: Kind, parent: Option<Kind>) -> bool {
        let home = match kind {
            Kind::ListItem => Some(Kind::List),
            Kind::Tab => Some(Kind::Tabs),
            _ => None,
        };
        let taken = parent
            .and_then(|parent| parent.spec().children)
            .and_then(|children| children.only);
        home.is_none_or(|home| parent == Some(home))
            && taken.is_none_or(|only| only == kind)
            && !(self.row.is_some() && matches!(kind, Kind::List | Kind::Tabs))
    }

    /// The names where the node being read is.
    fn names(&mut self) -> &mut Names<'v> {
        self.row.as_mut().unwrap_or(&mut self.tree)
    }

    /// The node's key, unique among its siblings and, when events may name it, in the tree or
    /// in its row.
    fn key(
        &mut self,
        fields: &Fields<'v, '_>,
        rule: KeyRule,
        siblings: &mut BTreeSet<&'v str>,
    ) -> Result<Option<NodeKey>, ApiError> {
        let key = match rule {
            KeyRule::Optional => fields.optional("key", node_key)?,
            KeyRule::Named | KeyRule::Child => Some(fields.required("key", node_key)?),
        };
        let Some(text) = own_key(fields) else {
            return Ok(None);
        };
        if !siblings.insert(text) || (rule == KeyRule::Named && !self.names().all.insert(text)) {
            return Err(fields.at.member("key").refuse(ViewProblem::Duplicate));
        }
        Ok(key)
    }

    fn children(
        &mut self,
        kind: Kind,
        spec: &KindSpec,
        fields: &Fields<'v, '_>,
        depth: usize,
    ) -> Result<Vec<Node>, ApiError> {
        let Some(rule) = spec.children else {
            return Ok(Vec::new());
        };
        let at = fields.at.member("children");
        let items = match fields.members.get("children") {
            Some(Value::Array(items)) => items,
            None if !rule.required => return Ok(Vec::new()),
            _ => return Err(at.refuse(ViewProblem::Malformed)),
        };
        if kind == Kind::ListItem {
            self.row = Some(Names::default());
        }
        let mut siblings = BTreeSet::new();
        let mut children = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let at = at.item(index);
            Self::room(kind, index, &at)?;
            children.push(self.node(item, &at, depth + 1, Some(kind), &mut siblings)?);
        }
        if kind == Kind::ListItem {
            self.row.take().map_or(Ok(()), Names::end)?;
        }
        // A tree is kept as long as its surface, so it holds no room for nodes it has not, nor
        // for options.
        children.shrink_to_fit();
        Ok(children)
    }

    /// The fields of `kind`, in the order of its row of the vocabulary.
    fn content(&mut self, kind: Kind, f: &Fields<'v, '_>) -> Result<Content, ApiError> {
        let level = self.level;
        Ok(match kind {
            Kind::Column => Content::Column(stack(f, level, Align::Stretch)?),
            Kind::Row => Content::Row(stack(f, level, Align::Center)?),
            Kind::Scroll => Content::Scroll,
            Kind::Divider => Content::Divider,
            Kind::Text => Content::Text(TextNode {
                text: f.required("text", text)?,
                variant: f.or(
                    "variant",
                    word(level, TextVariant::parse, TextVariant::since),
                    TextVariant::Body,
                )?,
                color: f.optional("color", color(level))?,
                wrap: f.or("wrap", boolean, false)?,
            }),
            Kind::RichText => {
                self.names().texts.extend(own_key(f));
                Content::RichText(RichTextNode {
                    text: f.required("text", written)?,
                    growing: f.or("growing", flag, Flag::Fixed(false))?,
                })
            }
            Kind::CodeBlock => Content::CodeBlock(CodeBlockNode {
                text: f.required("text", written)?,
                language: f.optional("language", language)?,
                growing: f.or("growing", flag, Flag::Fixed(false))?,
            }),
            Kind::CopyButton => {
                let of = f.required("of", node_key)?;
                let wrong = f.at.member("of").refuse(ViewProblem::Unknown);
                let named = f.members.get("of").and_then(Value::as_str);
                self.names().copied.extend(named.zip(Some(wrong)));
                Content::CopyButton(CopyButtonNode { of })
            }
            Kind::Icon => Content::Icon(IconNode {
                icon: f.required("icon", icon(level))?,
                color: f.optional("color", color(level))?,
                label: f.optional("label", text)?,
            }),
            Kind::Badge => Content::Badge(BadgeNode {
                text: f.required("text", text)?,
                color: f.optional("color", color(level))?,
            }),
            Kind::Empty => Content::Empty(EmptyNode {
                title: f.required("title", text)?,
                body: f.optional("body", text)?,
                icon: f.optional("icon", icon(level))?,
            }),
            Kind::Button => Content::Button(button(f, level)?),
            Kind::TextField => Content::TextField(TextFieldNode {
                label: f.required("label", text)?,
                value: f.or("value", data, Data::default())?,
                placeholder: f.optional("placeholder", text)?,
                disabled: f.or("disabled", flag, Flag::Fixed(false))?,
                revision: f.or("revision", revision, 0)?,
            }),
            Kind::Toggle => Content::Toggle(switch(f)?),
            Kind::Checkbox => Content::Checkbox(switch(f)?),
            Kind::Select => Content::Select(self.choice(kind, f)?),
            Kind::Segmented => Content::Segmented(self.choice(kind, f)?),
            Kind::List => Content::List(ListNode {
                label: f.required("label", text)?,
                selected: f.optional("selected", node_key)?,
                revision: f.or("revision", revision, 0)?,
            }),
            Kind::ListItem => Content::ListItem(ListItemNode {
                name: f.required("name", text)?,
            }),
            Kind::Tabs => Content::Tabs(TabsNode {
                label: f.required("label", text)?,
                value: f.required("value", node_key)?,
                revision: f.or("revision", revision, 0)?,
            }),
            Kind::Tab => Content::Tab(TabNode {
                label: f.required("label", text)?,
            }),
        })
    }

    /// What a `select` or a `segmented` holds.
    fn choice(&mut self, kind: Kind, f: &Fields<'v, '_>) -> Result<ChoiceNode, ApiError> {
        let label = f.required("label", text)?;
        let options = f.required("options", |value, at| self.options(kind, value, at))?;
        let value = f.optional("value", node_key)?;
        if let Some(key) = &value
            && !options.iter().any(|option| option.key == *key)
        {
            return Err(f.at.member("value").refuse(ViewProblem::Unknown));
        }
        Ok(ChoiceNode {
            label,
            options,
            value,
            disabled: f.or("disabled", flag, Flag::Fixed(false))?,
            revision: f.or("revision", revision, 0)?,
        })
    }

    fn options(
        &mut self,
        kind: Kind,
        value: &'v Value,
        at: &At<'_>,
    ) -> Result<Vec<Choice>, ApiError> {
        let items = value
            .as_array()
            .ok_or_else(|| at.refuse(ViewProblem::Malformed))?;
        let mut keys = BTreeSet::new();
        let mut options = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let at = at.item(index);
            Self::room(kind, index, &at)?;
            self.count(&at)?;
            let members = item
                .as_object()
                .ok_or_else(|| at.refuse(ViewProblem::Malformed))?;
            let fields = Fields { members, at: &at };
            fields.check(&[], OPTION, self.level)?;
            let option = Choice {
                key: fields.required("key", node_key)?,
                label: fields.required("label", text)?,
                disabled: fields.or("disabled", flag, Flag::Fixed(false))?,
            };
            if !keys.insert(option.key.clone()) {
                return Err(at.member("key").refuse(ViewProblem::Duplicate));
            }
            options.push(option);
        }
        options.shrink_to_fit();
        Ok(options)
    }
}

/// The key of a node as it is written.
fn own_key<'v>(f: &Fields<'v, '_>) -> Option<&'v str> {
    f.members.get("key").and_then(Value::as_str)
}

fn stack(f: &Fields<'_, '_>, level: ApiLevel, align: Align) -> Result<Stack, ApiError> {
    Ok(Stack {
        gap: f.or("gap", length, Length::ZERO)?,
        padding: f.or("padding", length, Length::ZERO)?,
        align: f.or("align", word(level, Align::parse, Align::since), align)?,
        justify: f.or(
            "justify",
            word(level, Justify::parse, Justify::since),
            Justify::Start,
        )?,
        grow: f.or("grow", boolean, false)?,
        wrap: f.or("wrap", boolean, false)?,
    })
}

/// A button that shows only its icon has one.
fn button(f: &Fields<'_, '_>, level: ApiLevel) -> Result<ButtonNode, ApiError> {
    let label = f.required("label", text)?;
    let icon = f.optional("icon", icon(level))?;
    let icon_only = f.or("iconOnly", boolean, false)?;
    if icon_only && icon.is_none() {
        return Err(f.at.member("icon").refuse(ViewProblem::Malformed));
    }
    Ok(ButtonNode {
        label,
        icon,
        icon_only,
        variant: f.or(
            "variant",
            word(level, ButtonVariant::parse, ButtonVariant::since),
            ButtonVariant::Default,
        )?,
        disabled: f.or("disabled", flag, Flag::Fixed(false))?,
    })
}

fn switch(f: &Fields<'_, '_>) -> Result<SwitchNode, ApiError> {
    Ok(SwitchNode {
        label: f.required("label", text)?,
        value: f.required("value", boolean)?,
        disabled: f.or("disabled", flag, Flag::Fixed(false))?,
        revision: f.or("revision", revision, 0)?,
    })
}
