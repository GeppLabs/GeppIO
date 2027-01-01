//! A tree worked out for drawing: every text as it is drawn, in one language, and the id of every
//! node. It is made off the interface's thread and names no type of the interface framework, so
//! the thread that made it can also be the one that lets go of it.

mod make;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use geppio_plugin_api::bind::Binding;
use geppio_plugin_api::icon::Icon;
use geppio_plugin_api::limits::AREA_BLOCKS;
use geppio_plugin_api::text::Locale;
use geppio_plugin_api::view::kind::{ButtonVariant, Justify, Kind, TextVariant};
use geppio_plugin_api::view::{Color, Data, Flag, Lines, NodeKey, Stack, Target};
use geppio_plugin_api::{Texts, Tree};

use crate::values::Values;
use crate::words::Words;
use crate::written::{Place, Read, Reads};

/// The most a prepared tree holds of texts, in the measure of [`Words::size`]: four times what a
/// frame can hold of them. Only a tree that names one long text of its plugin's tables
/// thousands of times, each with an argument, comes near it; what is past it is cut.
pub(crate) const TREE_SIZE: usize = 1 << 20;

/// What scrolls and holds more than this is laid flat, and only what is in view of it is drawn
/// ([`crate::flat`]): so many nodes, or fewer with much text. What it looks like is no matter of that.
pub(crate) const FEW: usize = 64;

/// How many numbers each node has for itself ([`Piece::space`]): more than a text has blocks.
pub(crate) const SPACES: u64 = 1 << 15;
const _: () = assert!(SPACES > AREA_BLOCKS as u64);

/// A tree ready to be drawn. Nothing changes one: another tree, another language or another place
/// is another one.
#[derive(Debug)]
pub struct Prepared {
    root: Arc<Piece>,
    run: Run,
    reads: Vec<Binding>,
    written: Reads,
    /// Every node, each parent before its children, with the place here of what it is in.
    nodes: Vec<(Arc<Piece>, Option<u32>)>,
    named: HashMap<Target, Named>,
    holders: Vec<Arc<Piece>>,
    /// The texts that a control of it copies.
    copied: HashSet<Same>,
    scrolls: bool,
    flat: bool,
}

/// The run of the plugin that gave a tree: what the person did before it came to know of an area
/// is told apart by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    /// Its number, which no other run of the plugin has.
    pub number: u64,
    /// The first of the person's acts that it hears ([`crate::Happened::act`]).
    pub hears_from: u64,
}

impl Run {
    /// What stands for a run in a view file: it hears of nothing the person does.
    pub const FILE: Run = Run {
        number: 0,
        hears_from: u64::MAX,
    };
}

/// How a node is known from one tree to the next: by its kind and by how events name it.
pub(crate) type Same = Arc<(Kind, Target)>;

/// A node that events name.
#[derive(Debug)]
struct Named {
    piece: Arc<Piece>,
    /// What has to be on for it to show: the flags of the nodes it is in and its own, but those
    /// that are always on.
    shown_while: Vec<Flag>,
}

/// A node ready to be drawn.
#[derive(Debug)]
pub(crate) struct Piece {
    id: Arc<str>,
    kind: Kind,
    key: Option<NodeKey>,
    same: Option<Same>,
    /// Its place in [`Prepared::nodes`].
    place: u32,
    space: u64,
    flat: bool,
    long: bool,
    visible: Flag,
    what: What,
    children: Vec<Arc<Piece>>,
}

