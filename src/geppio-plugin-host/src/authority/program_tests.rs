//! A program: each refusal at its place in the order, whom it is allowed to, and that what is
//! allowed is that program, in that project, as the person saw it.

use geppio_plugin_api::protocol::DenyReason;
use geppio_plugin_api::{Capability, Manifest, PluginRef, ProjectKey, Publisher};
use serde_json::json;

use super::tests::{OPEN, conditions, denied, t};
use super::*;
use crate::fixtures::*;
use crate::grant::{ADVANCED_UNUSED, Ask, GrantStore, Subject};
use crate::identity::InstallationId;

struct Scene {
    store: GrantStore,
    caller: Installation,
    manifest: Manifest,
}

/// The caller, whose manifest asks for `tool` and `other`: the mode off and nothing given.
fn scene() -> Scene {
    Scene {
        store: GrantStore::new(),
        caller: official(1),
        manifest: asking(&[program("tool"), program("other")]),
    }
}

impl Scene {
    fn advanced(&mut self) {
        self.store.set_advanced(&self.caller, true, t(0)).unwrap();
    }

    fn give(&mut self, name: &str) {
        let ask = Ask::Program {
            name: program_name(name),
            found: found(name),
        };
        self.store
            .give(&self.caller, &self.manifest, ask, t(0))
            .unwrap();
    }

    /// The decision on `need` with `project` as what the caller's view has.
    fn ask(&self, need: &Need, project: Option<&SeenProject>, policy: &Policy) -> Decision {
        self.ask_at(need, project, policy, t(1))
    }

    fn ask_at(
        &self,
        need: &Need,
        project: Option<&SeenProject>,
        policy: &Policy,
        now: Time,
    ) -> Decision {
        let question = Question {
            caller: &self.caller,
            manifest: &self.manifest,
            need,
            provider: None,
            project,
        };
        decide(&self.store, &question, &conditions(policy, now))
    }
}

/// Starting the program `name` in the project of the key made of 1.
fn start(name: &str) -> Need {
    Need::Program {
        name: program_name(name),
        project: ProjectKey::from_bytes([1; 16]),
    }
}

/// The project of the key made of `n`, as the caller's view has it.
fn project(n: u8, trusted: bool) -> SeenProject {
    SeenProject {
        key: ProjectKey::from_bytes([n; 16]),
        name: String::from("Notes"),
        trusted,
    }
}

/// From a question that fails at every step, one is put right at a time: what is refused next is
/// the next one, so whoever may not start a program learns nothing of the projects.
#[test]
fn each_refusal_of_a_start_comes_in_its_order() {
    let mut s = scene();
    let (need, closed) = (start("tool"), Policy::closed());
    let (another, not_trusted, trusted) = (project(2, true), project(1, false), project(1, true));
    let refused = |s: &Scene, project: Option<&SeenProject>, reason: DenyReason| {
        assert_eq!(
            s.ask(&need, project, &closed),
            denied(reason),
            "{project:?}"
        );
    };
    let views = [None, Some(&another), Some(&not_trusted), Some(&trusted)];
    let asked = std::mem::replace(&mut s.manifest, asking(&[program("other")]));
    for view in views {
        refused(&s, view, DenyReason::NotDeclared);
    }
    s.manifest = asked;
    for view in views {
        refused(&s, view, DenyReason::Tier);
    }
    s.advanced();
    for view in views {
        refused(&s, view, DenyReason::NoGrant);
    }
    s.give("tool");
    refused(&s, None, DenyReason::Project);
    refused(&s, Some(&another), DenyReason::Project);
    refused(&s, Some(&not_trusted), DenyReason::Trust);
    refused(&s, Some(&trusted), DenyReason::Policy);
    let grant = s.store.grants().next().unwrap().id();
    let expected = Allowed {
        grant: Some(grant),
        protected: false,
        scope: None,
    };
    let decision = s.ask(&need, Some(&trusted), &OPEN);
    assert_eq!(decision, Decision::Allowed(expected));
    for policy in [
        Policy::open().without_advanced(),
        Policy::open().denying(Capability::ProgramsRun),
    ] {
        let decision = s.ask(&need, Some(&trusted), &policy);
        assert_eq!(decision, denied(DenyReason::Policy));
    }
}

#[test]
fn a_permission_for_one_program_starts_no_other() {
    let mut s = scene();
    s.advanced();
    s.give("tool");
    let trusted = project(1, true);
    assert!(
        s.ask(&start("tool"), Some(&trusted), &OPEN)
            .allowed()
            .is_some()
    );
    let other = s.ask(&start("other"), Some(&trusted), &OPEN);
    assert_eq!(other, denied(DenyReason::NoGrant));
    // Nor does it start that one for another installation of the same plugin.
    s.caller = official(2);
    s.advanced();
    let elsewhere = s.ask(&start("tool"), Some(&trusted), &OPEN);
    assert_eq!(elsewhere, denied(DenyReason::NoGrant));
}

/// GeppIO's own table says whose plugin it is; the id and the manifest alone say nothing.
#[test]
fn only_a_plugin_that_geppio_published_starts_or_asks() {
    let mut s = scene();
    s.advanced();
    s.give("tool");
    let key = Publisher::parse(&format!("key:{}", "ab".repeat(32))).unwrap();
    for publisher in [Publisher::Local, key] {
        let id = s.caller.plugin().id.clone();
        s.caller = Installation::new(
            PluginRef { publisher, id },
            InstallationId::from_bytes([1; 16]),
        );
        s.advanced();
        for need in [start("tool"), asks(Some("tool")), asks(None)] {
            let decision = s.ask(&need, Some(&project(1, true)), &OPEN);
            assert_eq!(decision, denied(DenyReason::NotDeclared), "{need:?}");
        }
    }
}

