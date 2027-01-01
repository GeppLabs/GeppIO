//! The grants for one program: what each remembers, when one is refused, and what an update, a
//! changed manifest, the advanced mode and the time do to it and to no other.

use geppio_plugin_api::{Manifest, Name, PluginRef, Publisher, Tier};
use serde_json::{Value, json};

use super::*;
use crate::activity::{About, Change};
use crate::authority::Policy;
use crate::error::HostError;
use crate::fixtures::*;
use crate::identity::InstallationId;
use crate::time::{DAY, Time};

fn t(days: u64) -> Time {
    Time::from_millis(1_765_000_000_000).after(days * DAY)
}

fn one(name: &str) -> Subject {
    Subject::Program(program_name(name))
}

fn ask(name: &str) -> Ask<'static> {
    Ask::Program {
        name: program_name(name),
        found: found(name),
    }
}

/// The holder with its advanced mode on, its manifest asking for `tool` and `other`, both given.
struct Scene {
    store: GrantStore,
    holder: Installation,
    manifest: Manifest,
}

fn scene() -> Scene {
    let (holder, manifest) = (official(1), asking(&[program("tool"), program("other")]));
    let mut store = GrantStore::new();
    store.set_advanced(&holder, true, t(0)).unwrap();
    for name in ["tool", "other"] {
        store.give(&holder, &manifest, ask(name), t(0)).unwrap();
    }
    Scene {
        store,
        holder,
        manifest,
    }
}

impl Scene {
    fn update(&mut self, new: &Manifest) -> Vec<Ended> {
        let update = Update {
            before: &self.holder,
            after: &self.holder,
            old: &self.manifest,
            new,
        };
        self.store.update(&update, t(1)).unwrap()
    }

    /// Whether the grant for the program `name` waits; `None` when there is none.
    fn waits(&self, name: &str) -> Option<bool> {
        self.store
            .find(&self.holder, &one(name))
            .map(Grant::waiting)
    }
}

/// What ended, by the program's name, and why.
fn ends(ended: &[Ended]) -> Vec<(Subject, EndReason)> {
    ended
        .iter()
        .map(|end| (end.subject.clone(), end.why))
        .collect()
}

