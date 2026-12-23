use super::*;

const CLEAN: Facts = Facts {
    dirty: false,
    uncertain: false,
};
const CHANGED: Facts = Facts {
    dirty: true,
    uncertain: false,
};
const UNCERTAIN: Facts = Facts {
    dirty: true,
    uncertain: true,
};

/// A document that was hinted at 0 and whose look, due at [`SETTLE`], starts.
fn looking() -> Follow {
    let mut follow = Follow::default();
    follow.hint(0);
    assert_eq!(follow.due(), Some(SETTLE));
    follow.begin();
    follow
}

/// A document that said `code` of its file.
fn said(code: DocumentError) -> Follow {
    let mut follow = looking();
    let facts = if code == DocumentError::Conflict {
        CHANGED
    } else {
        CLEAN
    };
    let step = match code {
        DocumentError::Missing => {
            follow.seen(Seen::Missing, facts, SETTLE);
            follow.begin();
            follow.seen(Seen::Missing, facts, SETTLE * 2)
        }
        DocumentError::Conflict => follow.read(Found::Other, facts, SETTLE),
        code => follow.read(Found::Refused(code), facts, SETTLE),
    };
    assert_eq!(step, Step::Say(code));
    follow.begin();
    follow
}

/// Nothing is waited for without a hint, and nothing after one answer.
#[test]
fn a_document_without_a_hint_waits_for_nothing() {
    let mut follow = Follow::default();
    assert_eq!(follow.due(), None);
    follow.hint(10);
    follow.begin();
    assert_eq!(follow.seen(Seen::Same, CLEAN, 200), Step::Settled(None));
    assert_eq!(follow, Follow::default(), "nothing is left of it");
}

/// When a file is looked at, for hints that came at these times.
#[test]
fn a_look_waits_for_quiet_and_not_for_ever() {
    for (hints, due, what) in [
        (vec![0], 150, "one hint"),
        (vec![0, 100], 250, "the quiet starts again with each hint"),
        (vec![0, 100, 200, 300, 400], 550, "and again"),
        (
            (0..=8).map(|n| n * 100).collect(),
            950,
            "until the longest wait",
        ),
        (
            (0..=30).map(|n| n * 100).collect(),
            1_000,
            "which nothing passes",
        ),
    ] {
        let mut follow = Follow::default();
        for hint in hints {
            follow.hint(hint);
        }
        assert_eq!(follow.due(), Some(due), "{what}");
    }
}

/// A look asked for (the window is active again) does not wait, but never cuts short the quiet
/// that a hint waits for.
#[test]
fn a_look_asked_for_comes_at_once_unless_a_hint_waits() {
    let mut follow = Follow::default();
    follow.look(40);
    assert_eq!(follow.due(), Some(40));
    follow.hint(50);
    assert_eq!(follow.due(), Some(200), "the hint has its quiet");
    follow.look(60);
    assert_eq!(follow.due(), Some(200));
}

/// Every answer of a look, for every tab: only a different file is read, and what was said of
/// the file goes when it is as the document knows it.
#[test]
fn a_look_reads_only_a_different_file() {
    use DocumentError::{Conflict, Missing, Unsupported};
    for facts in [CLEAN, CHANGED] {
        for (seen, before, step) in [
            (Seen::Same, None, Step::Settled(None)),
            (Seen::Same, Some(Conflict), Step::Settled(Some(Conflict))),
            (Seen::Same, Some(Missing), Step::Settled(Some(Missing))),
            (Seen::Different, None, Step::Read),
            (Seen::Different, Some(Conflict), Step::Read),
            (Seen::Missing, None, Step::Rest),
            (Seen::Missing, Some(Missing), Step::Say(Missing)),
            (Seen::Unknown, None, Step::Rest),
            (Seen::Unknown, Some(Conflict), Step::Rest),
            (Seen::NotLocal, None, Step::Rest),
            (Seen::NotLocal, Some(Unsupported), Step::Rest),
            (Seen::NotLocal, Some(Missing), Step::Settled(Some(Missing))),
        ] {
            let mut follow = before.map_or_else(looking, said);
            let answer = follow.seen(seen, facts, 1_000);
            assert_eq!(answer, step, "{seen:?} after {before:?}, {facts:?}");
        }
    }
}

