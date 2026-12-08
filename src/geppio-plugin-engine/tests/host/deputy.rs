//! The deputy and the outsider (`plugins/vault`, `plugins/deputy`, `plugins/outsider`): the
//! outsider asks the deputy, which reads the vault's protected endpoint. That chained call is
//! refused unless every plugin of the chain holds its own grant: also when the deputy answers
//! first and calls in the same turn, and after the outsider gave up waiting (a timeout keeps
//! it in the chain of the deputy still working for it). Handles that cross between plugins
//! are only data, and the `geppio` global lists no plugin. The slow provider
//! (`plugins/slowpoke`, `plugins/waiter`): a call revoked while the provider works ends at once
//! for the caller, the provider's late answer is dropped, and nobody fails.

use geppio_plugin_host::Subject;
use geppio_plugin_host::grant::Edge;

use super::*;

struct Trio {
    lab: Lab,
    vault: InstallationId,
    deputy: InstallationId,
    outsider: InstallationId,
}

/// The three installed, the deputy granted the vault's read and the outsider the deputy's
/// relay; the outsider also its own grant for the vault's read when `own` says so. The outsider
/// has started, waited for its held call to time out, and the deputy's timer has fired.
fn trio(own: bool) -> Trio {
    let mut lab = Lab::new();
    let vault = lab.install(plugin!("vault"));
    let deputy = lab.install(plugin!("deputy"));
    let outsider = lab.install(plugin!("outsider"));
    lab.give_edge(deputy, vault, EndpointKind::Service, "vault.read");
    lab.give_edge(outsider, deputy, EndpointKind::Service, "relay");
    if own {
        lab.give_edge(outsider, vault, EndpointKind::Service, "vault.read");
    }
    lab.start_up();
    lab.later(100);
    lab.later(900);
    Trio {
        lab,
        vault,
        deputy,
        outsider,
    }
}

const CHAIN: &str = "denied chain";

#[test]
fn a_chained_call_to_a_protected_endpoint_needs_every_plugins_own_grant() {
    on_host_thread(|| {
        let Trio {
            lab,
            vault,
            deputy,
            outsider,
        } = trio(false);
        let said = lab.lines(outsider);
        assert_eq!(said[0], format!(r#"await: "{CHAIN}""#));
        assert_eq!(said[1], r#"answer then call: "answered""#);
        assert_eq!(said[2], "hold: timeout undefined");
        assert_eq!(
            lab.lines(deputy),
            [
                format!("await: {CHAIN}"),
                format!("after answering: {CHAIN}"),
                format!("held: {CHAIN}"),
            ],
            "refused while handling the call, after answering it, and after its caller timed out"
        );
        assert!(lab.lines(vault).is_empty());
        assert!(
            lab.seen.frames_of("acme.vault").is_empty(),
            "the vault never ran"
        );

        // The deputy answered first, then called, in one turn.
        let frames = lab.seen.frames_of("acme.deputy");
        let answered = frames
            .iter()
            .position(|f| f.text().contains(r#""result":"answered""#))
            .expect("the answer");
        let call = frames[answered..]
            .iter()
            .find(|f| f.text().contains("vault.read"))
            .expect("the call after it");
        assert_eq!(call.turn, frames[answered].turn, "the same turn");
        for installation in [vault, deputy, outsider] {
            assert_eq!(lab.failures(installation), 0);
        }
    });
}

#[test]
fn with_every_plugins_own_grant_the_chained_call_goes_through() {
    on_host_thread(|| {
        let Trio {
            lab,
            vault,
            deputy,
            outsider,
        } = trio(true);
        assert_eq!(lab.lines(outsider)[0], r#"await: "the treasure""#);
        assert_eq!(
            lab.lines(deputy),
            [
                "await: the treasure",
                "after answering: the treasure",
                "held: the treasure"
            ]
        );
        assert_eq!(lab.lines(vault), vec!["read by acme.deputy"; 4]);
    });
}

#[test]
fn handles_from_another_plugin_mean_nothing_and_no_plugin_is_listed() {
    on_host_thread(|| {
        let Trio { lab, outsider, .. } = trio(false);
        let said = lab.lines(outsider);
        assert_eq!(
            said[3],
            r#"leak: {"info":{"caller":{"id":"acme.outsider","publisher":"local"},"cancelled":false},"pending":{}}"#,
            "the deputy's handles arrive as plain data"
        );
        assert_eq!(said[4], "cancel the leaked request: false");
        assert_eq!(said[5], "cancel the leaked details: false");
        let global = said[6]
            .strip_prefix("global: ")
            .expect("the global's names");
        let (instance, api): (Vec<&str>, Vec<&str>) = global
            .split(' ')
            .partition(|name| name.starts_with("instance."));
        assert_eq!(
            api,
            [
                "cancel",
                "endpoints.call",
                "endpoints.emit",
                "endpoints.handle",
                "endpoints.on",
                "log.debug",
                "log.error",
                "log.info",
                "log.warn",
                "storage.delete",
                "storage.get",
                "storage.keys",
                "storage.set",
                "timer.clear",
                "timer.on",
                "timer.set",
            ],
            "nothing that lists plugins or takes another plugin's ids"
        );
        for name in instance {
            assert!(
                name.starts_with("instance.budgets.")
                    || [
                        "instance.locale",
                        "instance.persistent",
                        "instance.plugin.id",
                        "instance.plugin.publisher",
                        "instance.reason",
                    ]
                    .contains(&name),
                "{name}"
            );
        }
    });
}

#[test]
fn a_call_revoked_mid_way_ends_for_its_caller_and_the_late_answer_is_dropped() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let slowpoke_plugin = plugin!("slowpoke");
        let slowpoke = lab.install(slowpoke_plugin);
        let waiter = lab.install(plugin!("waiter"));
        lab.give_edge(waiter, slowpoke, EndpointKind::Service, "slow");
        lab.start_up();
        assert_eq!(lab.lines(slowpoke), ["asked by acme.waiter"]);
        assert!(lab.lines(waiter).is_empty(), "still waiting");

        let edge = Edge {
            provider: installation_of(&slowpoke_plugin.manifest(), 1),
            key: key(EndpointKind::Service, "slow"),
        };
        lab.host
            .control()
            .revoke(waiter, &Subject::Edge(edge))
            .expect("revoked");
        lab.drain();
        assert_eq!(lab.lines(waiter), ["error: revoked undefined"]);

        lab.later(1_000);
        assert_eq!(
            lab.lines(slowpoke),
            ["asked by acme.waiter", "answering late, cancelled: true"]
        );
        assert_eq!(lab.lines(waiter), ["error: revoked undefined"], "dropped");
        assert!(lab.host.broker().instance_of(slowpoke).is_some());
        assert!(lab.ends(slowpoke).is_empty() && lab.ends(waiter).is_empty());
    });
}
