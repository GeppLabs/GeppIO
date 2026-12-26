//! What a node holds from one tree to the next, and who said so: "What the person did wins until
//! the tree changes it" (`docs/architecture/plugin-api.md`, "Trees"). Nothing here knows a window.

use geppio_plugin_api::view::{Data, NodeKey};

use crate::prepared::{Piece, What};

/// What a node holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Held {
    /// What is written in a field.
    Text(Data),
    /// Whether a switch or a checkbox is on.
    On(bool),
    /// The option, the row or the tab that is chosen.
    Chosen(Option<NodeKey>),
}

impl Held {
    /// What its tree gives `piece` to hold; none for a kind that holds nothing.
    fn given(piece: &Piece) -> Option<Held> {
        Some(match piece.what() {
            What::TextField { value, .. } => Held::Text(value.clone()),
            What::Toggle(own) | What::Checkbox(own) => Held::On(own.value),
            What::Select(own) | What::Segmented(own) => Held::Chosen(own.value.clone()),
            What::List { selected, .. } => Held::Chosen(selected.clone()),
            What::Tabs { value, .. } => Held::Chosen(Some(value.clone())),
            _ => return None,
        })
    }

    /// Whether `piece` still has the option, the row or the tab that is chosen, if one is.
    fn is_in(&self, piece: &Piece) -> bool {
        let Held::Chosen(Some(chosen)) = self else {
            return true;
        };
        match piece.what() {
            What::Select(own) | What::Segmented(own) => {
                own.options.iter().any(|option| *option.key == *chosen)
            }
            _ => {
                let mut rows = piece.children().iter();
                rows.any(|row| row.key() == Some(chosen))
            }
        }
    }
}

/// What is known of a node that holds something.
#[derive(Debug)]
pub(crate) struct Own {
    held: Held,
    /// The number of what its tree gave it last.
    revision: u64,
    /// The act by which the person made it hold this; none for what a tree gave.
    act: Option<u64>,
    /// Whether a tree made it hold something else since it was drawn.
    news: bool,
}

impl Own {
    /// What `piece`, a node that no tree had before, holds; none for a kind that holds nothing.
    pub(crate) fn new(piece: &Piece) -> Option<Own> {
        Some(Own {
            held: Held::given(piece)?,
            revision: piece.what().revision()?,
            act: None,
            news: true,
        })
    }

    /// The node is `piece` in another tree. `hears_from` is the first of the person's acts that the
    /// plugin's run hears, when this is the first tree of that run: it knows nothing of what the
    /// area shows, so what it gives is applied whatever its number, but to what the person did and
    /// the run hears of.
    pub(crate) fn follow(&mut self, piece: &Piece, hears_from: Option<u64>) {
        let Some(revision) = piece.what().revision() else {
            return;
        };
        let applies = match hears_from {
            Some(first) => self.act.is_none_or(|act| act < first),
            None => revision != self.revision,
        };
        self.revision = revision;
        // What was chosen may be gone: then what the tree gives is all there is.
        if (applies || !self.held.is_in(piece))
            && let Some(given) = Held::given(piece)
        {
            self.news |= applies && given != self.held;
            self.held = given;
            self.act = None;
        }
    }

    /// The person made it hold `held`.
    pub(crate) fn did(&mut self, held: Held, act: u64) {
        *self = Own {
            held,
            revision: self.revision,
            act: Some(act),
            news: false,
        };
    }

    /// The plugin made it hold `held` without a tree, and it shows already.
    pub(crate) fn place(&mut self, held: Held) {
        self.held = held;
        self.act = None;
        self.news = false;
    }

    /// There is no room for what is written in it: it is empty.
    pub(crate) fn empty(&mut self) {
        self.place(Held::Text(Data::default()));
        self.news = true;
    }

    pub(crate) fn held(&self) -> &Held {
        &self.held
    }

    pub(crate) fn is_on(&self) -> bool {
        self.held == Held::On(true)
    }

    /// The key of what is chosen.
    pub(crate) fn chosen(&self) -> Option<&NodeKey> {
        match &self.held {
            Held::Chosen(chosen) => chosen.as_ref(),
            _ => None,
        }
    }

    /// What is written in it.
    pub(crate) fn text(&self) -> Option<&Data> {
        match &self.held {
            Held::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The same, when a tree wrote it and not the person.
    pub(crate) fn given_text(&self) -> Option<&Data> {
        self.text().filter(|_| self.act.is_none())
    }

    /// Whether a tree made it hold something else since the last time this was asked.
    pub(crate) fn take_news(&mut self) -> bool {
        std::mem::take(&mut self.news)
    }
}

#[cfg(test)]
mod tests;
