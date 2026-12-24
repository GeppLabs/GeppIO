//! What the session has to say aloud: each of its two messages, the panel's and the last write's,
//! is news once from the moment it is set, whoever shows it meanwhile, with whether it says why
//! something was not done.

use std::sync::Arc;

use geppio_core::explorer::session::{ExplorerBridge, ExplorerSession};
use geppio_core::explorer::store::DirectoryStore;
use geppio_core::explorer::write::{self, Receipt};
use geppio_core::explorer::{ExplorerError, ExplorerNode, Listed, Mutation, News, NodeId};
use geppio_i18n::{Msg, Text};

use super::fake::{Bridge, FakeFs, units};
use super::held::PROJECT;

/// The host's side, whose writes answer with what the test put there.
struct Scripted {
    bridge: Bridge,
    receipt: Option<Receipt>,
}

impl ExplorerBridge for Scripted {
    fn select(&mut self) -> Result<Option<ExplorerNode>, ExplorerError> {
        self.bridge.select()
    }
    fn list(&mut self, root: NodeId, id: NodeId) -> Result<Arc<Listed>, ExplorerError> {
        self.bridge.list(root, id)
    }
    fn release(&mut self, root: NodeId) -> Result<(), ExplorerError> {
        self.bridge.release(root)
    }
    fn mutate(&mut self, _: Mutation, _: NodeId, _: NodeId, _: &str) -> Receipt {
        self.receipt.take().expect("a write that the test expects")
    }
}

/// The project open in a new session, with nothing left to say, and its root.
fn open() -> (ExplorerSession, Scripted, NodeId) {
    let mut fs = FakeFs::new();
    for (path, kind) in PROJECT {
        fs.create(units(path), kind, 1);
    }
    let bridge = Bridge {
        store: DirectoryStore::new(),
        fs,
        pick: Some(r"C:\p".to_owned()),
    };
    let mut host = Scripted {
        bridge,
        receipt: None,
    };
    let mut session = ExplorerSession::new();
    session.select(&mut host);
    assert_eq!(session.news(), [None, None], "an open project says nothing");
    let root = session.root().expect("a root").id;
    (session, host, root)
}

fn said(text: impl Into<Text>, refused: bool) -> Option<News> {
    let text = text.into();
    Some(News { text, refused })
}

/// Given once, and again when the same words are set again; what another message replaced before
/// anybody asked is not said any more.
#[test]
fn a_message_is_news_each_time_it_is_set_and_only_once() {
    let mut session = ExplorerSession::new();
    let refusal = ExplorerError::Unavailable;
    for _ in 0..2 {
        session.set_error(Some(refusal.text()));
        assert_eq!(session.news(), [said(refusal.text(), true), None]);
        assert_eq!(session.news(), [None, None]);
        assert_eq!(session.error(), Some(&refusal.text()), "it still shows");
    }
    session.set_error(Some(refusal.text()));
    session.set_error(None);
    assert_eq!(session.news(), [None, None]);
}

/// Who stopped a listing was not refused it.
#[test]
fn a_stopped_listing_is_no_refusal() {
    let mut session = ExplorerSession::new();
    let stopped = ExplorerError::Canceled.text();
    session.set_error(Some(stopped.clone()));
    assert_eq!(session.news(), [said(stopped, false), None]);
}

/// Only a write that was not made is a refusal: one that may have been made, and one whose folder
/// did not list again, are results.
#[test]
fn a_write_says_what_became_of_it() {
    let (mut session, mut host, root) = open();
    let mut write = |session: &mut ExplorerSession, name: &str, receipt: Option<Receipt>| {
        host.receipt = receipt;
        session.mutate(Mutation::CreateDirectory, root, None, name, &mut host);
        assert!(host.receipt.is_none(), "{name}: the write was asked for");
        session.news()
    };
    let refused = write(&mut session, "a/b", None);
    assert_eq!(refused, [None, said(write::CHECK_NAME, true)]);
    let receipt = Receipt::refused(write::INVALID);
    let refused = write(&mut session, "new", Some(receipt));
    assert_eq!(refused, [None, said(write::INVALID, true)]);
    let unconfirmed = write(&mut session, "new", Some(Receipt::unconfirmed()));
    assert_eq!(unconfirmed, [None, said(write::UNCONFIRMED, false)]);
    let made = Receipt::confirmed(Mutation::CreateDirectory, None);
    let message = made.message.clone();
    let confirmed = write(&mut session, "new", Some(made));
    assert_eq!(confirmed, [None, said(message, false)]);
}

/// What was made and did not open: one message with both, and no refusal.
#[test]
fn what_was_made_and_did_not_open_is_one_message() {
    let (mut session, mut host, root) = open();
    let made = Receipt::confirmed(Mutation::CreateDirectory, None);
    let message = made.message.clone();
    host.receipt = Some(made);
    session.mutate(Mutation::CreateDirectory, root, None, "new", &mut host);
    let reason = Text::from(Msg::DocumentsErrorStale);
    session.open_failed(Some(reason.clone()));
    let both = Text::new(write::NOT_OPENED_BECAUSE)
        .arg(message)
        .arg(reason);
    assert_eq!(session.news(), [None, said(both, false)]);
}
