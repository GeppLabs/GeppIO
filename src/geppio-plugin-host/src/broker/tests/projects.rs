//! What a plugin asks about the projects and is told of them (`broker/projects.rs`): its own view,
//! and nothing of any other.

use std::collections::BTreeMap;

use geppio_plugin_api::protocol::{DenyReason, Event, ReplyError};
use geppio_plugin_api::{Budget, Capability, PluginRef, ProjectKey, Publisher, limits};
use serde_json::json;

use super::lab::{Lab, at};
use super::*;
use crate::Due;
use crate::activity::{About, Verdict};
use crate::authority::tests::Lcg;
use crate::broker::{EndCause, Handling, IDLE_MS};
use crate::grant::Subject;
use crate::identity::Installation;
use crate::projects::{SeenProject, Views};

/// The two plugins that read projects.
const AGENTS: &str = "acme.agents";
const BOARD: &str = "acme.board";
const READS: Capability = Capability::ProjectsRead;

/// A project as one plugin sees it: the key of the byte `n`.
fn seen(n: u8, name: &str, trusted: bool) -> SeenProject {
    SeenProject {
        key: ProjectKey::from_bytes([n; 16]),
        name: name.to_owned(),
        trusted,
    }
}

/// `projects.get` of the key of the byte `n`.
fn get(n: u8) -> MethodCall {
    MethodCall::ProjectsGet {
        project: ProjectKey::from_bytes([n; 16]),
    }
}

/// What the person gives a plugin that is to read projects.
fn permission(lifetime: Lifetime) -> Give {
    Give::Capability {
        capability: READS,
        scope: None,
        lifetime,
    }
}

/// The manifest of the plugin `id`, which reads projects for this.
fn reads(id: &str, purpose: &str) -> Manifest {
    interface(id, json!([declaration("projects.read", purpose)]))
}

/// A broker with the two plugins, both allowed to read projects, over a place of views that the
/// test changes as the application does.
struct Shelf {
    broker: Broker<MemoryDisk>,
    place: ProjectViews,
    agents: Installation,
    board: Installation,
}

impl Shelf {
    fn new() -> Shelf {
        Shelf::given(Lifetime::UntilRevoked, Policy::open())
    }

    /// The permission given for so long, under `policy` from then on.
    fn given(lifetime: Lifetime, policy: Policy) -> Shelf {
        let place = ProjectViews::default();
        let mut broker = Broker::new(Setup {
            projects: place.clone(),
            ..setup(Policy::open())
        });
        let (agents, board) = (installation(AGENTS, 1), installation(BOARD, 2));
        for one in [&agents, &board] {
            let manifest = reads(one.plugin().id.as_str(), "Lists your projects.");
            broker
                .install(one.clone(), manifest, Vec::new(), now())
                .unwrap();
            broker.give(one.id(), permission(lifetime), now()).unwrap();
        }
        broker.set_policy(policy, now());
        Shelf {
            broker,
            place,
            agents,
            board,
        }
    }

    /// The application puts these views in their place: what `acme.agents` sees and what
    /// `acme.board` does.
    fn share(&self, agents: Vec<SeenProject>, board: Vec<SeenProject>) {
        let mut views = Views::default();
        views.give(self.agents.clone(), agents);
        views.give(self.board.clone(), board);
        self.place.set(views);
    }

    /// What `guest` gets for `call`, as the host writes it, the number of the request aside.
    fn answer(&mut self, guest: &mut Guest, call: MethodCall) -> String {
        let id = guest.request(&mut self.broker, call);
        let frame = self.broker.next_frame(guest.id, now()).unwrap();
        let text = String::from_utf8(frame).unwrap();
        assert_eq!(self.broker.next_frame(guest.id, now()), None, "one answer");
        let number = format!("\"id\":{}", id.get());
        assert!(text.contains(&number), "{text}");
        text.replacen(&number, "\"id\":0", 1)
    }

    /// The host's tick, then how many times `guest` is told that its projects changed; nothing
    /// else waits for it.
    fn told(&mut self, guest: &Guest) -> usize {
        self.broker.tick(now());
        let frames = guest.frames(&mut self.broker);
        let changed = |frame: &ToGuest| matches!(frame, ToGuest::Event(Event::Projects));
        assert!(frames.iter().all(changed), "{frames:?}");
        frames.len()
    }

