//! When an open document looks at its file again, and what it does with what it finds. Pure: the
//! host brings the hints and the time, reads the file and applies each answer ([`Step`]).
//!
//! - A hint says only that something may have changed there. The file is looked at once no hint
//!   came for [`SETTLE`], and at most [`AT_MOST`] after the first one. Without a hint there is
//!   nothing to wait for ([`Follow::due`]).
//! - A look compares one status of the file with what the document knows of it ([`Seen`]); only
//!   a different file is read. A save of the application's own changes what the document knows,
//!   so it needs no exception.
//! - A text that is taken costs the interface's thread time, the more the longer it is. A tab
//!   that took one waits before it takes the next, so that the reloads of a file that is written
//!   all the time take a small share of that thread, whatever its size ([`Follow::took`]). The
//!   last text always arrives. A tab that keeps its own text does not wait for its turn, not even
//!   when it has that text only since the wait began ([`Follow::typed`]).
//! - **What is in the tab alone is never replaced.** The text read becomes the tab's only when
//!   the tab has no change, or when its draft is that very text. Any other tab says that the
//!   file changed and keeps its draft.
//! - From then on that tab is never replaced here, not even when the person takes their changes
//!   back: those are one redo away. The tab asks about the file's text, and the person chooses one
//!   of the two. Their choice, a save, a reload or a rename of theirs ends it, and so does the
//!   file, when it holds the tab's draft, or is what the tab knows again while the tab says
//!   something of it.
//! - An operation of the person's that the file made fail counts like an answer
//!   ([`Follow::refused`]), and a look that began before it is not believed.
//! - A document whose last outcome is uncertain is left alone: only the person's own reload
//!   settles it.
use super::codec::DocumentError;

/// Milliseconds of a clock that never goes back.
pub type Millis = u64;

/// The quiet a file needs before it is looked at. A program writes a file in several steps, or
/// writes another one and moves it over, within some tens of milliseconds.
pub const SETTLE: Millis = 150;
/// The longest a hint waits for that quiet: a file written without a pause still shows.
pub const AT_MOST: Millis = 1_000;
/// The least time between a read and the next look, so that a file written many times a second is
/// not read as often, nor the editor's text replaced. The last text always arrives.
pub const APART: Millis = 500;
/// The reloads of one file take at most one part in this many of the interface's thread, while the
/// wait stays below [`LONGEST`]: after a text that took it 60 ms, the tab takes the next one 3 s
/// later. One that took 10 ms or less, which a frame has room for, holds back nothing: the next one
/// waits as after any read ([`APART`]).
pub const SHARE: Millis = 50;
/// The longest a tab waits before it takes the next text, however long the last one took. The
/// clock goes on while the machine sleeps, and that may be in the middle of a reload.
pub const LONGEST: Millis = 10_000;
/// The waits after a read that did not settle: the file's writer still holds it, or two reads
/// differ. After the last one the next hint asks again.
const AGAIN: [Millis; 3] = [150, 300, 600];

/// What one status of the file tells, against what the document knows of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Same,
    Different,
    /// Nothing is at the path.
    Missing,
    /// The system did not say.
    Unknown,
    /// Different, and reading it would bring it from elsewhere (a cloud file that is not on this
    /// computer).
    NotLocal,
    /// Different, and the one the tab asks about already: the person has not chosen yet.
    Asked,
}

/// What a read of a different file found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// The bytes the document knows: the file was replaced or touched, its content was not.
    Known,
    /// Other bytes, whose text is the tab's draft to the last character.
    Draft,
    /// Another text.
    Other,
    /// No text the tab can show, or not the folder the document was opened in.
    Refused(DocumentError),
    /// Nothing was at the path any more.
    Missing,
    /// Two reads differed, or the file could not be read now.
    Unsettled,
}

impl Found {
    /// A text that was read, by its `bytes` and as a tab shows it, against the bytes the
    /// document `knows` and its `draft`.
    pub fn text((bytes, text): (&[u8], &str), knows: &[u8], draft: &str) -> Self {
        if bytes == knows {
            Self::Known
        } else if text == draft {
            Self::Draft
        } else {
            Self::Other
        }
    }
}

/// What the tab is when an answer about its file arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    pub dirty: bool,
    pub uncertain: bool,
}

/// What the host does with an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing.
    Rest,
    /// It reads the file.
    Read,
    /// What had been said of the file (if anything) is no longer true. If the file was read,
    /// what was read is what the document knows from now on.
    Settled(Option<DocumentError>),
    /// The text read becomes the tab's; `quiet`: the tab shows it already.
    Take { quiet: bool },
    /// The tab says this of its file and keeps its text.
    Say(DocumentError),
}

