//! How a tree is worked out: one walk, each parent before its children, and, for the area and each
//! `scroll`, a look at how much it holds, which goes no further than it has to.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use geppio_plugin_api::bind::Binding;
use geppio_plugin_api::table::TextKey;
use geppio_plugin_api::text::Locale;
use geppio_plugin_api::view::kind::{Align, KeyRule};
use geppio_plugin_api::view::{
    ChoiceNode, Content, Data, Flag, Kind, Lines, Node, NodeKey, SwitchNode, Target, Text, Written,
};
use geppio_plugin_api::{Texts, Tree};
use geppui::automation::id_part;

use super::{
    Blocks, Choice, Choosable, FEW, Named, Piece, Prepared, Run, SPACES, Switch, TREE_SIZE, What,
    Worded,
};
use crate::words::{Words, cost_of};
use crate::written::{self, As, MOST, Read};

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
        written: BTreeSet::new(),
        spaces: HashSet::new(),
        count: 0,
        left: TREE_SIZE,
        room: MOST,
        long: false,
        shown_while: Vec::new(),
        named: HashMap::new(),
        holders: Vec::new(),
        scrolls: false,
    };
    let root = maker.piece(tree.root(), &Place::Area(area));
    let mut nodes = Vec::with_capacity(maker.count as usize);
    in_order(&root, None, &mut nodes);
    let copied = nodes.iter().filter_map(|(own, _)| match &own.what {
        What::Copy { of } => Some(of.clone()),
        _ => None,
    });
    let copied = copied.collect();
    // In an area where something takes what the rest leaves, how high all of that is matters; and
    // one in which free space is shared out is laid out as a whole.
    let may_be_flat = root.flat && !maker.scrolls && !root.shares_room();
    let flat = may_be_flat && maker.holds_much(std::slice::from_ref(tree.root()));
    Prepared {
        root,
        run,
        reads: maker.reads.into_iter().collect(),
        written: maker.written.into_iter().collect(),
        nodes,
        named: maker.named,
        holders: maker.holders,
        copied,
        scrolls: maker.scrolls,
        flat,
    }
}

/// Every node from `piece` on, each parent before its children, with the place of its parent.
fn in_order(piece: &Arc<Piece>, around: Option<u32>, nodes: &mut Vec<(Arc<Piece>, Option<u32>)>) {
    nodes.push((piece.clone(), around));
    for child in &piece.children {
        in_order(child, Some(piece.place), nodes);
    }
}

/// What the texts of a node, and what the plugin writes in a field, cost for it to count as one more
/// ([`Words::cost`]). What counts no more than [`FEW`] is then about what one draw may cost at the most.
const TEXTS: usize = 128;
/// What a text counts that the plugin sets while it runs. Of the longest in Latin letters, a draw has
/// room for four.
const BOUND: usize = FEW / 4;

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
        lies: Lies,
        /// Whether what is around it gives it its room, whatever is in it.
        given: bool,
    },
}

/// How a node lies in what it is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lies {
    /// In a column, which gives it all of its width.
    Wide,
    /// In a column, which gives it the width that it needs.
    Narrow,
    /// Beside others, or alone in the middle of something.
    Beside,
}

impl Lies {
    /// How what is in `node` lies.
    fn inside(node: &Node) -> Lies {
        match node.content() {
            Content::Column(own) if own.align == Align::Stretch => Lies::Wide,
            Content::Column(_) => Lies::Narrow,
            Content::Scroll | Content::Tab(_) => Lies::Wide,
            _ => Lies::Beside,
        }
    }
}

/// Whether `child` gets its room from `node`, which has its own from what is around it: its width, the
/// rest of a row or all of a column, and no more height than there is. Any other is as wide as what is
/// in it wants to be, up to that; and a row of a list is as high as what is in it, as is one that
/// wraps.
fn gives_room(node: &Node, child: &Node) -> bool {
    let takes_all = matches!(child.kind(), Kind::List | Kind::Tabs);
    match node.content() {
        Content::Column(own) => takes_all || own.align == Align::Stretch,
        Content::ListItem(_) => false,
        Content::Row(own) if own.wrap => false,
        Content::Row(_) => {
            takes_all
                || matches!(child.content(), Content::Column(own) | Content::Row(own) if own.grow)
        }
        _ => true,
    }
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
    /// The numbers given for the ids of nodes ([`Piece::space`]).
    spaces: HashSet<u64>,
    /// How many nodes it came to.
    count: u32,
    reads: BTreeSet<Binding>,
    written: BTreeSet<written::Place>,
    /// How much text the tree may still hold, and how much of what is read into blocks.
    left: usize,
    room: usize,
    /// Whether the node being made is in a `scroll` that is laid flat.
    long: bool,
    /// The flags that the node being made shows by: those of the nodes it is in, then its own.
    shown_while: Vec<Flag>,
    named: HashMap<Target, Named>,
    holders: Vec<Arc<Piece>>,
    scrolls: bool,
}

