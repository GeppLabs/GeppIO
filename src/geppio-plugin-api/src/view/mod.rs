//! What a plugin's area shows: one tree of components for the host to draw ([`Tree`]); no window
//! shows one yet. The plugin's code is to be on the path of no keystroke, no frame and no
//! scrolling: the host draws from the checked, immutable tree, and the plugin gives another one
//! when something changed.
//!
//! A node is a `kind`, a `key` and typed fields ([`kind`] holds the whole vocabulary). A tree
//! holds no markup, no text of a style sheet and no code. Its first form is in a file, the
//! `view` a contribution names, which shows until the plugin gives its first tree.
//!
//! **Reading** stops at the first problem, at its place ([`ApiError::View`]):
//!
//! 1. a file: the steps of every file of a plugin (size, one byte-order mark skipped, UTF-8,
//!    syntax, `kind` `geppio-plugin-view`, `version` 1), and exactly `kind`, `version` and
//!    `view`;
//! 2. each node from the root down, a parent before its children, whether a `tabs` or a
//!    `segmented` has room for one more, its depth and then the count of nodes before anything of
//!    it is looked at;
//! 3. of one node: its kind; whether it may be there; its reserved fields; an unknown field,
//!    named by the node and never quoted; a field newer than the plugin's level; its key, which
//!    no sibling has; `visible`; its own fields in the order of the vocabulary, the option it
//!    says is chosen being one of its own; its children; and last that the row it says is
//!    selected, or the tab that is open, is one of them;
//! 4. the texts that the `copyButton`s of a row name, once all of the row was read, and at the end
//!    of the tree those outside rows.
//!
//! **Keys.** No two siblings have the same key. The key of a node that events name (a control,
//! a list, a scroll) is unique in the whole tree outside rows, and unique inside each row, so a
//! [`Target`] names one node: by its key, a row by its list too, a node in a row by all three.
//!
//! **What binds the renderer** is in `docs/architecture/plugin-api.md`, "Trees": which node of two
//! trees is the same one, when the value of a control is applied, where the focus goes and what
//! may leave a surface. A text is drawn and announced only as [`filled`] or [`drawable`] gives
//! it, what a field holds as [`drawable_in_place`] does, what is [`Written`] as the reader of its
//! format gives it, and none is refused for a character in it.

mod at;
mod draw;
mod field;
pub mod kind;
mod node;
mod read;
mod value;
mod write;

use alloc::string::String;
use alloc::vec::Vec;

use serde::Serialize;
use serde_json::Value;

pub use draw::{Lines, drawable, drawable_in_place, filled};
pub use kind::Kind;
pub use node::{
    BadgeNode, ButtonNode, Choice, ChoiceNode, CodeBlockNode, Content, CopyButtonNode, EmptyNode,
    IconNode, ListItemNode, ListNode, Node, RichTextNode, Stack, SwitchNode, TabNode, TabsNode,
    TextFieldNode, TextNode,
};
pub use value::{Color, Data, Flag, Language, Length, LongText, NodeKey, Target, Text, Written};

use crate::bind::Binding;
use crate::error::{ApiError, ManifestProblem, Pointer, ViewProblem};
use crate::level::ApiLevel;
use crate::table::{TextKey, Texts};
use crate::text::Locale;
use crate::{VIEW_FORMAT, file};
use at::At;
use kind::KeyRule;

/// A checked tree. Only its readers build one and nothing changes one after, so it can be read
/// off the interface's thread and shared with it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Tree {
    root: Node,
}

impl Tree {
    /// Reads a view file: `{"kind": "geppio-plugin-view", "version": 1, "view": {…}}`, for a
    /// plugin of `level` (its manifest's).
    pub fn parse_file(bytes: &[u8], level: ApiLevel) -> Result<Tree, ApiError> {
        let refuse = |problem: ManifestProblem| ApiError::View {
            path: Pointer::root(),
            problem: ViewProblem::File(problem),
        };
        let document = file::value(bytes, &VIEW_FORMAT).map_err(refuse)?;
        // The other two members are the envelope's, which was just read.
        let view = document
            .value()
            .as_object()
            .filter(|members| members.len() == 3)
            .and_then(|members| members.get("view"))
            .ok_or_else(|| refuse(ManifestProblem::Malformed))?;
        Tree::read(view, level, &Pointer::root().key("view"))
    }

