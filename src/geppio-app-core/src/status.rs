//! The items of a window's status bar. GeppIO's draw themselves. A plugin's is only what it says
//! and does: the bar draws it, after a line that parts the plugins' from GeppIO's, and says that it
//! is a plugin's, and which, in its tooltip and to a screen reader. At a glance its icon and its
//! text can still be like those of one of GeppIO's.
use std::rc::Rc;

use geppui::{Metrics, Theme};
use gpui::{AnyElement, Context, SharedString, Window};

use crate::contributor::Owner;

#[cfg(test)]
mod tests;

/// The end of the bar that an item of GeppIO stands at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Where the bar is read from. The plugins' items come after the last one here.
    Start,
    End,
}

/// The look of the bar in one frame, and what the window does in it.
#[derive(Clone, Copy)]
pub struct StatusFrame {
    pub m: Metrics,
    pub t: Theme,
    /// The window is narrow: the items stand closer.
    pub narrow: bool,
    /// The layout is being edited: the bar takes no input.
    pub locked: bool,
}

/// Adds the elements of an item to those before it, from the window's state `W`; none while it has
/// nothing to say.
pub type DrawItem<W> = fn(&W, &StatusFrame, &mut Vec<AnyElement>, &mut Context<W>);

/// An item of GeppIO.
pub struct OwnItem<W> {
    pub side: Side,
    pub draw: DrawItem<W>,
}

/// What a press on a plugin's item does.
pub type Act<W> = Rc<dyn Fn(&mut W, &mut Window, &mut Context<W>)>;

/// The item of a plugin.
pub struct StatusItem<W> {
    owner: Owner,
    /// The id of its element.
    id: SharedString,
    plugin: SharedString,
    title: SharedString,
    icon: SharedString,
    text: Option<SharedString>,
    act: Act<W>,
}

impl<W> StatusItem<W> {
    /// The item of the installed plugin `owner`, called `title`. The name of the `plugin` is what
    /// GeppIO knows it by, never what the item says of itself.
    pub fn new(
        owner: Owner,
        plugin: impl Into<SharedString>,
        icon: impl Into<SharedString>,
        title: impl Into<SharedString>,
        act: impl Fn(&mut W, &mut Window, &mut Context<W>) + 'static,
    ) -> Self {
        Self {
            owner,
            id: format!("status-plugin-{}", owner.element()).into(),
            plugin: plugin.into(),
            title: title.into(),
            icon: icon.into(),
            text: None,
            act: Rc::new(act),
        }
    }

    /// The same item, with `text` beside its icon. Without one it is its icon alone.
    pub fn with_text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = Some(text.into());
        self
    }

    pub fn owner(&self) -> Owner {
        self.owner
    }

    /// The id of its element in the bar.
    pub fn id(&self) -> &SharedString {
        &self.id
    }

    /// The name of its plugin: it comes before the title wherever that is read.
    pub fn plugin(&self) -> &SharedString {
        &self.plugin
    }

    pub fn title(&self) -> &SharedString {
        &self.title
    }

    pub fn icon(&self) -> &SharedString {
        &self.icon
    }

    pub fn text(&self) -> Option<&SharedString> {
        self.text.as_ref()
    }

    pub fn act(&self) -> Act<W> {
        self.act.clone()
    }
}

/// A plugin has an item already: each has one place in the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SecondItem {
    pub owner: Owner,
}

impl std::fmt::Display for SecondItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let id = self.owner.installation();
        write!(f, "the installation `{id}` has a status item already")
    }
}

impl std::error::Error for SecondItem {}

/// The items of the bar: GeppIO's as they are declared, and those of the plugins, in the order that
/// they are given.
pub struct StatusItems<W: 'static> {
    own: &'static [OwnItem<W>],
    plugins: Vec<StatusItem<W>>,
}

impl<W: 'static> StatusItems<W> {
    /// The items `own` of GeppIO, and none of a plugin.
    pub fn new(own: &'static [OwnItem<W>]) -> Self {
        Self {
            own,
            plugins: Vec::new(),
        }
    }

    /// GeppIO's items at `side`, in their order.
    pub fn own(&self, side: Side) -> impl Iterator<Item = &OwnItem<W>> {
        self.own.iter().filter(move |item| item.side == side)
    }

    /// The items of the plugins, in their order.
    pub fn plugins(&self) -> &[StatusItem<W>] {
        &self.plugins
    }

    /// Puts `items` in the place of all that the plugins had here, in the order given: that of the
    /// installed plugins, so that one which was updated keeps its place. Gives back those of an
    /// installation that has one already; the first of each stays.
    pub fn set_plugins(
        &mut self,
        items: impl IntoIterator<Item = StatusItem<W>>,
    ) -> Vec<SecondItem> {
        self.plugins.clear();
        let mut refused = Vec::new();
        for item in items {
            let installation = item.owner.installation();
            let mut plugins = self.plugins.iter();
            if plugins.any(|own| own.owner.installation() == installation) {
                refused.push(SecondItem { owner: item.owner });
            } else {
                self.plugins.push(item);
            }
        }
        refused
    }

    /// Changes the text of the item of `owner`, and says whether that is another one now. An item
    /// that came without a text stays its icon alone, so that no text moves the items after it.
    pub fn set_text(&mut self, owner: Owner, text: impl Into<SharedString>) -> bool {
        let text = text.into();
        let mut plugins = self.plugins.iter_mut();
        let own = plugins.find(|item| item.owner == owner);
        match own.and_then(|item| item.text.as_mut()) {
            Some(shown) if *shown != text => {
                *shown = text;
                true
            }
            _ => false,
        }
    }

    /// Takes the item of `owner` out, and says whether it had one: for a plugin that may no longer
    /// show it.
    pub fn remove(&mut self, owner: Owner) -> bool {
        let before = self.plugins.len();
        self.plugins.retain(|item| item.owner != owner);
        self.plugins.len() < before
    }
}
