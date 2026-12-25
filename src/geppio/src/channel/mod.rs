//! The automation channel: a test-only, line-delimited JSON protocol on the application's
//! standard input and output, through which a test runner reads what is on screen and the
//! application state, injects input in-process and captures frames.
//!
//! It exists only in builds with the `automation` feature, which compiles only with debug
//! assertions (the test builds: `target/uitest/` and the optimised `target/perf/`), and
//! starts only with a validated test profile and
//! `GEPPIO_TEST_AUTOMATION=1` ([`profile_for`]). A reader thread reads request lines, bounded
//! by [`protocol::MAX_LINE`], into a queue the UI task awaits; the UI task runs each request
//! on the UI thread and hands the reply to a writer thread. Input goes through the window's
//! own event dispatch, never to the operating system; captures are written only inside the
//! test profile. The measuring commands ([`measure`]) time an input and one draw of the
//! window and report numbers about the own process; wall-clock time is read only there, in
//! the channel's bounded waits and for the first paint ([`paint`]). When the input ends, the
//! application quits. `docs/development/testing.md` documents the protocol;
//! `docs/architecture/security.md` its boundary.
mod input;
pub mod lines;
#[cfg(feature = "automation")]
mod measure;
pub mod paint;
pub mod png;
pub mod protocol;
#[cfg(feature = "automation")]
mod serve;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_input;
mod timing;

use std::path::PathBuf;

#[cfg(feature = "automation")]
pub use serve::start;

use crate::options::Options;

/// The test profile the channel serves, when it may start: the launch asked for it
/// (`GEPPIO_TEST_AUTOMATION=1`) and a validated test profile is in use. `None` otherwise.
pub fn profile_for(options: &Options) -> Option<PathBuf> {
    if options.automation {
        options
            .profile
            .as_ref()
            .map(|profile| profile.path().to_path_buf())
    } else {
        None
    }
}

/// The word of an element's `live`: when assistive technology says it by itself.
fn live_name(live: gpui::accesskit::Live) -> &'static str {
    match live {
        gpui::accesskit::Live::Off => "off",
        gpui::accesskit::Live::Polite => "polite",
        gpui::accesskit::Live::Assertive => "assertive",
    }
}

/// Why the window is not idle: `motion` while the Workbench asks for animation frames, then
/// each feature with an operation in flight, read from the application state.
pub fn busy_reasons(animating: bool, state: &serde_json::Value) -> Vec<&'static str> {
    let mut reasons = Vec::new();
    if animating {
        reasons.push("motion");
    }
    for (key, reason) in [
        ("explorer", "explorer"),
        ("documents", "documents"),
        ("git", "git"),
        ("writes", "writes"),
    ] {
        if state[key]["busy"] == serde_json::Value::Bool(true) {
            reasons.push(reason);
        }
    }
    if matches!(
        state["projectSearch"]["status"].as_str(),
        Some("starting" | "running" | "canceling")
    ) {
        reasons.push("search");
    }
    // Quick Open's list comes from another thread, and its answer is said a moment after the last
    // key: the screen's record changes then.
    if state["quickOpen"]["settling"] == serde_json::Value::Bool(true) {
        reasons.push("quick-open");
    }
    // What the disk holds in a folder that shows is about to be known.
    if state["explorerTree"]["looks"] == serde_json::Value::Bool(true) {
        reasons.push("disk");
    }
    reasons
}