    /// `installation` is installed, may read projects and runs.
    fn installed_anew(&mut self, installation: &Installation) -> Guest {
        let manifest = reads(installation.plugin().id.as_str(), "Lists your projects.");
        self.broker
            .install(installation.clone(), manifest, Vec::new(), now())
            .unwrap();
        let give = permission(Lifetime::UntilRevoked);
        self.broker.give(installation.id(), give, now()).unwrap();
        Guest::start(&mut self.broker, installation.id())
    }

    /// The last decision about a request of `installation`.
    fn decided(&self, installation: &Installation) -> (About, Verdict) {
        let activity = self.broker.grants().activity(installation.id()).unwrap();
        let last = activity.decisions().last().unwrap();
        (last.about.clone(), last.verdict)
    }
}

/// An answer of the host with this result.
fn result(value: &str) -> String {
    format!(r#"{{"type":"reply","id":0,"result":{value}}}"#)
}

/// The refusal of a project, whatever the project.
const NOT_THERE: &str = r#"{"type":"reply","id":0,"error":{"code":"denied","reason":"project"}}"#;

/// The answer while the application has no list.
const NO_LIST: &str = r#"{"type":"reply","id":0,"error":{"code":"unavailable"}}"#;

const KEY_1: &str = "01010101010101010101010101010101";
const KEY_2: &str = "02020202020202020202020202020202";

/// The whole of what a plugin gets, byte by byte: three things of each project of its own view, in
/// the view's order. Nothing says that there are others, nor whose.
#[test]
fn lists_only_shared_projects() {
    let mut shelf = Shelf::new();
    let mut agents = Guest::start(&mut shelf.broker, shelf.agents.id());
    let mut board = Guest::start(&mut shelf.broker, shelf.board.id());
    let list = MethodCall::ProjectsList;
    let (site, notes) = (seen(2, "Site", false), seen(1, "Notes", true));
    shelf.share(vec![site, notes], vec![seen(9, "Secret", true)]);
    assert_eq!(shelf.told(&agents), 1);
    let site = format!(r#"{{"key":"{KEY_2}","name":"Site","trusted":false}}"#);
    let notes = format!(r#"{{"key":"{KEY_1}","name":"Notes","trusted":true}}"#);
    let listed = shelf.answer(&mut agents, list.clone());
    assert_eq!(listed, result(&format!("[{site},{notes}]")));
    assert_eq!(shelf.answer(&mut agents, get(1)), result(&notes));
    assert_eq!(shelf.answer(&mut agents, get(2)), result(&site));
    let about = About::Capability(READS);
    assert_eq!(
        shelf.decided(&shelf.agents),
        (about, Verdict::Allowed),
        "recorded with no name of a project"
    );

    assert_eq!(shelf.told(&board), 1);
    let theirs = shelf.answer(&mut board, list);
    assert!(theirs.contains("Secret") && !theirs.contains("Notes"));
    // Nor in what the broker prints of the views and of its instances, whose answers waited there.
    let broker = &shelf.broker;
    let printed = format!(
        "{:?} {:?} {:?}",
        broker.projects, broker.seen, broker.instances
    );
    let named = ["Secret", "Notes"].map(|name| printed.contains(name));
    assert_eq!(named, [false, false]);
}

/// The list was not read yet, or cannot be: that is said, or a plugin would take it for an empty
/// one and throw away what it keeps. It is said to nobody who may not read projects, and takes
/// nothing of a permission for once.
#[test]
fn without_a_list_who_may_read_projects_is_told_that() {
    let mut shelf = Shelf::given(Lifetime::Once, Policy::open());
    let mut agents = Guest::start(&mut shelf.broker, shelf.agents.id());
    let mut board = Guest::start(&mut shelf.broker, shelf.board.id());
    let subject = Subject::Capability(READS);
    let refused = NOT_THERE.replace("project", "noGrant");
    shelf
        .broker
        .revoke(shelf.board.id(), &subject, now())
        .unwrap();
    for call in [MethodCall::ProjectsList, get(1)] {
        assert_eq!(shelf.answer(&mut agents, call.clone()), NO_LIST);
        let decided = shelf.decided(&shelf.agents);
        assert_eq!(decided, (About::Capability(READS), Verdict::Unavailable));
        assert_eq!(shelf.answer(&mut board, call), refused);
    }
    // A list in which nothing is shared with it is another thing, which it hears of.
    shelf.share(Vec::new(), Vec::new());
    assert_eq!((shelf.told(&agents), shelf.told(&board)), (1, 0));
    assert_eq!(
        shelf.answer(&mut agents, MethodCall::ProjectsList),
        result("[]")
    );
}

/// So it is when the list cannot be read any more, and when it can again.
#[test]
fn a_list_that_goes_and_comes_is_a_change() {
    let mut shelf = Shelf::new();
    let mut agents = Guest::start(&mut shelf.broker, shelf.agents.id());
    let notes = || vec![seen(1, "Notes", true)];
    shelf.share(notes(), Vec::new());
    assert_eq!(shelf.told(&agents), 1);
    shelf.place.set(Views::default());
    assert_eq!(shelf.told(&agents), 1);
    for call in [MethodCall::ProjectsList, get(1)] {
        assert_eq!(shelf.answer(&mut agents, call), NO_LIST);
    }
    shelf.share(notes(), Vec::new());
    assert_eq!(shelf.told(&agents), 1);
    assert!(shelf.answer(&mut agents, get(1)).contains("Notes"));
}

/// One that only another plugin sees, one that was taken back and one that never was: the same
/// bytes, the same line of the activity log, and as if nothing were shared at all.
#[test]
fn a_project_not_shared_answers_like_one_that_does_not_exist() {
    let mut shelf = Shelf::new();
    shelf.share(Vec::new(), Vec::new());
    shelf.broker.tick(now());
    let mut agents = Guest::start(&mut shelf.broker, shelf.agents.id());
    let nothing_shared = shelf.answer(&mut agents, get(7));
    shelf.share(
        vec![seen(1, "Notes", true), seen(3, "Old", true)],
        vec![seen(9, "Secret", true)],
    );
    shelf.told(&agents);
    assert!(shelf.answer(&mut agents, get(3)).contains("Old"));
    shelf.share(vec![seen(1, "Notes", true)], vec![seen(9, "Secret", true)]);
    shelf.told(&agents);
    let taken_back = shelf.answer(&mut agents, get(3));
    let decided = shelf.decided(&shelf.agents);
    for (what, n) in [("another plugin's", 9), ("never there", 7)] {
        assert_eq!(shelf.answer(&mut agents, get(n)), taken_back, "{what}");
        assert_eq!(shelf.decided(&shelf.agents), decided, "{what}");
    }
    assert_eq!(nothing_shared, taken_back);
    assert_eq!(taken_back, NOT_THERE);
    let refused = Verdict::Denied(DenyReason::Project);
    assert_eq!(decided, (About::Capability(READS), refused));
}

/// Both plugins see one project, each by a key of its own; and the plugin installed again, under
/// another number, is another installation.
#[test]
fn a_handle_of_one_installation_means_nothing_to_another() {
    let mut shelf = Shelf::new();
    shelf.share(vec![seen(1, "Notes", true)], vec![seen(2, "Notes", true)]);
    shelf.broker.tick(now());
    let mut agents = Guest::start(&mut shelf.broker, shelf.agents.id());
    let mut board = Guest::start(&mut shelf.broker, shelf.board.id());
    assert!(shelf.answer(&mut agents, get(1)).contains("Notes"));
    assert!(shelf.answer(&mut board, get(2)).contains("Notes"));
    assert_eq!(shelf.answer(&mut agents, get(2)), NOT_THERE);
    assert_eq!(shelf.answer(&mut board, get(1)), NOT_THERE);

    let keep = DataChoice::Keep;
    shelf
        .broker
        .uninstall(shelf.agents.id(), keep, now())
        .unwrap();
    let mut anew = shelf.installed_anew(&installation(AGENTS, 8));
    assert_eq!(shelf.answer(&mut anew, get(1)), NOT_THERE);
    let list = MethodCall::ProjectsList;
    assert_eq!(shelf.answer(&mut anew, list), result("[]"));
}

/// The one that is installed again may have the number of the one that went, and so its whole
/// identity: what was shared was shared with the other. The application may not have heard of it,
/// and goes on giving the views that it gave.
#[test]
fn a_plugin_that_comes_back_does_not_see_what_was_shared_before() {
    let mut shelf = Shelf::new();
    let shared = || (vec![seen(1, "Notes", true)], vec![seen(2, "Notes", true)]);
    let (agents, board) = shared();
    shelf.share(agents, board);
    let own = shelf.agents.clone();
    shelf
        .broker
        .uninstall(own.id(), DataChoice::Keep, now())
        .unwrap();
    shelf.broker.tick(now());
    let mut back = shelf.installed_anew(&own);
    for _ in 0..2 {
        assert_eq!(shelf.answer(&mut back, get(1)), NOT_THERE);
        let list = MethodCall::ProjectsList;
        assert_eq!(shelf.answer(&mut back, list), result("[]"));
        let (agents, board) = shared();
        shelf.share(agents, board);
        assert_eq!(shelf.told(&back), 0);
    }
    let mut board = Guest::start(&mut shelf.broker, shelf.board.id());
    assert!(shelf.answer(&mut board, get(2)).contains("Notes"));
}

/// Another publisher's plugin takes the place of the installation in an update, and then the first
/// one again: each is new there.
#[test]
fn an_update_to_another_publisher_ends_what_was_shared() {
    let mut shelf = Shelf::new();
    shelf.share(vec![seen(1, "Notes", true)], Vec::new());
    let own = shelf.agents.clone();
    let publisher = format!("key:{}", "ab".repeat(32));
    let theirs = PluginRef {
        publisher: Publisher::parse(&publisher).unwrap(),
        id: own.plugin().id.clone(),
    };
    for after in [Installation::new(theirs, own.id()), own.clone()] {
        let manifest = reads(AGENTS, "Lists your projects.");
        shelf
            .broker
            .update(own.id(), after, manifest, Vec::new(), now())
            .unwrap();
        let give = permission(Lifetime::UntilRevoked);
        shelf.broker.give(own.id(), give, now()).unwrap();
        shelf.broker.tick(now());
        let mut next = Guest::start(&mut shelf.broker, own.id());
        assert_eq!(shelf.answer(&mut next, get(1)), NOT_THERE);
        shelf.share(vec![seen(1, "Notes", true)], Vec::new());
    }
}

/// The person takes a project back while requests about it are on their way: whatever the broker
/// answers after that says that it is not there, also to a request that was made before, in a
/// delivery that was handled long ago, and without a tick or a word to the plugin in between. The
/// one answer that already waited for the plugin stays as it was made.
#[test]
fn an_answer_is_judged_as_it_is_made_and_not_as_it_was_asked() {
    let mut shelf = Shelf::new();
    shelf.share(vec![seen(1, "Notes", true)], Vec::new());
    let mut agents = Guest::start(&mut shelf.broker, shelf.agents.id());
    agents.holds(&mut shelf.broker, 1);
    let answered = agents.request(&mut shelf.broker, get(1));
    shelf.share(Vec::new(), Vec::new());
    let one = agents.request(&mut shelf.broker, get(1));
    let list = agents.request(&mut shelf.broker, MethodCall::ProjectsList);
    let waited = agents.request_held(&mut shelf.broker, 1, get(1));

    let frames = agents.frames(&mut shelf.broker);
    let reply = |id: RequestId| {
        frames.iter().find_map(|frame| match frame {
            ToGuest::Reply { id: of, outcome } if *of == id => Some(outcome.clone()),
            _ => None,
        })
    };
    let refused = Some(Err(ReplyError::Denied(DenyReason::Project)));
    assert_eq!(reply(one), refused);
    assert_eq!(reply(waited), refused);
    assert_eq!(reply(list), Some(Ok(json(json!([])))));
    assert!(matches!(reply(answered), Some(Ok(_))));
    let changed = |frame: &&ToGuest| matches!(frame, ToGuest::Event(Event::Projects));
    assert_eq!(frames.iter().filter(changed).count(), 1);
}

/// A plugin is told of a change of its own view and of no other; once for all that changed before
/// it looked; and never when it may not read projects.
#[test]
fn a_plugin_never_hears_of_a_project_it_cannot_see() {
    let mut shelf = Shelf::new();
    let agents = Guest::start(&mut shelf.broker, shelf.agents.id());
    let board = Guest::start(&mut shelf.broker, shelf.board.id());
    let notes = || vec![seen(1, "Notes", true)];
    let of_board = |name: &str| vec![seen(2, name, true)];
    shelf.share(notes(), of_board("Site"));
    assert_eq!((shelf.told(&agents), shelf.told(&board)), (1, 1));

    // Only the other's: shared, renamed, not trusted any more, taken back.
    let not_trusted = vec![seen(2, "Shop", false)];
    for theirs in [of_board("Shop"), not_trusted, Vec::new()] {
        shelf.share(notes(), theirs);
        assert_eq!((shelf.told(&agents), shelf.told(&board)), (0, 1));
    }
    // The same views again are no change.
    shelf.share(notes(), Vec::new());
    assert_eq!((shelf.told(&agents), shelf.told(&board)), (0, 0));

    // Several before it takes the first: one word, that says nothing.
    for name in ["A", "B", "C"] {
        shelf.share(vec![seen(1, name, true)], Vec::new());
        shelf.broker.tick(now());
    }
    let frame = shelf.broker.next_frame(agents.id, now()).unwrap();
    assert_eq!(
        String::from_utf8(frame).unwrap(),
        r#"{"type":"event","source":"projects"}"#
    );
    assert_eq!(shelf.told(&agents), 0);

    // The person takes the permission back, before the change and while its word waits.
    let subject = Subject::Capability(READS);
    shelf.share(notes(), of_board("Site"));
    shelf.broker.tick(now());
    for one in [shelf.agents.id(), shelf.board.id()] {
        shelf.broker.revoke(one, &subject, now()).unwrap();
    }
    assert_eq!((shelf.told(&agents), shelf.told(&board)), (0, 0));
    // Without it nothing even waits: a plugin that may not know of it gets no turn for it.
    shelf.share(Vec::new(), Vec::new());
    shelf.broker.tick(now());
    assert!(!shelf.broker.has_work(agents.id) && !shelf.broker.has_work(board.id));
    assert_eq!((shelf.told(&agents), shelf.told(&board)), (0, 0));
}

/// What changed while a plugin might not read projects it was not told, so it is told as it may
/// again, whichever way it lost that: once, also when a word of before still waits, and only the
/// plugin that was let.
#[test]
fn a_plugin_that_may_read_projects_again_is_told_that_they_changed() {
    let mut shelf = Shelf::new();
    shelf.share(vec![seen(1, "Notes", true)], Vec::new());
    shelf.broker.tick(now());
    let agents = Guest::start(&mut shelf.broker, shelf.agents.id());
    let board = Guest::start(&mut shelf.broker, shelf.board.id());
    let id = shelf.agents.id();
    let subject = Subject::Capability(READS);
    let give = || permission(Lifetime::UntilRevoked);

    shelf.broker.revoke(id, &subject, now()).unwrap();
    shelf.share(Vec::new(), Vec::new());
    assert_eq!(shelf.told(&agents), 0);
    shelf.broker.give(id, give(), now()).unwrap();
    assert!(
        shelf.broker.has_work(agents.id),
        "without waiting for a tick"
    );
    assert_eq!((shelf.told(&agents), shelf.told(&board)), (1, 0));

    shelf.share(vec![seen(1, "Notes", true)], Vec::new());
    shelf.broker.tick(now());
    shelf.broker.revoke(id, &subject, now()).unwrap();
    shelf.broker.give(id, give(), now()).unwrap();
    assert_eq!(shelf.told(&agents), 1);

    shelf.broker.set_policy(Policy::closed(), now());
    shelf.share(Vec::new(), Vec::new());
    assert_eq!((shelf.told(&agents), shelf.told(&board)), (0, 0));
    shelf.broker.set_policy(Policy::open(), now());
    assert_eq!((shelf.told(&agents), shelf.told(&board)), (1, 1));

    // It could all the time: nothing was kept from it.
    shelf.broker.give(id, give(), now()).unwrap();
    shelf.broker.set_policy(Policy::open(), now());
    assert_eq!((shelf.told(&agents), shelf.told(&board)), (0, 0));
}

/// The same for a permission that waited for the person, as an update has it that says something
/// else of what it is for.
#[test]
fn a_permission_that_is_confirmed_tells_too() {
    let mut shelf = Shelf::new();
    shelf.share(vec![seen(1, "Notes", true)], Vec::new());
    let own = shelf.agents.clone();
    let manifest = reads(AGENTS, "Sorts your projects.");
    shelf
        .broker
        .update(own.id(), own.clone(), manifest, Vec::new(), now())
        .unwrap();
    let mut agents = Guest::start(&mut shelf.broker, own.id());
    let refused = NOT_THERE.replace("project", "noGrant");
    assert_eq!(shelf.answer(&mut agents, get(1)), refused);
    let subject = Subject::Capability(READS);
    shelf.broker.confirm(own.id(), &subject, now()).unwrap();
    assert_eq!(shelf.told(&agents), 1);
    assert!(shelf.answer(&mut agents, get(1)).contains("Notes"));
}

/// What the plugin read is what it is told a change of, also when nobody ticked in between: the
/// view that went back to what it was before the last tick is not what the plugin has.
#[test]
fn a_view_that_was_read_is_the_one_a_change_counts_from() {
    let mut shelf = Shelf::new();
    let mut agents = Guest::start(&mut shelf.broker, shelf.agents.id());
    let was = || vec![seen(1, "Notes", true)];
    shelf.share(was(), Vec::new());
    assert_eq!(shelf.told(&agents), 1);
    shelf.share(vec![seen(1, "Notes", false)], Vec::new());
    agents.request(&mut shelf.broker, MethodCall::ProjectsList);
    let frames = agents.frames(&mut shelf.broker);
    assert_eq!(frames.len(), 2, "the answer, and the word: {frames:?}");
    shelf.share(was(), Vec::new());
    assert_eq!(shelf.told(&agents), 1);
}

/// A permission for one time is for one request: the word that something changed takes nothing of
/// it, and a request that is refused does not either.
#[test]
fn a_permission_for_once_is_spent_by_an_answer_alone() {
    let mut shelf = Shelf::given(Lifetime::Once, Policy::open());
    let mut agents = Guest::start(&mut shelf.broker, shelf.agents.id());
    shelf.share(vec![seen(1, "Notes", true)], Vec::new());
    assert_eq!(shelf.told(&agents), 1);
    assert_eq!(shelf.answer(&mut agents, get(5)), NOT_THERE);
    assert!(shelf.answer(&mut agents, get(1)).contains("Notes"));
    let spent = NOT_THERE.replace("project", "noGrant");
    for call in [MethodCall::ProjectsList, get(1), get(5)] {
        assert_eq!(shelf.answer(&mut agents, call), spent);
    }
    shelf.share(Vec::new(), Vec::new());
    assert_eq!(shelf.told(&agents), 0);
}

/// Whatever the person granted, a plugin of an application that allows nothing gets no project and
/// no word of one, nor whether there is a list: one that may read them is told that there is none.
#[test]
fn a_closed_policy_gives_no_project() {
    let mut shelf = Shelf::given(Lifetime::UntilRevoked, Policy::closed());
    let mut agents = Guest::start(&mut shelf.broker, shelf.agents.id());
    let refused = NOT_THERE.replace("project", "policy");
    for call in [MethodCall::ProjectsList, get(1)] {
        assert_eq!(shelf.answer(&mut agents, call), refused);
    }
    shelf.share(vec![seen(1, "Notes", true)], Vec::new());
    assert_eq!(shelf.told(&agents), 0);
    shelf.share(vec![seen(1, "Notes", false)], Vec::new());
    assert_eq!(shelf.told(&agents), 0);
    for call in [MethodCall::ProjectsList, get(1)] {
        assert_eq!(shelf.answer(&mut agents, call), refused);
    }
}

/// A change of the projects starts no plugin, and one that waits for a plugin that does nothing
/// else does not keep it from sleeping; the next run asks anew.
#[test]
fn a_change_starts_nobody_and_keeps_nobody_awake() {
    let mut shelf = Shelf::new();
    shelf.share(vec![seen(1, "Notes", true)], vec![seen(2, "Site", true)]);
    shelf.broker.tick(now());
    for one in [&shelf.agents, &shelf.board] {
        assert_eq!(shelf.broker.instance_of(one.id()), None);
    }
    let id = shelf.agents.id();
    let agents = Guest::start(&mut shelf.broker, id);
    shelf.share(Vec::new(), Vec::new());
    shelf.broker.tick(at(IDLE_MS - 1));
    assert_eq!(shelf.broker.instance_of(id), Some(agents.id));
    assert!(shelf.broker.has_work(agents.id), "the word waits");
    shelf.broker.tick(at(IDLE_MS));
    assert_eq!(shelf.broker.instance_of(id), None);
    let end = shelf.broker.ends(id).last().unwrap();
    assert_eq!((&end.cause, end.handling), (&EndCause::Idle, None));
    let next = Guest::start_at(&mut shelf.broker, id, at(IDLE_MS));
    assert_eq!(next.frames_at(&mut shelf.broker, at(IDLE_MS)), []);
}

/// What a plugin was handling when it ended says so.
#[test]
fn a_plugin_that_fails_on_a_change_failed_on_that() {
    let mut shelf = Shelf::new();
    let agents = Guest::start(&mut shelf.broker, shelf.agents.id());
    shelf.share(vec![seen(1, "Notes", true)], Vec::new());
    assert_eq!(shelf.told(&agents), 1);
    assert_eq!(agents.raw(&mut shelf.broker, "{}"), Dispatched::Ended);
    let end = shelf.broker.ends(shelf.agents.id()).last().unwrap();
    assert_eq!(end.handling, Some(Handling::Projects));
}

/// A host that sleeps is woken by whoever changed the views, and has then something to do, once:
/// also when no plugin is told anything of it.
#[test]
fn a_change_of_the_views_is_due_at_once_and_once() {
    let shelf = Shelf::new();
    let (place, agents) = (shelf.place.clone(), shelf.agents.clone());
    let mut lab = Lab::new(World {
        broker: shelf.broker,
        reader: shelf.agents.id(),
        store: shelf.board.id(),
        other: shelf.board.id(),
    });
    lab.tick(now());
    assert_eq!(lab.host.next_due(), Due::Never);
    let mut views = Views::default();
    views.give(agents.clone(), vec![seen(1, "Notes", true)]);
    place.set(views);
    assert_eq!(lab.host.next_due(), Due::Now);
    lab.tick(now());
    assert_eq!(lab.host.next_due(), Due::Never);

    lab.wake(agents.id(), now());
    lab.seen(AGENTS);
    place.set(Views::default());
    assert_eq!(lab.host.next_due(), Due::Now);
    lab.tick(now());
    assert_eq!(lab.seen(AGENTS), [ToGuest::Event(Event::Projects)]);
    let idle = Due::At(at(IDLE_MS).monotonic);
    assert_eq!(lab.host.next_due(), idle);
}

/// A host that comes after another, however that one went, begins with what the application last
/// said, and not with what the other had looked at.
#[test]
fn a_host_that_comes_after_another_has_the_latest_views() {
    let shelf = Shelf::new();
    shelf.share(vec![seen(1, "Notes", true)], Vec::new());
    let place = shelf.place.clone();
    drop(shelf);
    place.set(Views::default());
    let broker: Broker<MemoryDisk> = Broker::new(Setup {
        projects: place.clone(),
        ..setup(Policy::open())
    });
    assert!(!broker.projects_moved());
    assert_eq!(*broker.seen, Views::default());
}

/// More than one answer may hold is refused as any answer that is too large, and the plugin goes
/// on; one project of so many is still told.
#[test]
fn a_view_too_large_for_an_answer_is_refused_whole() {
    let mut shelf = Shelf::new();
    let mut agents = Guest::start(&mut shelf.broker, shelf.agents.id());
    let name = "n".repeat(limits::VALUE_BYTES / 200);
    let view = (0..=200).map(|n| seen(n, &name, true)).collect();
    shelf.share(view, Vec::new());
    shelf.told(&agents);
    let refused = shelf.answer(&mut agents, MethodCall::ProjectsList);
    let budget = Budget::MessageSize.name();
    let expected = format!(
        r#"{{"type":"reply","id":0,"error":{{"code":"budgetExceeded","budget":"{budget}"}}}}"#
    );
    assert_eq!(refused, expected);
    assert!(shelf.answer(&mut agents, get(200)).contains(&name));
}

/// One plugin as the model of the generated runs has it.
#[derive(Clone, Default)]
struct Modelled {
    /// What it sees, by the byte of its key.
    view: BTreeMap<u8, (String, bool)>,
    /// Whether it may read projects.
    may: bool,
    /// Its view, and whether there was a list, as the broker looked last.
    looked: (bool, BTreeMap<u8, (String, bool)>),
    /// Whether a word waits for it.
    word: bool,
}

impl Modelled {
    /// The broker looks at the views while there is a list or not.
    fn look(&mut self, listed: bool) {
        let view = if listed {
            self.view.clone()
        } else {
            BTreeMap::new()
        };
        let latest = (listed, view);
        self.word |= self.may && latest != self.looked;
        self.looked = latest;
    }

    /// How many words it takes with all that waits: one that it may not have is gone.
    fn takes(&mut self) -> usize {
        usize::from(std::mem::take(&mut self.word) && self.may)
    }
}

/// Over generated changes, permissions and requests, with a list and without: each answer is what
/// the views and the permissions say at that moment, and each plugin is told exactly of what
/// changed for it, by a model that knows nothing of the broker.
#[test]
fn generated_requests_get_their_own_view_and_no_other() {
    let (mut given, mut refused, mut without, mut words) = (0, 0, 0, 0);
    for seed in 0..64 {
        let mut rng = Lcg(seed);
        let mut shelf = Shelf::new();
        let owners = [shelf.agents.clone(), shelf.board.clone()];
        let mut guests = owners
            .clone()
            .map(|owner| Guest::start(&mut shelf.broker, owner.id()));
        let mut listed = false;
        let mut plugins: [Modelled; 2] = std::array::from_fn(|_| Modelled {
            may: true,
            ..Modelled::default()
        });
        for step in 0..60 {
            let which = rng.below(2);
            match rng.below(6) {
                0 if rng.below(4) == 0 => {
                    listed = false;
                    shelf.place.set(Views::default());
                }
                0 | 1 => {
                    let n = rng.below(6) as u8;
                    let view = &mut plugins[which].view;
                    if rng.below(3) == 0 {
                        view.remove(&n);
                    } else {
                        view.insert(n, (format!("{which} {step}"), rng.below(2) == 0));
                    }
                    let [first, second] = [&plugins[0], &plugins[1]].map(|plugin| {
                        let all = plugin.view.iter();
                        all.map(|(n, (name, trusted))| seen(*n, name, *trusted))
                            .collect()
                    });
                    listed = true;
                    shelf.share(first, second);
                }
                2 if rng.below(3) == 0 => {
                    let owner = owners[which].id();
                    let plugin = &mut plugins[which];
                    plugin.may = !plugin.may;
                    let subject = Subject::Capability(READS);
                    let _ = if plugin.may {
                        plugin.word = true;
                        let give = permission(Lifetime::Session);
                        shelf.broker.give(owner, give, now()).unwrap()
                    } else {
                        shelf.broker.revoke(owner, &subject, now()).unwrap()
                    };
                }
                3 => {
                    plugins.iter_mut().for_each(|plugin| plugin.look(listed));
                    let told = shelf.told(&guests[which]);
                    assert_eq!(told, plugins[which].takes(), "seed {seed}, step {step}");
                    words += told;
                }
                kind => {
                    plugins.iter_mut().for_each(|plugin| plugin.look(listed));
                    let n = rng.below(6) as u8;
                    let call = if kind == 4 {
                        MethodCall::ProjectsList
                    } else {
                        get(n)
                    };
                    let value = |n: &u8, (name, trusted): &(String, bool)| {
                        let key = ProjectKey::from_bytes([*n; 16]).to_string();
                        json!({"key": key, "name": name, "trusted": trusted})
                    };
                    let denied = |reason| Err(ReplyError::Denied(reason));
                    let view = &plugins[which].view;
                    let expected = if !plugins[which].may {
                        denied(DenyReason::NoGrant)
                    } else if !listed {
                        without += 1;
                        Err(ReplyError::Unavailable)
                    } else if kind == 4 {
                        let all = view.iter().map(|(n, one)| value(n, one));
                        Ok(json(all.collect()))
                    } else {
                        let one = view.get(&n).map(|one| Ok(json(value(&n, one))));
                        one.unwrap_or(denied(DenyReason::Project))
                    };
                    let id = guests[which].request(&mut shelf.broker, call);
                    let frames = guests[which].frames(&mut shelf.broker);
                    let answer = frames.iter().find_map(|frame| match frame {
                        ToGuest::Reply { id: of, outcome } if *of == id => Some(outcome),
                        _ => None,
                    });
                    assert_eq!(answer, Some(&expected), "seed {seed}, step {step}");
                    let changed =
                        |frame: &&ToGuest| matches!(frame, ToGuest::Event(Event::Projects));
                    let told = frames.iter().filter(changed).count();
                    assert_eq!(told, plugins[which].takes(), "seed {seed}, step {step}");
                    if expected.is_ok() {
                        given += 1;
                    } else {
                        refused += 1;
                    }
                }
            }
        }
    }
    assert!(
        given > 100 && refused > 100 && without > 50 && words > 50,
        "{given} {refused} {without} {words}"
    );
}