/// Every answer of a read, for a clean tab and for one with changes. No answer takes the disk's
/// text into a tab with changes but the one that is its draft already.
#[test]
fn a_read_never_replaces_what_is_in_the_tab_alone() {
    use DocumentError::{Conflict, Oversized, Unsupported};
    let (loud, quiet) = (Step::Take { quiet: false }, Step::Take { quiet: true });
    for (found, clean, changed) in [
        (Found::Known, Step::Settled(None), Step::Settled(None)),
        (Found::Draft, quiet, quiet),
        (Found::Other, loud, Step::Say(Conflict)),
        (
            Found::Refused(Unsupported),
            Step::Say(Unsupported),
            Step::Say(Conflict),
        ),
        (
            Found::Refused(Oversized),
            Step::Say(Oversized),
            Step::Say(Conflict),
        ),
        (
            Found::Refused(Conflict),
            Step::Say(Conflict),
            Step::Say(Conflict),
        ),
        (Found::Missing, Step::Rest, Step::Rest),
        (Found::Unsettled, Step::Rest, Step::Rest),
    ] {
        assert_eq!(looking().read(found, CLEAN, 200), clean, "{found:?}, clean");
        assert_eq!(
            looking().read(found, CHANGED, 200),
            changed,
            "{found:?}, changed"
        );
    }
    // What had been said goes with the same bytes, and with a text that is taken.
    let mut marked = said(Conflict);
    let step = marked.read(Found::Known, CHANGED, 900);
    assert_eq!(step, Step::Settled(Some(Conflict)));
    let mut marked = said(Conflict);
    assert_eq!(marked.read(Found::Draft, CHANGED, 900), quiet);
    assert_eq!(marked.seen(Seen::Same, CLEAN, 1_000), Step::Settled(None));
}

/// What a read text is to the tab: its bytes against those the document knows, then its text
/// against the draft (the bytes also hold a mark that no tab shows).
#[test]
fn a_text_that_was_read_is_the_known_one_the_draft_or_another() {
    let marked = "\u{feff}b".as_bytes();
    for (bytes, text, found) in [
        (b"a".as_slice(), "a", Found::Known),
        (b"b", "b", Found::Draft),
        (marked, "b", Found::Draft),
        (b"c", "c", Found::Other),
        (b"", "", Found::Other),
    ] {
        assert_eq!(Found::text((bytes, text), b"a", "b"), found, "{text:?}");
    }
    // A tab without changes: the known bytes come first.
    assert_eq!(Found::text((b"a", "a"), b"a", "a"), Found::Known);
}

/// Once a tab and its file both changed, the tab is not replaced when the person takes their
/// changes back, nor after the file was away for a while or was no text: they may still want
/// them. Only the text the tab holds, the bytes it knows, and an operation of its own end that.
#[test]
fn a_tab_whose_file_changed_too_is_never_replaced_by_itself() {
    use DocumentError::{Conflict, Missing, Unsupported};
    let asked = || said(Conflict);
    assert_eq!(asked().read(Found::Other, CLEAN, 900), Step::Say(Conflict));
    let mut away = asked();
    away.seen(Seen::Missing, CLEAN, 900);
    away.begin();
    assert_eq!(away.seen(Seen::Missing, CLEAN, 1_050), Step::Say(Missing));
    assert_eq!(away.read(Found::Other, CLEAN, 2_000), Step::Say(Conflict));
    let mut refused = asked();
    let step = refused.read(Found::Refused(Unsupported), CLEAN, 900);
    assert_eq!(step, Step::Say(Conflict));
    assert_eq!(
        refused.read(Found::Other, CLEAN, 2_000),
        Step::Say(Conflict)
    );
    let mut first = looking();
    first.read(Found::Refused(Unsupported), CHANGED, 200);
    assert_eq!(first.read(Found::Other, CLEAN, 900), Step::Say(Conflict));
    // The same when the file was deleted.
    let mut gone = looking();
    gone.seen(Seen::Missing, CHANGED, 150);
    gone.begin();
    assert_eq!(gone.seen(Seen::Missing, CHANGED, 300), Step::Say(Missing));
    assert_eq!(gone.read(Found::Other, CLEAN, 900), Step::Say(Conflict));
    // What ends it: the next text is taken like any other.
    let mut ended = [asked(), asked(), asked(), asked()];
    ended[0].seen(Seen::Same, CLEAN, 900);
    ended[1].read(Found::Known, CLEAN, 900);
    ended[2].read(Found::Draft, CLEAN, 900);
    ended[3].renewed();
    for (nth, mut follow) in ended.into_iter().enumerate() {
        let step = follow.read(Found::Other, CLEAN, 2_000);
        assert_eq!(step, Step::Take { quiet: false }, "end {nth}");
    }
}