/// What a node is, with its texts as they are drawn. The fields are the contract's.
#[derive(Debug)]
pub(crate) enum What {
    /// `column`.
    Column(Stack),
    /// `row`.
    Row(Stack),
    /// `scroll`.
    Scroll,
    /// `divider`.
    Divider,
    /// `text`.
    Text {
        /// What it says.
        text: Worded,
        /// What it is for.
        variant: TextVariant,
        /// Its colour, if not that of its variant.
        color: Option<Color>,
        /// Whether a line that does not fit goes on in another.
        wrap: bool,
    },
    /// `richText` and `codeBlock`.
    Written {
        /// What it shows.
        text: Blocks,
        /// The library's name for the language of a code, if it has one.
        language: Option<&'static str>,
        /// Whether more of it is to come.
        growing: Flag,
    },
    /// `copyButton`.
    Copy {
        /// The text that it copies, in its own row or outside all rows as it is.
        of: Same,
    },
    /// `icon`.
    Icon {
        /// The icon.
        icon: Icon,
        /// Its colour, if not that of the text around it.
        color: Option<Color>,
        /// What it says to who does not see it.
        label: Option<Worded>,
    },
    /// `badge`.
    Badge {
        /// What it says.
        text: Worded,
        /// Its colour, if not the usual one.
        color: Option<Color>,
    },
    /// `empty`.
    Empty {
        /// What is missing.
        title: Worded,
        /// What to do about it.
        body: Option<Worded>,
        /// An icon above.
        icon: Option<Icon>,
    },
    /// `button`.
    Button {
        /// What it does.
        label: Worded,
        /// An icon before the text.
        icon: Option<Icon>,
        /// Whether only the icon shows.
        icon_only: bool,
        /// How much it stands out.
        variant: ButtonVariant,
        /// Whether it does nothing now.
        disabled: Flag,
    },
    /// `textField`.
    TextField {
        /// Its accessible name.
        label: Worded,
        /// What the tree gives it, as it was written.
        value: Data,
        /// What it shows while it is empty.
        placeholder: Option<Worded>,
        /// Whether nobody can write in it now.
        disabled: Flag,
        /// The number of what the tree gives it.
        revision: u64,
    },
    /// `toggle`.
    Toggle(Switch),
    /// `checkbox`.
    Checkbox(Switch),
    /// `select`.
    Select(Choice),
    /// `segmented`.
    Segmented(Choice),
    /// `list`.
    List {
        /// Its accessible name.
        label: Worded,
        /// The row the tree gives it.
        selected: Option<NodeKey>,
        /// The number of what the tree gives it.
        revision: u64,
    },
    /// `listItem`.
    ListItem {
        /// How the row is announced, and found by typing.
        name: Worded,
    },
    /// `tabs`.
    Tabs {
        /// Its accessible name.
        label: Worded,
        /// The tab the tree gives it.
        value: NodeKey,
        /// The number of what the tree gives it.
        revision: u64,
    },
    /// `tab`.
    Tab {
        /// Its text.
        label: Worded,
    },
}

impl What {
    /// The flag that says whether nobody can use it now, for a kind that has one.
    pub(crate) fn disabled(&self) -> Option<&Flag> {
        match self {
            What::Button { disabled, .. } | What::TextField { disabled, .. } => Some(disabled),
            What::Toggle(own) | What::Checkbox(own) => Some(&own.disabled),
            What::Select(own) | What::Segmented(own) => Some(&own.disabled),
            _ => None,
        }
    }

    /// The number of what the tree gives it to hold, for a kind that holds something the person
    /// can change.
    pub(crate) fn revision(&self) -> Option<u64> {
        match self {
            What::TextField { revision, .. }
            | What::List { revision, .. }
            | What::Tabs { revision, .. } => Some(*revision),
            What::Toggle(own) | What::Checkbox(own) => Some(own.revision),
            What::Select(own) | What::Segmented(own) => Some(own.revision),
            _ => None,
        }
    }
}

/// What `toggle` and `checkbox` hold.
#[derive(Debug)]
pub(crate) struct Switch {
    /// Its text and accessible name.
    pub label: Worded,
    /// Whether the tree gives it on.
    pub value: bool,
    /// Whether nobody can change it now.
    pub disabled: Flag,
    /// The number of what the tree gives it.
    pub revision: u64,
}

/// What `select` and `segmented` hold.
#[derive(Debug)]
pub(crate) struct Choice {
    /// Its accessible name.
    pub label: Worded,
    /// The options, in order.
    pub options: Box<[Choosable]>,
    /// The option the tree gives it.
    pub value: Option<NodeKey>,
    /// Whether nobody can change it now.
    pub disabled: Flag,
    /// The number of what the tree gives it.
    pub revision: u64,
}

/// An option.
#[derive(Debug)]
pub(crate) struct Choosable {
    /// Its id, which no node and no other option of the tree has.
    pub id: Arc<str>,
    /// Its key, which what is drawn of it shares.
    pub key: Arc<NodeKey>,
    /// Its text.
    pub label: Worded,
    /// Whether nobody can choose it now.
    pub disabled: Flag,
}

/// A text of a node.
#[derive(Debug)]
pub(crate) enum Worded {
    /// One that only another tree changes.
    Fixed(Words),
    /// A value the plugin sets.
    Bound {
        /// Where the value is.
        bind: Binding,
        /// The lines of its place.
        lines: Lines,
        /// What shows until there is one.
        until: Option<Words>,
    },
}

