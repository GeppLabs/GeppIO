//! Whether an event that waited still has use when its plugin comes to take it. The surface goes
//! on meanwhile: the plugin may have given another tree, set the value again, or hidden or
//! disabled the node.
//!
//! What the person **asked for** (`activate`, `submit`) is told only while they could ask for it
//! again: a button that went off meanwhile gives nothing, so a second click on it does not act
//! again. What a control **holds** (`select`, `change`) is told until the plugin sets it itself,
//! though it is hidden or disabled by then, since the control still holds it.

use super::{UiHappened, UiValue};
use crate::bind::Binding;
use crate::view::{Kind, Node, NodeKey, Tree};

/// What an event was about when it happened, as the person saw it: the kind of its node, and the
/// revision of what the node held. The host keeps it beside the event; no frame has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiSeen {
    kind: Kind,
    revision: Option<u64>,
}

impl UiSeen {
    /// What a person saw of a node of `kind` whose content the plugin gave at `revision`: for who
    /// draws a tree and has no node of it any more when the person acts.
    pub fn new(kind: Kind, revision: Option<u64>) -> UiSeen {
        UiSeen { kind, revision }
    }
}

impl UiHappened {
    /// What it is about in `drawn`, the tree the person acted on. `None` when it is about no
    /// node, or when no node there gives it: one of another kind, or one without the option, the
    /// row or the tab that was chosen.
    pub fn seen_in(&self, drawn: &Tree) -> Option<UiSeen> {
        let node = drawn.find(self.target()?)?;
        let kind = node.kind();
        let gives = match self {
            UiHappened::Select { value, .. } => offers(node, value),
            UiHappened::Change { value, .. } => {
                matches!(value, UiValue::Text(_)) == (kind == Kind::TextField)
            }
            _ => true,
        };
        let seen = UiSeen {
            kind,
            revision: node.revision(),
        };
        (gives && self.kind().spec().from.contains(&kind)).then_some(seen)
    }

    /// Whether `latest`, the surface's latest tree, still has use for it, `seen` being what it
    /// was about and `set` as in [`Flag::is_on`](crate::view::Flag::is_on). One about no node
    /// fits every tree.
    ///
    /// Not to be asked of what happened before a run's first tree. The plugin gave that tree
    /// knowing nothing of it, and what starts a plugin would be lost.
    pub fn fits(
        &self,
        seen: Option<UiSeen>,
        latest: &Tree,
        set: impl Fn(&Binding) -> bool,
    ) -> bool {
        let Some(target) = self.target() else {
            return true;
        };
        let off = |node: &Node| node.disabled().is_some_and(|flag| flag.is_on(&set));
        let node = match self {
            UiHappened::Activate { .. } | UiHappened::Submit { .. } => {
                let shown = latest.find_shown(target, &set);
                shown.filter(|node| !off(node))
            }
            _ => latest.find(target),
        };
        let (Some(seen), Some(node)) = (seen, node) else {
            return false;
        };
        let held = seen.revision == node.revision();
        let use_for_it = match self {
            UiHappened::Select { value, .. } => held && offers(node, value),
            UiHappened::Change { .. } => held,
            _ => true,
        };
        use_for_it && seen.kind == node.kind()
    }

    /// Whether it says all that `waiting`, an earlier event of the same surface, said: both tell
    /// how the same thing is now. It may then take that one's place, and nothing is lost; a
    /// `select` or a `change` only when nothing came between the two, which the caller sees and
    /// this does not. What was lost of a surface is counted for its next event, whichever that is.
    pub fn replaces(&self, waiting: &UiHappened) -> bool {
        let kind = self.kind();
        kind.spec().latest && kind == waiting.kind() && self.target() == waiting.target()
    }
}

/// Whether `node` has an option, a row or a tab named `key`.
fn offers(node: &Node, key: &NodeKey) -> bool {
    let mut options = node.options().iter();
    let mut children = node.children().iter();
    options.any(|option| option.key == *key) || children.any(|child| child.key() == Some(key))
}

#[cfg(test)]
mod tests;
