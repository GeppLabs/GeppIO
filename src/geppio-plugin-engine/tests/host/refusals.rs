//! What a plugin may not have (`plugins/asker`, `plugins/listener`, `plugins/grower`): an
//! undeclared or ungranted request, and an advanced capability while advanced mode is off, are
//! refused before any effect. An update that widens what a plugin declares keeps its grants
//! only for the items that did not change; a changed purpose makes that one grant wait for the
//! person, while the rest of the plugin keeps working.

use geppio_plugin_api::Capability;
use geppio_plugin_api::protocol::DenyReason;
use geppio_plugin_host::Subject;
use geppio_plugin_host::activity::{About, Verdict};
use geppio_plugin_host::grant::Edge;

use super::*;

#[test]
fn undeclared_ungranted_and_advanced_requests_are_refused_before_any_effect() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let provider = lab.install(plugin!("provider"));
        let asker = lab.install(plugin!("asker"));
        let listener = lab.install(plugin!("listener"));
        let mut read = 0;
        lab.start_up();
        lab.later(1_000);
        assert_eq!(
            lab.take_lines(asker, &mut read),
            [
                "memory 32 MiB, persistent false",
                "emit news: denied notDeclared",
                "note: denied notDeclared",
                "whoami: denied noGrant",
            ]
        );
        assert!(lab.lines(listener).is_empty(), "no news reached anyone");
        // The broker refused them, as its activity log records: the requests reached it.
        let provider_ref = installation_of(&plugin!("provider").manifest(), 1)
            .plugin()
            .clone();
        let decisions: Vec<(About, Verdict)> = lab
            .host
            .broker()
            .grants()
            .activity(asker)
            .expect("the asker's activity")
            .decisions()
            .map(|entry| (entry.about.clone(), entry.verdict))
            .collect();
        let edge = |kind, name| About::Edge {
            provider: provider_ref.clone(),
            key: key(kind, name),
        };
        for expected in [
            (
                About::Emit(key(EndpointKind::Event, "news")),
                Verdict::Denied(DenyReason::NotDeclared),
            ),
            (
                edge(EndpointKind::Command, "note"),
                Verdict::Denied(DenyReason::NotDeclared),
            ),
            (
                edge(EndpointKind::Service, "whoami"),
                Verdict::Denied(DenyReason::NoGrant),
            ),
        ] {
            assert!(
                decisions.contains(&expected),
                "{expected:?} in {decisions:?}"
            );
        }
        assert!(
            lab.seen.frames_of("acme.provider").is_empty(),
            "the provider never ran"
        );
        assert_eq!(lab.host.broker().instance_of(provider), None);

        // Advanced capabilities need advanced mode: refused while it is off.
        let give = |capability| Give::Capability {
            capability,
            scope: None,
            lifetime: Lifetime::UntilRevoked,
        };
        assert!(
            lab.host
                .control()
                .give(asker, give(Capability::BudgetMemory))
                .is_err()
        );
        lab.restart(asker);
        assert_eq!(
            lab.take_lines(asker, &mut read)[0],
            "memory 32 MiB, persistent false"
        );

        lab.host.control().set_advanced(asker, true).expect("on");
        for capability in [Capability::BudgetMemory, Capability::BackgroundPersistent] {
            lab.host
                .control()
                .give(asker, give(capability))
                .expect("given");
        }
        lab.restart(asker);
        assert_eq!(
            lab.take_lines(asker, &mut read)[0],
            "memory 64 MiB, persistent true"
        );

        // Turning the mode off takes them away at once: the next instance has neither.
        lab.host.control().set_advanced(asker, false).expect("off");
        lab.restart(asker);
        assert_eq!(
            lab.take_lines(asker, &mut read)[0],
            "memory 32 MiB, persistent false"
        );
        assert_eq!(lab.failures(asker), 0);
    });
}

#[test]
fn an_update_keeps_grants_only_for_what_did_not_change() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let provider = lab.install(plugin!("provider"));
        let first = plugin!("grower");
        let grower = lab.install(first);
        let installation = installation_of(&first.manifest(), 2);
        lab.give_edge(grower, provider, EndpointKind::Service, "whoami");
        let mut read = 0;
        lab.start_up();
        assert_eq!(
            lab.take_lines(grower, &mut read),
            ["whoami: done", "note: denied notDeclared"]
        );

        let update = |lab: &mut Lab, plugin: Plugin| {
            lab.host
                .control()
                .update(
                    grower,
                    installation.clone(),
                    plugin.manifest(),
                    plugin.code.to_vec(),
                )
                .expect("updated");
            lab.drain();
            lab.start_up();
        };
        // A wider set: the unchanged item keeps its grant; the new one has none.
        update(&mut lab, plugin!("grower", "geppio-plugin.v2.json"));
        assert_eq!(
            lab.take_lines(grower, &mut read),
            ["whoami: done", "note: denied noGrant"]
        );
        lab.give_edge(grower, provider, EndpointKind::Command, "note");
        lab.restart(grower);
        assert_eq!(
            lab.take_lines(grower, &mut read),
            ["whoami: done", "note: done"]
        );

        // A changed purpose: that one grant waits for the person, the other still works.
        update(&mut lab, plugin!("grower", "geppio-plugin.v3.json"));
        assert_eq!(
            lab.take_lines(grower, &mut read),
            ["whoami: denied noGrant", "note: done"]
        );
        let subject = Subject::Edge(Edge {
            provider: installation_of(&plugin!("provider").manifest(), 1),
            key: key(EndpointKind::Service, "whoami"),
        });
        lab.host
            .control()
            .confirm(grower, &subject)
            .expect("confirmed");
        lab.restart(grower);
        assert_eq!(
            lab.take_lines(grower, &mut read),
            ["whoami: done", "note: done"]
        );
        assert_eq!(lab.failures(grower), 0);
    });
}