impl Worded {
    /// The text now; none for a value that was not set and has nothing to show until it is.
    pub(crate) fn now<'a>(&'a self, values: &'a Values) -> Option<&'a Words> {
        match self {
            Worded::Fixed(words) => Some(words),
            Worded::Bound { bind, lines, until } => values.text(bind, *lines).or(until.as_ref()),
        }
    }
}

/// The text of a node that shows it in blocks.
#[derive(Debug)]
pub(crate) enum Blocks {
    /// One that only another tree changes.
    Fixed(Arc<Read>),
    /// A value the plugin sets.
    Bound(Place),
}

impl Blocks {
    /// What there is of it now; none for a value that was not set, or not to a text.
    pub(crate) fn now<'a>(&'a self, values: &'a Values) -> Option<&'a Arc<Read>> {
        match self {
            Blocks::Fixed(read) => Some(read),
            Blocks::Bound(place) => values.read(place),
        }
    }

    /// The whole of it as it was written; none for a value that was not set, or not to a text.
    pub(crate) fn raw<'a>(&'a self, values: &'a Values) -> Option<&'a Arc<str>> {
        match self {
            Blocks::Fixed(read) => read.raw(),
            Blocks::Bound((bind, _)) => values.raw(bind),
        }
    }
}

impl Prepared {
    /// Works `tree` out for a person who reads `locale`, with the tables of its plugin. `area` is
    /// the id of the area it is for, a well-formed one: the ids of the nodes start with it. `run` is the run of the plugin that gave the tree, or
    /// [`Run::FILE`].
    pub fn new(tree: &Tree, texts: &Texts, locale: Locale, area: &str, run: Run) -> Prepared {
        make::prepared(tree, texts, locale, area, run)
    }

    /// The root.
    pub(crate) fn root(&self) -> &Arc<Piece> {
        &self.root
    }

    /// The run that gave it.
    pub(crate) fn run(&self) -> Run {
        self.run
    }

    /// The nodes that hold something the person can change, shown or not.
    pub(crate) fn holders(&self) -> &[Arc<Piece>] {
        &self.holders
    }

    /// Whether a control of it copies the text `same`, shown or not.
    pub(crate) fn is_copied(&self, same: &Same) -> bool {
        self.copied.contains(same)
    }

    /// Whether something in it scrolls, shown or not.
    pub(crate) fn scrolls(&self) -> bool {
        self.scrolls
    }

    /// Whether the area itself is laid flat ([`crate::flat`]).
    pub(crate) fn is_flat(&self) -> bool {
        self.flat
    }

    /// Every node, shown or not.
    pub(crate) fn nodes(&self) -> impl ExactSizeIterator<Item = &Arc<Piece>> {
        self.nodes.iter().map(|(own, _)| own)
    }

    /// The node at `place` ([`Piece::place`]).
    pub(crate) fn node(&self, place: u32) -> Option<&Arc<Piece>> {
        Some(&self.nodes.get(place as usize)?.0)
    }

    /// What the node `own` of it is in; none of the root.
    pub(crate) fn around(&self, own: &Piece) -> Option<&Piece> {
        let (_, around) = self.nodes.get(own.place as usize)?;
        self.node((*around)?).map(|own| &**own)
    }

    /// The values it shows, each once.
    pub(crate) fn reads(&self) -> &[Binding] {
        &self.reads
    }

    /// What it shows of what its plugin sets as a formatted text, or as a code: that is read for it
    /// ([`crate::Readers`]).
    pub fn written(&self) -> &Reads {
        &self.written
    }

    /// The node that events name so, shown or not.
    pub(crate) fn find(&self, target: &Target) -> Option<&Arc<Piece>> {
        Some(&self.named.get(target)?.piece)
    }

    /// The nodes that `same` is in, from the root on, and itself; none when it is not in the tree.
    pub(crate) fn way_to(&self, same: &Same) -> Vec<Arc<Piece>> {
        let mut next = self.named_as(same).map(|named| named.piece.place);
        let mut way = Vec::new();
        while let Some((piece, around)) = next.and_then(|place| self.nodes.get(place as usize)) {
            way.push(piece.clone());
            next = *around;
        }
        way.reverse();
        way
    }

