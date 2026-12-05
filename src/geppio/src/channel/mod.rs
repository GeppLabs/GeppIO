//! The automation channel: a test-only, line-delimited JSON protocol on the application's
//! standard input and output, through which a test runner reads what is on screen and the
//! application state, injects input in-process and captures frames.
//!
//! It exists only in builds with the `automation` feature (`target/uitest/`), and starts only
//! with a validated test profile and `GEPPIO_TEST_AUTOMATION=1` ([`profile_for`]). A reader
//! thread reads request lines, bounded by [`protocol::MAX_LINE`], into a queue the UI task
//! awaits; the UI task runs each request on the UI thread and hands the reply to a writer
//! thread. Input goes through the window's own event dispatch, never to the operating system;
//! captures are written only inside the test profile. When the input ends, the application
//! quits. `docs/development/testing.md` documents the protocol; `docs/architecture/security.md`
//! its boundary.
#[cfg(feature = "automation")]
mod input;
pub mod lines;
pub mod png;
pub mod protocol;
#[cfg(feature = "automation")]
mod serve;
#[cfg(test)]
mod tests;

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
    reasons
}