/// An operation of the person's on the file was refused, for any reason there is: the changes the
/// tab had then are not replaced after they are taken back. What the file was then is said until
/// an answer finds it otherwise, which also ends the protection; what happened to the operation
/// stays said, and the changes stay protected with it.
#[test]
fn every_refusal_protects_the_changes_the_tab_had() {
    use DocumentError::{Conflict, Missing, Oversized, Unsupported};
    for code in DocumentError::ALL {
        let refused = |facts| {
            let mut follow = Follow::default();
            follow.refused(code, facts);
            follow.begin();
            follow
        };
        let mut follow = refused(CHANGED);
        assert_eq!(follow.said(), Some(code));
        let step = follow.read(Found::Other, CLEAN, 900);
        assert_eq!(step, Step::Say(Conflict), "{code:?}");
        let of_file = [Conflict, Missing, Oversized, Unsupported].contains(&code);
        let back = Step::Settled(of_file.then_some(code));
        let take = Step::Take { quiet: false };
        let next = if of_file { take } else { Step::Say(Conflict) };
        let (mut seen, mut read) = (refused(CHANGED), refused(CHANGED));
        assert_eq!(seen.seen(Seen::Same, CHANGED, 900), back, "{code:?}");
        assert_eq!(read.read(Found::Known, CHANGED, 900), back, "{code:?}");
        for mut follow in [seen, read] {
            let step = follow.read(Found::Other, CLEAN, 2_000);
            assert_eq!(step, next, "{code:?}");
        }
        // A tab without changes has nothing to protect.
        let step = refused(CLEAN).read(Found::Other, CLEAN, 900);
        assert_eq!(step, take, "{code:?}");
    }
}

/// What the tab says next does not end what it had protected: another refusal without changes, a
/// word about something else, and a file that is there again, but not on this computer, or held by
/// another program.
#[test]
fn what_a_tab_says_next_does_not_end_its_protection() {
    use DocumentError::{Conflict, Missing};
    let mut twice = said(Conflict);
    twice.refused(Conflict, CLEAN);
    twice.begin();
    let mut other = said(Conflict);
    other.unsaid();
    assert_eq!(other.said(), None);
    // No answer takes the other word back, and it is still true.
    assert_eq!(other.seen(Seen::Same, CHANGED, 900), Step::Settled(None));
    let mut elsewhere = looking();
    elsewhere.seen(Seen::Missing, CHANGED, 150);
    elsewhere.begin();
    let step = elsewhere.seen(Seen::Missing, CHANGED, 300);
    assert_eq!(step, Step::Say(Missing));
    elsewhere.begin();
    let step = elsewhere.seen(Seen::NotLocal, CLEAN, 900);
    assert_eq!(step, Step::Settled(Some(Missing)));
    let mut held = said(Missing);
    held.refused(Missing, CHANGED);
    held.begin();
    let step = held.read(Found::Unsettled, CLEAN, 900);
    assert_eq!(step, Step::Settled(Some(Missing)), "it is there");
    for (what, mut follow) in [
        ("held", held),
        ("twice", twice),
        ("other", other),
        ("elsewhere", elsewhere),
    ] {
        let step = follow.read(Found::Other, CLEAN, 2_000);
        assert_eq!(step, Step::Say(Conflict), "{what}");
    }
}

/// An operation was refused while the file was looked at or read: the answer may be older than
/// the refusal. Whatever it is, it changes nothing, and the file is looked at again.
#[test]
fn an_answer_older_than_a_refusal_is_not_believed() {
    let conflict = DocumentError::Conflict;
    let refused = || {
        let mut follow = looking();
        follow.refused(conflict, CHANGED);
        follow
    };
    let asked_again = |mut follow: Follow, what: &str| {
        assert_eq!(follow.due(), Some(200), "{what}");
        follow.begin();
        assert_eq!(follow.seen(Seen::Different, CLEAN, 200), Step::Read);
        let step = follow.read(Found::Other, CLEAN, 210);
        assert_eq!(step, Step::Say(conflict), "{what}");
    };
    for seen in [Seen::Same, Seen::Different, Seen::Missing, Seen::Unknown] {
        let mut follow = refused();
        assert_eq!(follow.seen(seen, CLEAN, 200), Step::Rest, "{seen:?}");
        asked_again(follow, "a look");
    }
    for found in [Found::Known, Found::Draft, Found::Other, Found::Missing] {
        let mut follow = refused();
        assert_eq!(follow.read(found, CLEAN, 200), Step::Rest, "{found:?}");
        asked_again(follow, "a read");
    }
}