    /// Whether it has this node, shown or not.
    pub(crate) fn holds(&self, same: &Same) -> bool {
        self.named_as(same).is_some()
    }

    fn named_as(&self, same: &Same) -> Option<&Named> {
        let (kind, target) = &**same;
        let named = self.named.get(target)?;
        (named.piece.kind == *kind).then_some(named)
    }

    /// Whether it has this node where a person can act on it: neither the node nor one it is in is
    /// hidden, and it is not disabled.
    pub(crate) fn answers(&self, same: &Same, values: &Values) -> bool {
        let on = |flag: &Flag| flag.is_on(|bind| values.flag(bind));
        self.named_as(same).is_some_and(|own| {
            own.shown_while.iter().all(on) && !own.piece.what.disabled().is_some_and(on)
        })
    }

    /// Every node, each parent before its children.
    #[cfg(test)]
    pub(crate) fn pieces(&self) -> impl Iterator<Item = &Arc<Piece>> {
        let mut next = vec![&self.root];
        std::iter::from_fn(move || {
            let piece = next.pop()?;
            next.extend(piece.children.iter().rev());
            Some(piece)
        })
    }
}

impl Piece {
    /// Its id, which no other node of the tree has.
    pub(crate) fn id(&self) -> &Arc<str> {
        &self.id
    }

    /// Its kind.
    pub(crate) fn kind(&self) -> Kind {
        self.kind
    }

    /// The key that its plugin gave it.
    pub(crate) fn key(&self) -> Option<&NodeKey> {
        self.key.as_ref()
    }

    /// How it is known in the next tree, for a kind that events name; no other keeps anything.
    pub(crate) fn same(&self) -> Option<&Same> {
        self.same.as_ref()
    }

    /// Where it is among the nodes of its tree.
    pub(crate) fn place(&self) -> u32 {
        self.place
    }

    /// A number that no other node of the tree has, and that the same id has in every tree: what is
    /// drawn of a node of a column has its ids in a space of this number. So have none of the
    /// [`SPACES`] from it on, which are for the parts of a node that is laid flat as several.
    pub(crate) fn space(&self) -> u64 {
        self.space
    }

    /// The root of `tree`, with the last numbers of all for itself.
    #[cfg(test)]
    pub(crate) fn at_the_end(tree: Arc<Prepared>) -> Piece {
        let root = tree.root.clone();
        drop(tree);
        let root = Arc::into_inner(root).expect("nobody else has it");
        let space = u64::MAX / SPACES * SPACES;
        Piece { space, ..root }
    }

    /// Whether it lies in a column as if its children were that column's own: a column does, and
    /// `tabs` with what its open tab holds, where the column that they are in gives them all of its
    /// width.
    pub(crate) fn is_flat(&self) -> bool {
        self.flat
    }

    /// Whether it is a `scroll` that is laid flat ([`crate::flat`]): it holds more than [`FEW`],
    /// is in no other one, and has its room from what is around it.
    pub(crate) fn is_long(&self) -> bool {
        self.long
    }

    /// Whether it takes the free space of the stack that it is in.
    fn grows(&self) -> bool {
        matches!(&self.what, What::Column(own) | What::Row(own) if own.grow)
    }

    /// Whether the free space that it takes moves something in it, shown or not.
    fn shares_room(&self) -> bool {
        let What::Column(own) = &self.what else {
            return self.grows();
        };
        let moves = own.justify != Justify::Start;
        let mut children = self.children.iter().rev();
        let last = children.next().is_some_and(|last| last.shares_room());
        own.grow && (moves || last || children.any(|child| child.grows()))
    }

    /// Whether it shows now.
    pub(crate) fn is_shown(&self, values: &Values) -> bool {
        self.visible.is_on(|bind| values.flag(bind))
    }

    /// Whether something is drawn of it now: a badge without a text to see is not there, or an empty
    /// pill would say that something is wrong, and neither is a written text without a block.
    pub(crate) fn is_there(&self, values: &Values) -> bool {
        self.is_shown(values)
            && match &self.what {
                What::Badge { text, .. } => text.now(values).is_some_and(Words::seen),
                What::Written { text, .. } => text.now(values).is_some_and(|own| !own.is_empty()),
                _ => true,
            }
    }

    /// What it is.
    pub(crate) fn what(&self) -> &What {
        &self.what
    }

    /// Its children, in order.
    pub(crate) fn children(&self) -> &[Arc<Piece>] {
        &self.children
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_flat;
