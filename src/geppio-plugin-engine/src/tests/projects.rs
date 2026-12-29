//! `geppio.projects`, which a plugin of level 1.1 has: what it asks for goes out as the contract
//! reads it, what is no request never leaves, and its one handler hears that the projects changed.

use std::collections::BTreeSet;

use geppio_plugin_api::ProjectKey;
use geppio_plugin_api::protocol::{Event, METHODS, MethodCall, ToHost};

use super::desk::{Desk, NOTHING, timer};
use super::*;

const CHANGED: ToGuest = ToGuest::Event(Event::Projects);

/// The requests of the start of `source`.
fn requests(source: &str) -> Vec<MethodCall> {
    let started = start_of("1.1", source, DEFAULTS, Vec::new(), Vec::new());
    let requests = started.frames.into_iter().filter_map(|frame| match frame {
        ToHost::Request { call, .. } => Some(call),
        _ => None,
    });
    requests.collect()
}

/// The prelude names by itself what the contract has in its table. What comes to the table is to
/// come here too, or no plugin would have it.
#[test]
fn the_prelude_has_each_method_of_the_projects() {
    let methods = METHODS.iter();
    let methods = methods.filter_map(|spec| spec.name.strip_prefix("projects."));
    let functions: BTreeSet<&str> = methods.chain(["on"]).collect();
    let source = "const { projects } = geppio;
        geppio.log.info(Object.keys(projects).sort().join(' '));
        geppio.log.info(String([projects, ...Object.values(projects)].every(Object.isFrozen)));";
    let started = start_of("1.1", source, DEFAULTS, Vec::new(), Vec::new());
    let functions: Vec<&str> = functions.into_iter().collect();
    assert_eq!(logs(&started.frames), [functions.join(" "), "true".into()]);
}

#[test]
fn what_a_plugin_asks_about_projects_is_as_the_contract_reads_it() {
    let source = r#"
        geppio.projects.list();
        geppio.projects.get("0f".repeat(16));"#;
    let project = ProjectKey::from_bytes([0x0f; 16]);
    let expected = [
        MethodCall::ProjectsList,
        MethodCall::ProjectsGet { project },
    ];
    assert_eq!(requests(source), expected);
}

/// What is no text names no project, and there is one event: each is refused in the plugin.
#[test]
fn what_is_no_request_about_projects_never_leaves() {
    let mut desk = Desk::drawing(
        r#"const why = (error) => geppio.log.info(error.code + " " + error.reason);
        geppio.timer.on("ask", () => {
          for (const project of [undefined, null, 1, {}, "\ud83d"]) {
            geppio.projects.get(project).catch(why);
          }
          for (const [event, handler] of [["changed", null], ["shared", () => {}],
            [undefined, () => {}], ["changed"]]) {
            try { geppio.projects.on(event, handler); } catch (error) { why(error); }
          }
        });"#,
    );
    assert_eq!(desk.deliver(&timer("ask")), ["log invalid params"; 9]);
}

/// It is told that they changed and nothing else. One handler, the last that was given; without one
/// nothing comes of it, and the run goes on, as it does when a handler fails.
#[test]
fn the_last_handler_hears_that_the_projects_changed() {
    let mut desk = Desk::drawing(
        r#"geppio.timer.on("first", () => {
          geppio.projects.on("changed", (...told) => {
            geppio.log.info("first, told " + told.length);
          });
        });
        geppio.timer.on("second", () => {
          geppio.projects.on("changed", () => {
            geppio.projects.list();
            throw new Error("it fails");
          });
        });"#,
    );
    assert_eq!(desk.deliver(&CHANGED), NOTHING);
    assert_eq!(desk.deliver(&timer("first")), NOTHING);
    assert_eq!(desk.deliver(&CHANGED), ["log first, told 0"]);
    assert_eq!(desk.deliver(&timer("second")), NOTHING);
    assert_eq!(desk.deliver(&CHANGED), ["ProjectsList"]);
    assert_eq!(desk.deliver(&CHANGED), ["ProjectsList"]);
}