/// A text, by its number: each one that is typed, or written by another program, is a new one.
type Text = u32;

/// The texts themselves, one letter each.
const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";

/// What happens to a tab and its file.
#[derive(Clone, Copy, Debug)]
enum Act {
    /// The person types, takes the last change back, makes it again, saves.
    Type,
    Undo,
    Redo,
    Save,
    /// A save fails for a reason that is not what the file is.
    Fail,
    /// An operation on another path is refused, and the tab says that.
    Elsewhere,
    /// Another program writes a new text, the one the tab knows, the one in the tab, or
    /// deletes the file.
    Write,
    Restore,
    Match,
    Delete,
    /// The file is looked at, and the answer is still to come.
    Begin,
    /// That answer comes, and the file is looked at until nothing more is waited for.
    Look,
}

const ACTS: [Act; 12] = [
    Act::Type,
    Act::Undo,
    Act::Redo,
    Act::Save,
    Act::Fail,
    Act::Elsewhere,
    Act::Write,
    Act::Restore,
    Act::Match,
    Act::Delete,
    Act::Begin,
    Act::Look,
];

/// A tab and its file, held for the rules as the host holds them.
#[derive(Clone, Default)]
struct Model {
    follow: Follow,
    now: Millis,
    /// The number of the last new text; the first text, 0, is in the tab and on the disk.
    last: Text,
    known: Text,
    disk: Option<Text>,
    /// The texts that undo and redo reach, and which of them is in the tab.
    history: Vec<Text>,
    at: usize,
    /// What a look in flight found on the disk, and which operation of the tab's own was the
    /// last one then.
    flight: Option<(Option<Text>, usize)>,
    /// How many operations of the tab's own confirmed another text.
    revision: usize,
    /// The tab had changes when it said something of its file, and has not taken it back.
    told: bool,
    /// An operation was refused since the last look began.
    since: bool,
    /// The disk's text took the place of changes, or of a tab that was `told`.
    lost: bool,
}

impl Model {
    fn new() -> Self {
        Model {
            disk: Some(0),
            history: vec![0],
            ..Model::default()
        }
    }

    fn draft(&self) -> Text {
        self.history[self.at]
    }

    fn another(&mut self) -> Text {
        self.last += 1;
        self.last
    }

    /// Does `act`, if there is something for it to do.
    fn does(&mut self, act: Act) -> bool {
        let draft = self.draft();
        let changed = draft != self.known;
        let possible = match act {
            Act::Undo => self.at > 0,
            Act::Redo => self.at + 1 < self.history.len(),
            Act::Begin => self.flight.is_none(),
            Act::Restore => self.disk != Some(self.known),
            Act::Match => changed && self.disk != Some(draft),
            Act::Delete => self.disk.is_some(),
            Act::Type | Act::Save | Act::Fail | Act::Elsewhere | Act::Write | Act::Look => true,
        };
        if !possible {
            return false;
        }
        match act {
            Act::Type => {
                let text = self.another();
                self.at += 1;
                self.history.truncate(self.at);
                self.history.push(text);
            }
            Act::Undo => self.at -= 1,
            Act::Redo => self.at += 1,
            Act::Save if self.disk == Some(self.known) => {
                self.follow.renewed();
                self.revision += 1;
                (self.known, self.disk, self.told) = (draft, Some(draft), false);
            }
            Act::Save => self.refuses(DocumentError::Conflict),
            Act::Fail => self.refuses(DocumentError::Write),
            Act::Elsewhere => self.follow.unsaid(),
            Act::Write => self.disk = Some(self.another()),
            Act::Restore => self.disk = Some(self.known),
            Act::Match => self.disk = Some(draft),
            Act::Delete => self.disk = None,
            Act::Begin => self.begins(),
            Act::Look => self.looks(),
        }
        true
    }

    fn facts(&self) -> Facts {
        if self.draft() == self.known {
            CLEAN
        } else {
            CHANGED
        }
    }

    fn refuses(&mut self, code: DocumentError) {
        let facts = self.facts();
        self.follow.refused(code, facts);
        (self.told, self.since) = (self.told || facts.dirty, true);
    }

    fn begins(&mut self) {
        self.follow.begin();
        self.flight = Some((self.disk, self.revision));
        self.since = false;
    }

    fn looks(&mut self) {
        self.answers();
        self.follow.look(self.now);
        while let Some(due) = self.follow.due() {
            self.now = due;
            self.begins();
            self.answers();
        }
    }