/// When the file is to be looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wait {
    /// After the quiet that follows the hints, the first and the last of which came then.
    Hinted { first: Millis, last: Millis },
    /// Then.
    Until(Millis),
    /// Then, when it is the tab's turn to take another text ([`Follow::took`]).
    Turn(Millis),
}

/// One open document that follows its file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Follow {
    wait: Option<Wait>,
    /// How many reads in a row did not settle.
    tries: usize,
    /// The last look found nothing at the path.
    gone: bool,
    /// When a read of the file last settled, whatever it found.
    read: Option<Millis>,
    /// How long what that read found took the interface's thread.
    took: Millis,
    /// What the tab says of its file.
    said: Option<Said>,
    /// The tab had changes when it said something of its file, and nothing has settled that
    /// since: they may be one redo away.
    both: bool,
    /// An operation was refused after the look in flight began, which may have found the file as
    /// it was before.
    void: bool,
}

/// What a tab says of its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Said {
    code: DocumentError,
    /// It is what happened to an operation, not what the file is: a file that is what the tab
    /// knows does not take it back.
    stays: bool,
}

impl Follow {
    /// Something may have changed at the file's path.
    pub fn hint(&mut self, now: Millis) {
        self.tries = 0;
        self.wait = Some(match self.wait {
            Some(Wait::Hinted { first, .. }) => Wait::Hinted { first, last: now },
            _ => Wait::Hinted {
                first: now,
                last: now,
            },
        });
    }

    /// The file is to be looked at without waiting for quiet, unless a look is waited for already.
    /// The wait for the tab's turn is none.
    pub fn look(&mut self, now: Millis) {
        if matches!(self.wait, None | Some(Wait::Turn(_))) {
            self.wait = Some(Wait::Until(now));
        }
    }

    /// The person changed the tab's text. When the tab waits for its turn to take another one,
    /// that is not its to take any more: the file is looked at now (`true`), and the person is
    /// asked.
    pub fn typed(&mut self, now: Millis) -> bool {
        let waits = matches!(self.wait, Some(Wait::Turn(_)));
        if waits {
            self.look(now);
        }
        waits
    }

    /// When the file is to be looked at, if at all.
    pub fn due(&self) -> Option<Millis> {
        let at = match self.wait? {
            Wait::Hinted { first, last } => (last + SETTLE).min(first + AT_MOST),
            Wait::Until(at) | Wait::Turn(at) => at,
        };
        Some(self.read.map_or(at, |read| at.max(read + APART)))
    }

    /// What the last read found took the interface's thread `time` more: to compare it and give
    /// it to the tab, or to draw the first frame after that.
    pub fn took(&mut self, time: Millis) {
        self.took = self.took.saturating_add(time);
    }

    /// The host looks now: a hint that comes from here on asks for another look.
    pub fn begin(&mut self) {
        (self.wait, self.void) = (None, false);
    }

    /// What the tab says of its file, or of an operation on it.
    pub fn said(&self) -> Option<DocumentError> {
        self.said.map(|said| said.code)
    }

    /// The document has another file, or another text confirmed on the disk, by an operation of
    /// its own: what earlier answers left is about the old one. The pace of its reads stays.
    pub fn renewed(&mut self) {
        (self.tries, self.gone, self.said) = (0, false, None);
        self.both = false;
    }

    /// An operation of the person's on the document's own file was refused with `code`, and the
    /// tab says so. That counts like an answer here, whatever the code: the changes of a tab
    /// that has some wait for the person from now on. When the file is another one than the
    /// document knows, a look is asked for, with or without a hint, and no turn is waited for: the
    /// person is waiting for what is there.
    pub fn refused(&mut self, code: DocumentError, facts: Facts, now: Millis) {
        use DocumentError::{
            Busy, Conflict, Invalid, Limit, Missing, Oversized, Stale, Unavailable, Unconfirmed,
            Unsupported, Write,
        };
        let stays = match code {
            // What the file was then: an answer that finds it otherwise takes the word back.
            Conflict | Missing | Oversized | Unsupported => false,
            // What happened to the operation: the word stays until another one ends well.
            Busy | Invalid | Limit | Stale | Unavailable | Unconfirmed | Write => true,
        };
        self.said = Some(Said { code, stays });
        self.both |= facts.dirty;
        self.void = true;
        if code == Conflict {
            self.took = 0;
            self.look(now);
        }
    }