/// A grant is for what the person saw: a manifest that asks for the program in another way, found
/// by nobody yet, is not allowed by it, and neither is one that waits or that nobody used.
#[test]
fn a_grant_counts_only_for_the_program_as_it_was_asked() {
    let mut s = scene();
    s.advanced();
    s.give("tool");
    let (need, trusted) = (start("tool"), project(1, true));
    let first = s.manifest.clone();
    for (field, value) in [
        ("purpose", json!({"en": "Answers everybody."})),
        ("set", json!([["TOOL_MODE", "loud"]])),
        ("set", json!([])),
        ("unset", json!(["TOOL_KEY"])),
    ] {
        let mut tool = program("tool");
        tool[field] = value;
        s.manifest = asking(&[tool]);
        let decision = s.ask(&need, Some(&trusted), &OPEN);
        assert_eq!(decision, denied(DenyReason::NoGrant), "{field}");
    }
    s.manifest = first;
    let at = |s: &Scene, now: Time| s.ask_at(&need, Some(&trusted), &OPEN, now);
    assert!(at(&s, t(ADVANCED_UNUSED)).allowed().is_some());
    let unused = at(&s, t(ADVANCED_UNUSED + 1));
    assert_eq!(unused, denied(DenyReason::NoGrant));
    s.store
        .reconcile(&s.caller, &asking(&[program("other")]), t(1));
    assert_eq!(at(&s, t(1)), denied(DenyReason::NoGrant), "it waits");
}

/// Each start is a use of that program's grant, and what proves it says which and where.
#[test]
fn a_start_uses_the_grant_of_its_program() {
    let mut s = scene();
    s.advanced();
    s.give("tool");
    s.give("other");
    let (need, trusted) = (start("tool"), project(1, true));
    let question = Question {
        caller: &s.caller,
        manifest: &s.manifest,
        need: &need,
        provider: None,
        project: Some(&trusted),
    };
    let permit = authorize(&mut s.store, &question, &conditions(&OPEN, t(7))).unwrap();
    assert_eq!((permit.caller(), permit.need()), (&s.caller, &need));
    let used = |name: &str| {
        let subject = Subject::Program(program_name(name));
        s.store.find(&s.caller, &subject).unwrap().used()
    };
    assert_eq!((used("tool"), used("other")), (t(7), t(0)));
}

fn asks(name: Option<&str>) -> Need {
    Need::Programs {
        asked: name.map(program_name),
    }
}

/// To ask the person, or to know how the programs stand, needs no grant and no project, and all
/// that comes before them.
#[test]
fn asking_for_a_program_needs_the_declaration_the_mode_and_the_policy() {
    let mut s = scene();
    let closed = Policy::closed();
    let both = [asks(Some("tool")), asks(None)];
    for need in [asks(Some("third")), start("third")] {
        let decision = s.ask(&need, None, &closed);
        assert_eq!(decision, denied(DenyReason::NotDeclared), "{need:?}");
    }
    let asked = std::mem::replace(&mut s.manifest, asking(&[]));
    for need in &both {
        assert_eq!(
            s.ask(need, None, &closed),
            denied(DenyReason::NotDeclared),
            "{need:?}"
        );
    }
    s.manifest = asked;
    for need in &both {
        assert_eq!(
            s.ask(need, None, &closed),
            denied(DenyReason::Tier),
            "{need:?}"
        );
    }
    s.advanced();
    for need in &both {
        assert_eq!(
            s.ask(need, None, &closed),
            denied(DenyReason::Policy),
            "{need:?}"
        );
        let expected = Allowed {
            grant: None,
            protected: false,
            scope: None,
        };
        assert_eq!(
            s.ask(need, None, &OPEN),
            Decision::Allowed(expected),
            "{need:?}"
        );
    }
}

/// The capability as a whole is never what is given, whatever the person allowed of it, and a
/// grant for it, as if forged, counts for nothing.
#[test]
fn the_whole_capability_is_never_granted() {
    let mut s = scene();
    s.advanced();
    s.give("tool");
    s.give("other");
    let whole = Need::Capability {
        capability: Capability::ProgramsRun,
        scope: None,
    };
    let in_project = Need::Project {
        capability: Capability::ProgramsRun,
        project: ProjectKey::from_bytes([1; 16]),
    };
    let declared = s.manifest.declaration(Capability::ProgramsRun).unwrap();
    let mut forged = s.store.grants().next().unwrap().clone();
    forged.subject = Subject::Capability(Capability::ProgramsRun);
    forged.scope = declared.scope().cloned();
    forged.purpose = declared.purpose().clone();
    forged.thing = None;
    let advanced = [s.caller.clone()].into_iter().collect();
    let forged = Scene {
        store: GrantStore::restore(advanced, vec![forged]),
        ..scene()
    };
    for need in [whole, in_project] {
        for scene in [&s, &forged] {
            let decision = scene.ask(&need, Some(&project(1, true)), &OPEN);
            assert_eq!(decision, denied(DenyReason::NoGrant), "{need:?}");
        }
    }
}