    /// The answer of the look in flight, if there is one, comes now.
    fn answers(&mut self) {
        if let Some((disk, revision)) = self.flight.take()
            && revision == self.revision
        {
            let due = self.now;
            let facts = self.facts();
            let seen = match disk {
                None => Seen::Missing,
                Some(text) if text == self.known => Seen::Same,
                Some(_) => Seen::Different,
            };
            let mut step = self.follow.seen(seen, facts, due);
            if step == Step::Read {
                let text = |text: Text| &LETTERS[text as usize..][..1];
                let read = text(disk.unwrap_or_default());
                let (known, draft) = (text(self.known), text(self.draft()));
                let found = Found::text((read.as_bytes(), read), known.as_bytes(), draft);
                step = self.follow.read(found, facts, due);
            }
            match (step, disk) {
                // Only an answer that began after the last refusal takes back what was said.
                (Step::Settled(Some(_)), _) => self.told &= self.since,
                (Step::Say(_), _) => self.told |= facts.dirty,
                (Step::Take { quiet }, Some(text)) => {
                    if !quiet {
                        self.lost |= self.told || facts.dirty;
                        (self.history, self.at) = (vec![text], 0);
                    }
                    (self.known, self.told) = (text, false);
                    self.revision += 1;
                }
                _ => {}
            }
        }
    }
}

/// Goes on from `model`, which `order` led to, with every order of up to `left` more acts.
fn every_order(model: &Model, order: &mut Vec<Act>, left: usize) {
    for act in ACTS {
        let mut next = model.clone();
        if !next.does(act) {
            continue;
        }
        order.push(act);
        assert!(!next.lost, "a text is lost: {order:?}");
        if left > 1 {
            every_order(&next, order, left - 1);
        }
        order.pop();
    }
}

/// In every order of six acts, a text from the disk never takes the place of the person's
/// changes, nor of a tab that had some when it said something of its file.
#[test]
fn no_order_of_acts_loses_a_text() {
    // A tab whose changes were taken back, perhaps only to compare, when its file changes
    // again: they are still one redo away.
    let mut model = Model::new();
    for act in [
        Act::Type,
        Act::Write,
        Act::Look,
        Act::Undo,
        Act::Write,
        Act::Look,
    ] {
        assert!(model.does(act), "{act:?}");
    }
    assert!(!model.lost);
    assert!(model.does(Act::Redo));
    assert_eq!(model.draft(), 1, "what was typed");
    every_order(&Model::new(), &mut Vec::new(), 6);
}

/// Nothing at the path is said after the second look in a row, one quiet later; a file that
/// came back between the two never was missing.
#[test]
fn a_file_is_missing_when_two_looks_in_a_row_miss_it() {
    let missing = Step::Say(DocumentError::Missing);
    let mut follow = looking();
    assert_eq!(follow.seen(Seen::Missing, CLEAN, 150), Step::Rest);
    assert_eq!(follow.due(), Some(300));
    follow.begin();
    assert_eq!(follow.seen(Seen::Missing, CLEAN, 300), missing);
    assert_eq!(follow.due(), None, "nothing more is waited for");
    // The same when the look still saw the file and the read did not.
    let mut follow = looking();
    assert_eq!(follow.seen(Seen::Different, CLEAN, 150), Step::Read);
    assert_eq!(follow.read(Found::Missing, CLEAN, 160), Step::Rest);
    follow.begin();
    assert_eq!(follow.seen(Seen::Missing, CLEAN, 310), missing);
    // Back between the two, whatever it is now.
    for back in [Seen::Same, Seen::Different, Seen::Unknown, Seen::NotLocal] {
        let mut follow = looking();
        follow.seen(Seen::Missing, CLEAN, 150);
        follow.begin();
        assert_ne!(follow.seen(back, CLEAN, 300), missing, "{back:?}");
        follow.begin();
        assert_eq!(follow.seen(Seen::Missing, CLEAN, 450), Step::Rest);
    }
}