    /// The tab says something else now, which is not about its file: no answer takes that back,
    /// and what the tab had protected stays so.
    pub fn unsaid(&mut self) {
        self.said = None;
    }

    /// The answer of a look.
    pub fn seen(&mut self, seen: Seen, facts: Facts, now: Millis) -> Step {
        if facts.uncertain {
            return self.leave();
        }
        if self.void {
            return self.once_more(now);
        }
        if seen != Seen::Missing {
            self.gone = false;
        }
        match seen {
            Seen::Same => {
                self.tries = 0;
                self.settled()
            }
            Seen::Different => self.different(facts, now),
            Seen::Missing => self.missing(facts, now),
            Seen::Unknown => {
                self.unsettled(now);
                Step::Rest
            }
            Seen::NotLocal => self.there(),
            Seen::Asked => {
                self.tries = 0;
                Step::Rest
            }
        }
    }

    /// The answer of a read. The facts are those of the moment it is applied, never those of
    /// the moment the read began.
    pub fn read(&mut self, found: Found, facts: Facts, now: Millis) -> Step {
        if facts.uncertain {
            return self.leave();
        }
        if self.void {
            return self.once_more(now);
        }
        let own = facts.dirty || self.both;
        let step = match found {
            Found::Missing => return self.missing(facts, now),
            Found::Unsettled => {
                self.unsettled(now);
                return self.there();
            }
            Found::Known => self.settled(),
            Found::Draft => self.take(true),
            Found::Other if !own => self.take(false),
            Found::Refused(code) if !own => self.say(code, facts),
            // The tab has changes of its own: whatever is on the disk now, saving would replace
            // something the person did not see.
            Found::Other | Found::Refused(_) => self.say(DocumentError::Conflict, facts),
        };
        (self.tries, self.gone) = (0, false);
        (self.read, self.took) = (Some(now), 0);
        step
    }

    /// The file is another one. A tab that would take its text waits until the last one it took
    /// has had its share of the interface's thread.
    fn different(&mut self, facts: Facts, now: Millis) -> Step {
        let pause = self.took.saturating_mul(SHARE).min(LONGEST);
        let next = self.read.map_or(now, |read| read + pause);
        if facts.dirty || self.both || next <= now {
            return Step::Read;
        }
        self.wait.get_or_insert(Wait::Turn(next));
        Step::Rest
    }

    /// The file is what the document knows. The protection ends with the word that began it: while
    /// the tab still says that an operation failed, it is not over for the person.
    fn settled(&mut self) -> Step {
        let back = self.said.take_if(|said| !said.stays);
        self.both &= back.is_none();
        Step::Settled(back.map(|said| said.code))
    }

    /// The answer may be older than what the person was told: the file is looked at again.
    fn once_more(&mut self, now: Millis) -> Step {
        self.look(now);
        Step::Rest
    }

    fn take(&mut self, quiet: bool) -> Step {
        (self.said, self.both) = (None, false);
        Step::Take { quiet }
    }

    fn say(&mut self, code: DocumentError, facts: Facts) -> Step {
        let said = Said { code, stays: false };
        (self.said, self.both) = (Some(said), self.both || facts.dirty);
        Step::Say(code)
    }

    /// Nothing is at the path. A program that replaces a file may leave a moment without one,
    /// so only the second look in a row says it.
    fn missing(&mut self, facts: Facts, now: Millis) -> Step {
        self.tries = 0;
        if self.gone {
            return self.say(DocumentError::Missing, facts);
        }
        self.gone = true;
        self.wait.get_or_insert(Wait::Until(now + SETTLE));
        Step::Rest
    }

    /// Something is at the path, whatever it holds: the file is not missing. That is all that is
    /// known, so what the tab had protected stays so.
    fn there(&mut self) -> Step {
        let missing = |said: &mut Said| said.code == DocumentError::Missing;
        let missing = self.said.take_if(missing);
        missing.map_or(Step::Rest, |said| Step::Settled(Some(said.code)))
    }

    fn unsettled(&mut self, now: Millis) {
        match AGAIN.get(self.tries) {
            Some(wait) => {
                self.tries += 1;
                self.wait.get_or_insert(Wait::Until(now + wait));
            }
            None => self.tries = 0,
        }
    }

    fn leave(&mut self) -> Step {
        *self = Self::default();
        Step::Rest
    }
}

#[cfg(test)]
mod tests;