impl<'a> Maker<'a> {
    fn piece(&mut self, node: &'a Node, place: &Place<'_>) -> Arc<Piece> {
        let at = self.count;
        self.count += 1;
        let (within, path, lies, given) = match place {
            Place::Area(area) => (Within::Area(area), String::new(), Lies::Wide, true),
            Place::Child {
                within,
                path,
                index,
                lies,
                given,
            } => (*within, format!("{path}-{index}"), *lies, *given),
        };
        let flat = match node.kind() {
            Kind::Column => lies == Lies::Wide,
            Kind::Tabs => lies != Lies::Beside,
            _ => false,
        };
        let name = match node.key() {
            Some(key) => format!("{}-{}", within.id(), part(key)),
            None => format!("{}-at{path}", within.id()),
        };
        let id = self.id(name);
        let what = self.what(node, &id, within);
        self.scrolls |= matches!(node.kind(), Kind::Scroll | Kind::List);
        // How large one is that goes by what is in it is not known from a part of that.
        let may_be_long = node.kind() == Kind::Scroll && given && !self.long;
        let long = may_be_long && self.holds_much(node.children());
        self.long |= long;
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
        let lies = Lies::inside(node);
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
                        lies,
                        given: given && gives_room(node, child),
                    },
                )
            })
            .collect();
        self.long &= !long;
        let target = target(node, within);
        let piece = Arc::new(Piece {
            kind: node.kind(),
            key: node.key().cloned(),
            same: target.clone().map(|target| Arc::new((node.kind(), target))),
            visible: node.visible().clone(),
            what,
            children,
            place: at,
            space: self.space(&id),
            flat,
            long,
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

    /// Whether `nodes`, with all that is in them, count more than [`FEW`].
    fn holds_much(&self, nodes: &[Node]) -> bool {
        self.count_of(nodes, FEW) > FEW
    }

    /// What `nodes` count: 1 each, more for their texts by what those cost to draw, and what is in
    /// them. Past `most` nothing more is looked at.
    fn count_of(&self, nodes: &[Node], most: usize) -> usize {
        let mut count = 0;
        for node in nodes {
            let options = node.options().iter().map(|option| &option.label);
            let texts = node.texts().map(|(_, text)| text).chain(options);
            let written = match node.content() {
                Content::TextField(own) if !own.value.raw().is_empty() => cost_of(own.value.raw()),
                Content::RichText(own) => cost_of_written(&own.text),
                Content::CodeBlock(own) => cost_of_written(&own.text),
                _ => 0,
            };
            count += 1 + (written + texts.map(|text| self.cost_of(text)).sum::<usize>()) / TEXTS;
            if count > most {
                break;
            }
            count += self.count_of(node.children(), most - count);
        }
        count
    }

    /// About what `text` costs to draw.
    fn cost_of(&self, text: &Text) -> usize {
        match text {
            Text::Data(data) => cost_of(data.raw()),
            Text::Key { key, args } => {
                let written = self.texts.get(key, self.locale).unwrap_or_default();
                let args = args.iter().map(Data::raw).map(cost_of);
                cost_of(written) + args.sum::<usize>()
            }
            Text::Bound { .. } => BOUND * TEXTS,
        }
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

    /// The number of `id` ([`Piece::space`]).
    fn space(&mut self, id: &str) -> u64 {
        let mut hasher = DefaultHasher::new();
        id.hash(&mut hasher);
        let mut own = hasher.finish() / SPACES * SPACES;
        // Two ids may come to one number, and a plugin may have looked for two that do.
        while !self.spaces.insert(own) {
            own = own.wrapping_add(SPACES);
        }
        own
    }

    /// What `node` is, under the id it was given, where the nodes `within` something are.
    fn what(&mut self, node: &'a Node, id: &str, within: Within<'_>) -> What {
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
            Content::RichText(n) => What::Written {
                text: self.written(&n.text, As::Formatted),
                language: None,
                growing: self.flag(&n.growing),
            },
            Content::CodeBlock(n) => What::Written {
                text: self.written(&n.text, As::Code),
                language: n.language.as_ref().and_then(written::name_of),
                growing: self.flag(&n.growing),
            },
            Content::CopyButton(n) => What::Copy {
                of: Arc::new((Kind::RichText, named(n.of.clone(), within))),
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

    fn written(&mut self, text: &Written, how: As) -> Blocks {
        match text {
            Written::Data(data) => {
                Blocks::Fixed(Arc::new(Read::fixed(data.raw(), how, &mut self.room)))
            }
            Written::Bound(bind) => {
                let place = (bind.clone(), how);
                self.written.insert(place.clone());
                Blocks::Bound(place)
            }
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

/// About what a written text costs to draw. How long one is that the plugin sets while it runs, nobody
/// knows: it counts as much as makes what it is in one that holds much.
fn cost_of_written(text: &Written) -> usize {
    match text {
        Written::Data(data) => cost_of(data.raw()),
        Written::Bound(_) => (FEW + 1) * TEXTS,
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

/// How events name the node of `key`, one of a kind that has a name of its own, `within` something.
fn named(key: NodeKey, within: Within<'_>) -> Target {
    match within {
        Within::Row(_, list, row) => Target::in_row(list.clone(), row.clone(), key),
        Within::Area(_) | Within::List(..) => Target::node(key),
    }
}

/// How events name `node`, if they do.
fn target(node: &Node, within: Within<'_>) -> Option<Target> {
    let key = node.key()?.clone();
    match (node.kind().spec().key, within) {
        (KeyRule::Named, _) => Some(named(key, within)),
        (KeyRule::Child, Within::List(_, list)) => Some(Target::row_of(list.clone(), key)),
        // A tab: events name the `tabs` it is in, and the tab as what was chosen.
        (KeyRule::Child | KeyRule::Optional, _) => None,
    }
}