/// `tool` asked for with something else than before.
fn changes() -> [(&'static str, Value); 5] {
    [
        ("purpose", json!({"en": "Answers everybody."})),
        ("set", json!([["TOOL_MODE", "loud"]])),
        ("set", json!([["TOOL_MODE", "quiet"], ["TOOL_LOG", "1"]])),
        ("set", json!([])),
        ("unset", json!(["TOOL_KEY"])),
    ]
}

fn changed(field: &str, value: &Value) -> Manifest {
    let mut tool = program("tool");
    tool[field] = value.clone();
    asking(&[tool, program("other")])
}

#[test]
fn a_grant_for_a_program_remembers_the_question_and_what_was_found() {
    let s = scene();
    let grant = s.store.find(&s.holder, &one("tool")).unwrap();
    let asked = s.manifest.program(&program_name("tool")).unwrap();
    assert_eq!(grant.program(), Some((asked, &found("tool"))));
    assert_eq!(grant.purpose(), asked.purpose());
    assert_eq!((grant.scope(), grant.folder()), (None, None));
    assert_eq!(grant.lifetime(), Lifetime::UntilRevoked);
    assert_eq!(grant.subject().tier(), Tier::Advanced);
    let log = s.store.activity(s.holder.id()).unwrap();
    let given = log.changes().filter(|entry| {
        entry.about == About::Program(program_name("tool"))
            && entry.change == Change::Given(Lifetime::UntilRevoked)
    });
    assert_eq!(given.count(), 1);
}

/// Every refusal, and that none of them leaves anything behind.
#[test]
fn a_program_is_given_only_to_who_asks_for_it() {
    let (holder, manifest) = (official(1), asking(&[program("tool")]));
    let mut store = GrantStore::new();
    let refused = |store: &mut GrantStore, holder: &Installation, name: &str| {
        let before = (store.revision(), store.grants().count());
        let given = store.give(holder, &manifest, ask(name), t(0));
        assert_eq!((store.revision(), store.grants().count()), before);
        given.map(|_| ()).unwrap_err()
    };
    assert_eq!(refused(&mut store, &holder, "tool"), HostError::AdvancedOff);
    // The same id and the same manifest, of who only says so.
    let own = PluginRef {
        publisher: Publisher::Local,
        id: holder.plugin().id.clone(),
    };
    let local = Installation::new(own, InstallationId::from_bytes([2; 16]));
    for each in [&holder, &local] {
        store.set_advanced(each, true, t(0)).unwrap();
    }
    assert_eq!(refused(&mut store, &local, "tool"), HostError::NotDeclared);
    assert_eq!(
        refused(&mut store, &holder, "other"),
        HostError::NotDeclared
    );
    // The whole of it is no question.
    let whole = Ask::Capability {
        capability: Capability::ProgramsRun,
        scope: None,
        lifetime: Lifetime::UntilRevoked,
    };
    let whole = store.give(&holder, &manifest, whole, t(0)).map(|_| ());
    assert_eq!(whole, Err(HostError::OneByOne));
    for policy in [
        Policy::closed(),
        Policy::open().denying(Capability::ProgramsRun),
    ] {
        store.set_policy(policy);
        assert_eq!(refused(&mut store, &holder, "tool"), HostError::Policy);
    }
    store.set_policy(Policy::open());
    assert!(store.give(&holder, &manifest, ask("tool"), t(0)).is_ok());
}

/// The files that were allowed before are not those that are allowed now: what they still do ends.
#[test]
fn a_program_allowed_anew_with_other_files_ends_the_one_before() {
    let mut s = scene();
    let (_, same) = s
        .store
        .give(&s.holder, &s.manifest, ask("tool"), t(1))
        .unwrap();
    assert!(same.is_empty(), "it is the same answer");
    let other = Ask::Program {
        name: program_name("tool"),
        found: found("tool2"),
    };
    let (_, ended) = s.store.give(&s.holder, &s.manifest, other, t(1)).unwrap();
    assert_eq!(ends(&ended), [(one("tool"), EndReason::Replaced)]);
    let grant = s.store.find(&s.holder, &one("tool")).unwrap();
    assert_eq!(grant.program().unwrap().1, &found("tool2"));
}

/// Their places are counted by themselves: no other grant takes one, and they take none.
#[test]
fn the_programs_allowed_at_once_are_bounded_apart() {
    let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let manifest = asking(&names.map(program));
    let mut store = GrantStore::new();
    let (reader, budgets) = (installation(READER, 20), reader_manifest());
    let budget = |capability: Capability| Ask::Capability {
        capability,
        scope: None,
        lifetime: Lifetime::UntilRevoked,
    };
    store.set_advanced(&reader, true, t(0)).unwrap();
    let memory = store.give(&reader, &budgets, budget(Capability::BudgetMemory), t(0));
    assert!(memory.is_ok());
    let holders: Vec<_> = (1..=9).map(official).collect();
    for holder in &holders {
        store.set_advanced(holder, true, t(0)).unwrap();
    }
    for holder in &holders[..8] {
        for name in names {
            store.give(holder, &manifest, ask(name), t(0)).unwrap();
        }
    }
    assert_eq!(store.grants().count(), 1 + MAX_PROGRAMS);
    let more = store.give(&holders[8], &manifest, ask("a"), t(0));
    assert_eq!(more.map(|_| ()), Err(HostError::TooMany));
    // One given again takes its own place.
    assert!(store.give(&holders[0], &manifest, ask("a"), t(0)).is_ok());
    let time = store.give(&reader, &budgets, budget(Capability::BudgetTime), t(0));
    assert!(time.is_ok());
    store.revoke(&holders[0], &one("b"), t(0)).unwrap();
    assert!(store.give(&holders[8], &manifest, ask("a"), t(0)).is_ok());
}

#[test]
fn an_update_that_changes_what_was_asked_makes_that_program_wait() {
    for (field, value) in changes() {
        let mut s = scene();
        let ended = s.update(&changed(field, &value));
        assert_eq!(
            ends(&ended),
            [(one("tool"), EndReason::Waiting)],
            "{field}: {value}"
        );
        assert_eq!(
            (s.waits("tool"), s.waits("other")),
            (Some(true), Some(false))
        );
        assert!(
            s.store.advanced(&s.holder),
            "{field}: the mode is not touched"
        );
    }
}

/// One more program is a question of its own; one less ends only its grant.
#[test]
fn an_update_adds_and_takes_away_one_program_at_a_time() {
    let mut s = scene();
    let more = asking(&[program("tool"), program("other"), program("third")]);
    assert!(s.update(&more).is_empty() && s.store.advanced(&s.holder));
    assert_eq!(
        (s.waits("tool"), s.waits("other"), s.waits("third")),
        (Some(false), Some(false), None)
    );
    let mut s = scene();
    let ended = s.update(&asking(&[program("tool")]));
    assert_eq!(ends(&ended), [(one("other"), EndReason::Update)]);
    assert_eq!(s.waits("tool"), Some(false));
    // One that nobody asked for before or now, as if forged on disk.
    let mut s = scene();
    s.store.grants[0].subject = one("third");
    let ended = s.update(&asking(&[program("tool"), program("other")]));
    assert_eq!(ends(&ended), [(one("third"), EndReason::Update)]);
    let mut s = scene();
    let ended = s.update(&asking(&[]));
    let both = ["tool", "other"].map(|name| (one(name), EndReason::Update));
    assert_eq!(ends(&ended), both, "the capability itself is gone");
}

/// What the host finds changed without an update waits too, and what is as it was does not.
#[test]
fn a_manifest_found_changed_makes_that_program_wait() {
    for (field, value) in changes() {
        let mut s = scene();
        let ended = s.store.reconcile(&s.holder, &changed(field, &value), t(1));
        assert_eq!(
            ends(&ended),
            [(one("tool"), EndReason::Waiting)],
            "{field}: {value}"
        );
        assert_eq!(s.waits("other"), Some(false));
    }
    let mut s = scene();
    assert!(s.store.reconcile(&s.holder, &s.manifest, t(1)).is_empty());
    let ended = s
        .store
        .reconcile(&s.holder, &asking(&[program("other")]), t(1));
    assert_eq!(ends(&ended), [(one("tool"), EndReason::Waiting)]);
    assert_eq!(
        (s.waits("tool"), s.waits("other")),
        (Some(true), Some(false))
    );
}

/// The person sees again which program it is: a confirmation alone would say nothing of it.
#[test]
fn a_program_that_waits_is_allowed_only_by_a_new_question() {
    let mut s = scene();
    let (field, value) = &changes()[1];
    let new = changed(field, value);
    s.update(&new);
    let confirmed = s.store.confirm(&s.holder, &new, &one("tool"), None, t(2));
    assert_eq!(confirmed, Err(HostError::OneByOne));
    assert_eq!(s.waits("tool"), Some(true));
    s.store.give(&s.holder, &new, ask("tool"), t(2)).unwrap();
    assert_eq!(s.waits("tool"), Some(false));
    let grant = s.store.find(&s.holder, &one("tool")).unwrap();
    let asked = new.program(&program_name("tool")).unwrap();
    assert_eq!(grant.program().map(|(asked, _)| asked), Some(asked));
    assert_eq!(
        s.store.grants().count(),
        2,
        "it replaced the one that waited"
    );
    s.update(&changed("unset", &json!(["TOOL_KEY"])));
    s.store.decline(&s.holder, &one("tool"), t(3)).unwrap();
    assert_eq!((s.waits("tool"), s.waits("other")), (None, Some(false)));
}

#[test]
fn a_program_goes_with_the_mode_the_time_the_plugin_and_the_policy() {
    let gone = |end: fn(&mut Scene) -> Vec<Ended>, why: EndReason| {
        let mut s = scene();
        let ended = end(&mut s);
        let both = ["tool", "other"].map(|name| (one(name), why));
        assert_eq!(ends(&ended), both, "{why:?}");
        assert_eq!(s.store.grants().count(), 0, "{why:?}");
    };
    gone(
        |s| s.store.set_advanced(&s.holder, false, t(1)).unwrap(),
        EndReason::AdvancedOff,
    );
    gone(|s| s.store.expire(t(31)), EndReason::Expired);
    gone(
        |s| s.store.uninstall(&s.holder, t(1)),
        EndReason::Uninstalled,
    );
    gone(
        |s| s.store.retain_installed(&[], t(1)),
        EndReason::Uninstalled,
    );
    gone(
        |s| s.store.retain_allowed(&Policy::closed(), t(1)),
        EndReason::Policy,
    );
    let mut s = scene();
    assert!(s.store.expire(t(30)).is_empty() && s.store.end_session(t(1)).is_empty());
    assert!(s.store.retain_allowed(&Policy::open(), t(1)).is_empty());
}

/// Nothing asks for a folder yet, so one in a store stands for nothing: the policy lets nobody
/// have it, a changed manifest makes it wait, and an update ends it; another plugin's does not.
#[test]
fn a_folder_of_a_store_never_counts() {
    let (holder, manifest) = (official(1), asking(&[program("tool")]));
    let subject = Subject::Folder(Name::parse("history").unwrap());
    let files = vec!["*.jsonl".to_owned()];
    let place = Folder::new(r"C:\Kept".to_owned(), "7:11:12".to_owned(), files, 2).unwrap();
    let store = || {
        let mut store = scene().store;
        let mut grant = store.grants.remove(0);
        grant.subject = subject.clone();
        grant.thing = Some(Box::new(Thing::Folder(place.clone())));
        GrantStore::restore(store.advanced.clone(), vec![grant])
    };
    let kept = store();
    let grant = kept.find(&holder, &subject).unwrap();
    assert_eq!((grant.folder(), grant.program()), (Some(&place), None));
    assert_eq!(subject.tier(), Tier::Advanced);
    let ended = store().retain_allowed(&Policy::open(), t(1));
    assert_eq!(ends(&ended), [(subject.clone(), EndReason::Policy)]);
    let ended = store().reconcile(&holder, &manifest, t(1));
    assert_eq!(ends(&ended), [(subject.clone(), EndReason::Waiting)]);
    let confirmed = {
        let mut store = store();
        store.reconcile(&holder, &manifest, t(1));
        store.confirm(&holder, &manifest, &subject, None, t(1))
    };
    assert_eq!(confirmed, Err(HostError::OneByOne));
    for (n, expected) in [(1, 1), (2, 0)] {
        let updated = official(n);
        let update = Update {
            before: &updated,
            after: &updated,
            old: &manifest,
            new: &manifest,
        };
        let ended = store().update(&update, t(1)).unwrap();
        assert_eq!(ended.len(), expected, "{n}");
        let waiting = store().reconcile(&updated, &manifest, t(1));
        assert_eq!(waiting.len(), expected, "{n}");
    }
}