/// A read that does not settle is tried three more times, later each time, then waits for a
/// hint. A hint gives it its tries again, also between two of them.
#[test]
fn an_unsettled_read_is_tried_again_and_then_rests() {
    let mut follow = looking();
    let mut now = SETTLE;
    for wait in AGAIN {
        assert_eq!(follow.seen(Seen::Different, CLEAN, now), Step::Read);
        assert_eq!(follow.read(Found::Unsettled, CLEAN, now), Step::Rest);
        assert_eq!(follow.due(), Some(now + wait));
        now += wait;
        follow.begin();
    }
    assert_eq!(follow.read(Found::Unsettled, CLEAN, now), Step::Rest);
    assert_eq!(follow.due(), None, "it rests");
    // Without a hint, as when the window becomes active: it rested, so it starts again.
    follow.look(now);
    follow.begin();
    assert_eq!(follow.seen(Seen::Unknown, CLEAN, now), Step::Rest);
    assert_eq!(follow.due(), Some(now + AGAIN[0]));
    follow.begin();
    assert_eq!(follow.seen(Seen::Unknown, CLEAN, now), Step::Rest);
    assert_eq!(follow.due(), Some(now + AGAIN[1]));
    follow.hint(now);
    follow.begin();
    assert_eq!(follow.seen(Seen::Unknown, CLEAN, now + SETTLE), Step::Rest);
    assert_eq!(follow.due(), Some(now + SETTLE + AGAIN[0]));
}

/// A hint that comes while the file is looked at or read is not lost with the answer. After a
/// read that settled, whatever it found, the next look also keeps its distance.
#[test]
fn a_hint_during_a_look_asks_for_another() {
    for (found, due) in [
        (Found::Known, 160 + APART),
        (Found::Other, 160 + APART),
        (Found::Unsettled, 155 + SETTLE),
        (Found::Missing, 155 + SETTLE),
    ] {
        let mut follow = looking();
        follow.hint(155);
        follow.read(found, CLEAN, 160);
        assert_eq!(follow.due(), Some(due), "{found:?}");
    }
}

/// A file written every 50 or 200 ms for ten seconds, whose text differs at each look: it is read
/// at most twice a second, whether the tab takes the text or only says that the file changed,
/// and the last text arrives.
#[test]
fn a_file_written_all_the_time_is_read_at_most_twice_a_second() {
    let (take, say) = (
        Step::Take { quiet: false },
        Step::Say(DocumentError::Conflict),
    );
    for (every, facts, step, reads) in [
        (50, CLEAN, take, 10),
        (50, CHANGED, say, 10),
        (200, CLEAN, take, 17),
        (200, CHANGED, say, 17),
    ] {
        let mut follow = Follow::default();
        let (mut read, mut shown) = (Vec::new(), 0);
        let mut written = 0;
        for now in 0..12_000 {
            if now < 10_000 && now % every == 0 {
                written = now;
                follow.hint(now);
            }
            if follow.due() == Some(now) {
                follow.begin();
                if shown != written {
                    assert_eq!(follow.seen(Seen::Different, facts, now), Step::Read);
                    assert_eq!(follow.read(Found::Other, facts, now), step);
                    read.push(now);
                    shown = written;
                }
            }
        }
        assert_eq!(shown, written, "the last text, written every {every} ms");
        assert!(read.windows(2).all(|pair| pair[1] - pair[0] >= APART));
        assert_eq!(read.len(), reads, "every {every} ms, {facts:?}");
        assert_eq!(follow.due(), None);
    }
}

/// Whatever is found, a document whose last outcome is uncertain is left as it is, and nothing
/// more is waited for.
#[test]
fn an_uncertain_document_gets_no_answer() {
    for seen in [Seen::Same, Seen::Different, Seen::Missing, Seen::Unknown] {
        let mut follow = looking();
        assert_eq!(follow.seen(seen, UNCERTAIN, 150), Step::Rest, "{seen:?}");
        assert_eq!(follow.due(), None);
    }
    for found in [Found::Known, Found::Draft, Found::Other, Found::Missing] {
        let mut follow = looking();
        assert_eq!(follow.read(found, UNCERTAIN, 150), Step::Rest, "{found:?}");
        assert_eq!(follow.due(), None);
    }
}

/// An operation of the document's own (a save, a rename) makes earlier answers void, and keeps
/// the hint that waits.
#[test]
fn an_operation_of_its_own_keeps_only_the_hint() {
    let mut follow = said(DocumentError::Conflict);
    follow.hint(1_000);
    follow.renewed();
    assert_eq!(follow.due(), Some(1_150));
    follow.begin();
    assert_eq!(follow.seen(Seen::Same, CLEAN, 1_150), Step::Settled(None));
    let mut follow = looking();
    follow.seen(Seen::Missing, CLEAN, 150);
    follow.renewed();
    follow.begin();
    let step = follow.seen(Seen::Missing, CLEAN, 300);
    assert_eq!(step, Step::Rest, "the first look at the new file");
}