    /// Reads the tree `value`, which the walk of `geppio-format` checked, at `start` in its
    /// document.
    pub(crate) fn read(value: &Value, level: ApiLevel, start: &Pointer) -> Result<Tree, ApiError> {
        read::tree(value, level, start).map(|root| Tree { root })
    }

    /// The root.
    pub fn root(&self) -> &Node {
        &self.root
    }

    /// Every node, each parent before its children.
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        Nodes {
            next: alloc::vec![&self.root],
        }
    }

    /// The node `target` names.
    pub fn find(&self, target: &Target) -> Option<&Node> {
        self.find_in(target, &|_| true)
    }

    /// The node `target` names, when neither it nor a node it is in is hidden; `set` as in
    /// [`Flag::is_on`]. A closed tab hides nothing here: which one is open is the person's choice
    /// and not the tree's.
    pub fn find_shown(&self, target: &Target, set: impl Fn(&Binding) -> bool) -> Option<&Node> {
        self.find_in(target, &|node| node.visible().is_on(&set))
    }

    /// The node `target` names, looked for only in nodes that `enter` accepts.
    fn find_in(&self, target: &Target, enter: &impl Fn(&Node) -> bool) -> Option<&Node> {
        let Some(list) = target.list() else {
            return named(&self.root, target.key(), enter);
        };
        let list = named(&self.root, list, enter).filter(|node| node.kind() == Kind::List)?;
        let mut rows = list.children().iter().filter(|row| enter(row));
        let mut row = |key: &NodeKey| rows.find(|row| row.key() == Some(key));
        match target.row() {
            None => row(target.key()),
            Some(key) => row(key)?
                .children()
                .iter()
                .find_map(|node| named(node, target.key(), enter)),
        }
    }

    /// Where the first text key is that the plugin's tables do not have, from the root down.
    pub fn unknown_text(&self, texts: &Texts) -> Option<Pointer> {
        let known = |key: &TextKey| texts.get(key, Locale::En).is_some();
        unknown_text(&self.root, &At::Start(&Pointer::root()), &known)
    }

    /// The canonical JSON of the tree, which reads back to an equal one.
    pub fn canonical_json(&self) -> String {
        // A tree holds no number that is not finite, so writing it cannot fail.
        geppio_format::write(self).unwrap_or_default()
    }
}

/// A walk of a tree, each parent before its children.
struct Nodes<'a> {
    next: Vec<&'a Node>,
}

impl<'a> Iterator for Nodes<'a> {
    type Item = &'a Node;

    fn next(&mut self) -> Option<&'a Node> {
        let node = self.next.pop()?;
        self.next.extend(node.children().iter().rev());
        Some(node)
    }
}

/// The node events name by `key`, in `node` and below it, rows and what they hold aside; nothing
/// in a node that `enter` does not accept.
fn named<'a>(node: &'a Node, key: &NodeKey, enter: &impl Fn(&Node) -> bool) -> Option<&'a Node> {
    if !enter(node) {
        return None;
    }
    let kind = node.kind();
    if kind.spec().key == KeyRule::Named && node.key() == Some(key) {
        return Some(node);
    }
    if kind == Kind::List {
        return None;
    }
    let mut children = node.children().iter();
    children.find_map(|child| named(child, key, enter))
}

/// The first text of `node`, of its options and of what is below it whose key is not `known`.
fn unknown_text(node: &Node, at: &At<'_>, known: &impl Fn(&TextKey) -> bool) -> Option<Pointer> {
    let unknown = |text: &Text| text.key().is_some_and(|key| !known(key));
    if let Some((name, _)) = node.texts().find(|(_, text)| unknown(text)) {
        return Some(at.member(name).member("text").pointer());
    }
    let options = at.member("options");
    let mut each = node.options().iter().enumerate();
    if let Some((index, _)) = each.find(|(_, option)| unknown(&option.label)) {
        let label = options.item(index);
        return Some(label.member("label").member("text").pointer());
    }
    let children = at.member("children");
    let mut each = node.children().iter().enumerate();
    each.find_map(|(index, child)| unknown_text(child, &children.item(index), known))
}

#[cfg(test)]
mod tests;
