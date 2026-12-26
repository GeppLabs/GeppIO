//! What a person does to a node, as the area hears of it from what is drawn. The area keeps what it
//! changed and tells the plugin ([`crate::surface`]).

use std::rc::Rc;

use geppio_plugin_api::view::kind::Kind;
use geppio_plugin_api::view::{Data, NodeKey};
use gpui::App;

use crate::prepared::Same;

/// Something done to a node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Did {
    /// A button was pressed.
    Pressed,
    /// A switch or a checkbox was turned: it is now what it was not.
    Turned,
    /// The option of this key was chosen: its own, as it was drawn. Its id may be that of another
    /// one in a tree that came since.
    Chose(NodeKey),
    /// The row or the tab of this number was chosen.
    WentTo(u64),
    /// The row of this number was activated.
    Activated(u64),
    /// A field holds this text now.
    Typed(Data),
    /// Enter was pressed in a field that holds this text.
    Submitted(Data),
}

/// What a person saw when they acted: the node as it was on screen, which another tree may have
/// changed since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    /// Its kind.
    pub kind: Kind,
    /// The number of what its tree gave it to hold, for a kind that has one; for a row, that of its
    /// list.
    pub revision: Option<u64>,
    /// The run of the plugin that gave the tree ([`crate::Run::number`]).
    pub run: u64,
}

/// Says what was done to which node, and what was on screen then.
pub(crate) type Tell = Rc<dyn Fn(&Same, Seen, Did, &mut App)>;

/// What a drawn node tells by: it holds nothing of the tree that it was drawn from.
#[derive(Clone)]
pub(crate) struct Teller {
    pub(crate) tell: Tell,
    pub(crate) same: Same,
    pub(crate) seen: Seen,
}

impl Teller {
    pub(crate) fn say(&self, did: Did, cx: &mut App) {
        (self.tell)(&self.same, self.seen, did, cx);
    }
}
