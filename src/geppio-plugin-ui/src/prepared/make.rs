//! How a tree is worked out: one walk, each parent before its children.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use geppio_plugin_api::bind::Binding;
use geppio_plugin_api::table::TextKey;
use geppio_plugin_api::text::Locale;
use geppio_plugin_api::view::kind::KeyRule;
use geppio_plugin_api::view::{
    ChoiceNode, Content, Flag, Kind, Lines, Node, NodeKey, SwitchNode, Target, Text,
};
use geppio_plugin_api::{Texts, Tree};
use geppui::automation::id_part;

use super::{Choice, Choosable, Named, Piece, Prepared, Run, Switch, TREE_SIZE, What, Worded};
use crate::words::Words;

pub(super) fn prepared(
    tree: &Tree,
    texts: &Texts,
    locale: Locale,
    area: &str,
    run: Run,
) -> Prepared {
    let mut maker = Maker {
        texts,
        locale,
        known: Default::default(),
        ids: HashMap::new(),
        reads: BTreeSet::new(),
        left: TREE_SIZE,
        shown_while: Vec::new(),
        named: HashMap::new(),
        holders: Vec::new(),
        scrolls: false,
    };
    let root = maker.piece(tree.root(), &Place::Area(area));
    Prepared {
        area: area.into(),
        root,
        run,
        reads: maker.reads.into_iter().collect(),
        named: maker.named,
        holders: maker.holders,
        scrolls: maker.scrolls,
    }
}

/// Where a node is.
enum Place<'a> {
    /// The root of an area of this id.
    Area(&'a str),
    /// Child number `index` of a node that has no name of its own to give: `path` says where it is
    /// in `within`.
    Child {
        within: Within<'a>,
        path: &'a str,
        index: usize,
    },
}

/// What the keys below name a node in.
#[derive(Clone, Copy)]
enum Within<'a> {
    /// The area of this id.
    Area(&'a str),
    /// The list of this id and key: its rows.
    List(&'a str, &'a NodeKey),
    /// The row of this id and key, in the list of this key.
    Row(&'a str, &'a NodeKey, &'a NodeKey),
}

impl Within<'_> {
    fn id(&self) -> &str {
        match self {
            Within::Area(id) | Within::List(id, _) | Within::Row(id, ..) => id,
        }
    }
}

struct Maker<'a> {
    texts: &'a Texts,
    locale: Locale,
    /// The texts of the tables that were worked out already, of one line and of many. Those with
    /// arguments are not here: each is another text.
    known: [BTreeMap<&'a TextKey, Words>; 2],
    /// The ids given, each with the number that the next node of the same name tries.
    ids: HashMap<Arc<str>, usize>,
    reads: BTreeSet<Binding>,
    /// How much text the tree may still hold.
    left: usize,
    /// The flags that the node being made shows by: those of the nodes it is in, then its own.
    shown_while: Vec<Flag>,
    named: HashMap<Target, Named>,
    holders: Vec<Arc<Piece>>,
    scrolls: bool,
}

