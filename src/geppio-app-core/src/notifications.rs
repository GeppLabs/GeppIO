//! The list behind the bell: what happened in this session, from GeppIO and from plugins, newest
//! first. It starts empty at launch and is never stored.
//!
//! The list only keeps. It reads no clock (the caller gives the time), draws nothing and says
//! nothing: what has to be said as it comes is said by the window's voice, as any other message.
use crate::text::{Msg, Text, TextArg};

/// Most entries kept.
pub const MAX_NOTIFICATIONS: usize = 20;

/// Who posted a notification.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    Geppio,
    /// A plugin, by its id.
    Plugin(String),
}

/// How much a notification asks of the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Something to know.
    Info,
    /// Something may need the person.
    Warning,
    /// Something failed.
    Error,
}

/// One entry of the list, made by [`Notification::own`] or [`Notification::of_plugin`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Notification {
    /// Its number in the list, which gives it: no other entry of the session has it.
    pub number: u64,
    pub owner: Owner,
    /// What it is about, among the notifications of its owner.
    pub subject: String,
    pub level: Level,
    /// A message, or the name of the plugin that posted it.
    pub title: TextArg,
    /// A message, or the plugin's own words.
    pub message: TextArg,
    /// More about it, in no language of the interface (a failure's text).
    pub detail: Option<String>,
    /// When it happened, in milliseconds since the Unix epoch.
    pub at: f64,
    /// Whether the person has read it.
    pub read: bool,
    /// Whether it stays in a full list whatever comes after it ([`Notification::staying`]).
    pub stays: bool,
}

impl Notification {
    /// GeppIO's own about `subject`, its words in the interface's language.
    pub fn own(subject: impl Into<String>, level: Level, title: Msg, text: Text, at: f64) -> Self {
        Self::new(Owner::Geppio, subject.into(), level, title, text, at)
    }

    /// One that the plugin `id` posts about `subject`, in its own words, shown as written. Its title
    /// is the plugin's `name`, so the person sees whose words they are: the caller takes it from
    /// what is installed, never from what the plugin asks for.
    pub fn of_plugin(
        id: &str,
        name: &str,
        subject: impl Into<String>,
        level: Level,
        text: impl Into<String>,
        at: f64,
    ) -> Self {
        let owner = Owner::Plugin(id.to_owned());
        Self::new(owner, subject.into(), level, name, text.into(), at)
    }

    fn new(
        owner: Owner,
        subject: String,
        level: Level,
        title: impl Into<TextArg>,
        message: impl Into<TextArg>,
        at: f64,
    ) -> Self {
        Self {
            number: 0,
            owner,
            subject,
            level,
            title: title.into(),
            message: message.into(),
            detail: None,
            at,
            read: false,
            stays: false,
        }
    }

    /// The same with more about it, shown as written.
    #[must_use]
    pub fn detailed(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// The same, and no other entry pushes it out of a full list: it leaves when it is so no more, or
    /// when the person takes it away. Only for what GeppIO says itself: of a plugin's it changes
    /// nothing.
    #[must_use]
    pub fn staying(mut self) -> Self {
        self.stays = self.owner == Owner::Geppio;
        self
    }
}

/// What the person does in the list, by an entry's number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Read(u64),
    ReadAll,
    Dismiss(u64),
    Clear,
}

/// The notifications of one window, newest first.
#[derive(Clone, Debug, Default)]
pub struct Notifications {
    items: Vec<Notification>,
    /// The number given last.
    last: u64,
}

impl Notifications {
    /// Puts `item` at the top, not read. It takes the place of the one that its owner posted about
    /// the same subject, if any. Past [`MAX_NOTIFICATIONS`] the oldest entry of the owner that has
    /// the most leaves: one that posts without end takes no more than an equal share, and the
    /// places that nobody else uses. One that stays ([`Notification::staying`]) leaves only a list
    /// of nothing else.
    pub fn post(&mut self, mut item: Notification) {
        self.items
            .retain(|other| (&other.owner, &other.subject) != (&item.owner, &item.subject));
        self.last += 1;
        (item.number, item.read) = (self.last, false);
        self.items.insert(0, item);
        if self.items.len() > MAX_NOTIFICATIONS {
            let of = |owner: &Owner| self.items.iter().filter(|i| i.owner == *owner).count();
            let goes = |item: &&Notification| !item.stays;
            let most = self.items.iter().filter(goes).map(|item| of(&item.owner));
            let most = most.max();
            // From the oldest on, the first of those with the most.
            let leaves = (self.items.iter())
                .rposition(|item| goes(&item) && Some(of(&item.owner)) == most)
                .unwrap_or(self.items.len() - 1);
            self.items.remove(leaves);
        }
    }

    /// Does what the person asked for; an entry that has gone meanwhile is nothing to do.
    pub fn act(&mut self, action: Action) {
        match action {
            Action::Read(number) => {
                for item in &mut self.items {
                    item.read |= item.number == number;
                }
            }
            Action::ReadAll => self.items.iter_mut().for_each(|item| item.read = true),
            Action::Dismiss(number) => self.items.retain(|item| item.number != number),
            Action::Clear => self.items.clear(),
        }
    }

    /// Takes away what `owner` posted about `subject`, if it is still there: it is so no more.
    pub fn remove(&mut self, owner: &Owner, subject: &str) {
        self.items
            .retain(|item| (&item.owner, item.subject.as_str()) != (owner, subject));
    }

    /// Takes away what `owner` posted: a plugin that is no longer there has nothing to show.
    pub fn remove_owner(&mut self, owner: &Owner) {
        self.items.retain(|item| item.owner != *owner);
    }

    /// The entries, newest first.
    pub fn items(&self) -> &[Notification] {
        &self.items
    }

    /// How many the person has not read (the bell's mark).
    pub fn unread(&self) -> usize {
        self.items.iter().filter(|item| !item.read).count()
    }
}

#[cfg(test)]
mod tests;