impl<'a> Maker<'a> {
    fn piece(&mut self, node: &'a Node, place: &Place<'_>) -> Arc<Piece> {
        let (within, path) = match place {
            Place::Area(area) => (Within::Area(area), String::new()),
            Place::Child {
                within,
                path,
                index,
            } => (*within, format!("{path}-{index}")),
        };
        let name = match node.key() {
            Some(key) => format!("{}-{}", within.id(), part(key)),
            None => format!("{}-at{path}", within.id()),
        };
        let id = self.id(name);
        let what = self.what(node, &id);
        self.scrolls |= matches!(node.kind(), Kind::Scroll | Kind::List);
        self.read(node.visible());
        let outside = self.shown_while.len();
        if *node.visible() != Flag::Fixed(true) {
            self.shown_while.push(node.visible().clone());
        }
        // A list and a row name what is in them; anything else only says where it is.
        let below = match (node.kind(), node.key(), within) {
            (Kind::List, Some(key), _) => Some(Within::List(&id, key)),
            (Kind::ListItem, Some(key), Within::List(_, list)) => Some(Within::Row(&id, list, key)),
            _ => None,
        };
        let (within_below, path) = match below {
            Some(below) => (below, ""),
            None => (within, path.as_str()),
        };
        let children: Vec<Arc<Piece>> = node
            .children()
            .iter()
            .enumerate()
            .map(|(index, child)| {
                self.piece(
                    child,
                    &Place::Child {
                        within: within_below,
                        path,
                        index,
                    },
                )
            })
            .collect();
        let target = target(node, within);
        let piece = Arc::new(Piece {
            kind: node.kind(),
            key: node.key().cloned(),
            same: target.clone().map(|target| Arc::new((node.kind(), target))),
            visible: node.visible().clone(),
            what,
            children,
            id,
        });
        if piece.what.revision().is_some() {
            self.holders.push(piece.clone());
        }
        if let Some(target) = target {
            let named = Named {
                piece: piece.clone(),
                shown_while: self.shown_while.clone(),
            };
            self.named.insert(target, named);
        }
        self.shown_while.truncate(outside);
        piece
    }

    /// `name`, or `name` with a number when a node before has it: two keys that differ only in
    /// what an id cannot hold are one name.
    fn id(&mut self, name: String) -> Arc<str> {
        let name: Arc<str> = name.into();
        let Some(mut again) = self.ids.insert(name.clone(), 2) else {
            return name;
        };
        loop {
            let id: Arc<str> = format!("{name}-{again}").into();
            again += 1;
            if !self.ids.contains_key(&id) {
                self.ids.insert(id.clone(), 2);
                self.ids.insert(name, again);
                return id;
            }
        }
    }

    /// What `node` is, under the id it was given.
    fn what(&mut self, node: &'a Node, id: &str) -> What {
        use Lines::{Many, One};
        match node.content() {
            Content::Column(stack) => What::Column(*stack),
            Content::Row(stack) => What::Row(*stack),
            Content::Scroll => What::Scroll,
            Content::Divider => What::Divider,
            Content::Text(n) => What::Text {
                text: self.worded(&n.text, Many),
                variant: n.variant,
                color: n.color,
                wrap: n.wrap,
            },
            Content::Icon(n) => What::Icon {
                icon: n.icon,
                color: n.color,
                label: self.maybe(n.label.as_ref(), One),
            },
            Content::Badge(n) => What::Badge {
                text: self.worded(&n.text, One),
                color: n.color,
            },
            Content::Empty(n) => What::Empty {
                title: self.worded(&n.title, One),
                body: self.maybe(n.body.as_ref(), Many),
                icon: n.icon,
            },
            Content::Button(n) => What::Button {
                label: self.worded(&n.label, One),
                icon: n.icon,
                icon_only: n.icon_only,
                variant: n.variant,
                disabled: self.flag(&n.disabled),
            },
            Content::TextField(n) => What::TextField {
                label: self.worded(&n.label, One),
                value: n.value.clone(),
                placeholder: self.maybe(n.placeholder.as_ref(), One),
                disabled: self.flag(&n.disabled),
                revision: n.revision,
            },
            Content::Toggle(n) => What::Toggle(self.switch(n)),
            Content::Checkbox(n) => What::Checkbox(self.switch(n)),
            Content::Select(n) => What::Select(self.choice(n, id)),
            Content::Segmented(n) => What::Segmented(self.choice(n, id)),
            Content::List(n) => What::List {
                label: self.worded(&n.label, One),
                selected: n.selected.clone(),
                revision: n.revision,
            },
            Content::ListItem(n) => What::ListItem {
                name: self.worded(&n.name, One),
            },
            Content::Tabs(n) => What::Tabs {
                label: self.worded(&n.label, One),
                value: n.value.clone(),
                revision: n.revision,
            },
            Content::Tab(n) => What::Tab {
                label: self.worded(&n.label, One),
            },
        }
    }

    fn switch(&mut self, node: &'a SwitchNode) -> Switch {
        Switch {
            label: self.worded(&node.label, Lines::One),
            value: node.value,
            disabled: self.flag(&node.disabled),
            revision: node.revision,
        }
    }

    fn choice(&mut self, node: &'a ChoiceNode, id: &str) -> Choice {
        Choice {
            label: self.worded(&node.label, Lines::One),
            options: node
                .options
                .iter()
                .map(|option| Choosable {
                    id: self.id(format!("{id}-{}", part(&option.key))),
                    key: Arc::new(option.key.clone()),
                    label: self.worded(&option.label, Lines::One),
                    disabled: self.flag(&option.disabled),
                })
                .collect(),
            value: node.value.clone(),
            disabled: self.flag(&node.disabled),
            revision: node.revision,
        }
    }

    fn flag(&mut self, flag: &Flag) -> Flag {
        self.read(flag);
        flag.clone()
    }

    fn read(&mut self, flag: &Flag) {
        if let Flag::Bound(bind) = flag {
            self.reads.insert(bind.clone());
        }
    }

    fn maybe(&mut self, text: Option<&'a Text>, lines: Lines) -> Option<Worded> {
        text.map(|text| self.worded(text, lines))
    }

    fn worded(&mut self, text: &'a Text, lines: Lines) -> Worded {
        match text {
            Text::Data(data) => Worded::Fixed(self.keep(Words::data(data, lines))),
            Text::Key { key, args } if args.is_empty() => Worded::Fixed(self.known(key, lines)),
            Text::Key { key, args } => {
                let written = self.texts.get(key, self.locale).unwrap_or_default();
                Worded::Fixed(self.keep(Words::filled(written, args, lines)))
            }
            Text::Bound { bind, text } => {
                self.reads.insert(bind.clone());
                Worded::Bound {
                    bind: bind.clone(),
                    lines,
                    until: text.as_ref().map(|key| self.known(key, lines)),
                }
            }
        }
    }

    /// The text `key` of the tables, worked out once for the whole tree.
    fn known(&mut self, key: &'a TextKey, lines: Lines) -> Words {
        let form = match lines {
            Lines::One => 0,
            Lines::Many => 1,
        };
        if let Some(words) = self.known[form].get(key) {
            return words.clone();
        }
        let written = self.texts.get(key, self.locale).unwrap_or_default();
        let words = self.keep(Words::filled(written, &[], lines));
        self.known[form].insert(key, words.clone());
        words
    }

    /// `words`, or what the tree may still hold of them.
    fn keep(&mut self, words: Words) -> Words {
        let words = words.held_to(self.left);
        self.left = self.left.saturating_sub(words.size());
        words
    }
}

/// `key` in an id: its words, after their number when they are several or could be taken for a
/// number themselves. So an id says where each key in it ends, and what the drawing adds to the id
/// of a node (`-label`, `-row-1`) is never the id of another.
fn part(key: &NodeKey) -> String {
    let words = id_part(key.as_str());
    let count = words.split('-').count();
    if count == 1 && !words.bytes().all(|byte| byte.is_ascii_digit()) {
        words
    } else {
        format!("{count}-{words}")
    }
}

/// How events name `node`, if they do.
fn target(node: &Node, within: Within<'_>) -> Option<Target> {
    let key = node.key()?.clone();
    match (node.kind().spec().key, within) {
        (KeyRule::Named, Within::Row(_, list, row)) => {
            Some(Target::in_row(list.clone(), row.clone(), key))
        }
        (KeyRule::Named, _) => Some(Target::node(key)),
        (KeyRule::Child, Within::List(_, list)) => Some(Target::row_of(list.clone(), key)),
        // A tab: events name the `tabs` it is in, and the tab as what was chosen.
        (KeyRule::Child | KeyRule::Optional, _) => None,
    }
}
