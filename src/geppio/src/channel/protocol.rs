//! The automation protocol: one JSON object per line in each direction.
//!
//! A request is `{"id": <integer>, "cmd": "<command>", ...arguments}`; its reply carries the
//! same `id` and either `"ok": <result>` or `"error": {"message": <text>, ...}`. Requests are
//! parsed strictly: an unknown command, a missing or unexpected argument, a value of the
//! wrong type or out of its bounds is an error reply and has no effect. The documentation is
//! in `docs/development/testing.md`, section "Automation channel".
use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value, json};

/// The protocol's name: the first line the application writes, and the marker the release
/// check looks for (`cargo run -p xtask -- check release-binary`).
pub const PROTOCOL: &str = "geppio-automation-v1";

/// The longest request line read, in bytes; a longer line is refused whole.
pub const MAX_LINE: usize = 64 * 1024;
/// The longest automation id.
const MAX_TARGET: usize = 128;
/// The longest key sequence (`press`) and the most keystrokes in it.
const MAX_KEYS: usize = 256;
const MAX_KEYSTROKES: usize = 32;
/// The longest typed text, in characters.
const MAX_TEXT: usize = 4096;
/// The longest capture path, its deepest nesting and the longest name in it.
const MAX_PATH: usize = 200;
const MAX_DEPTH: usize = 4;
const MAX_NAME: usize = 64;
/// The default and the longest wait of `wait_idle`, in milliseconds.
pub const DEFAULT_WAIT_MS: u64 = 10_000;
const MAX_WAIT_MS: u64 = 60_000;

/// A parsed request.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub id: u64,
    pub command: Command,
}

/// What a request asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// The elements on screen.
    Tree,
    /// A primary click at the centre of an element, with modifier keys held.
    Click { target: String, held: Held },
    /// The pointer over the centre of an element.
    Hover(String),
    /// Space-separated keystrokes, each pressed and released (`ctrl-z`, `shift-tab enter`).
    Press(String),
    /// Text typed into the focused element, one keystroke per character.
    Type(String),
    /// The application state.
    State,
    /// A reply once nothing moves and nothing is pending, within `timeout_ms`.
    WaitIdle { timeout_ms: u64 },
    /// A capture of the current frame, written as PNG to a path inside the test profile.
    Capture(String),
    /// Closes the application.
    Quit,
}

/// The modifier keys held during a click (`"modifiers": "ctrl"`, `"ctrl-shift"`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub control: bool,
    pub shift: bool,
    pub alt: bool,
}

/// A request that could not be read; `id` when the line had a usable one.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub id: Option<u64>,
    pub message: String,
}

impl Refusal {
    fn new(id: Option<u64>, message: impl Into<String>) -> Self {
        Self {
            id,
            message: message.into(),
        }
    }
}

/// Reads one request line.
pub fn parse(line: &str) -> Result<Request, Refusal> {
    let value: Value = serde_json::from_str(line)
        .map_err(|_| Refusal::new(None, "the line is not a JSON object"))?;
    let Value::Object(fields) = value else {
        return Err(Refusal::new(None, "the line is not a JSON object"));
    };
    let id = fields
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| Refusal::new(None, "`id` must be a non-negative integer"))?;
    let refuse = |message: String| Refusal::new(Some(id), message);
    let cmd = fields
        .get("cmd")
        .and_then(Value::as_str)
        .ok_or_else(|| refuse("`cmd` must be a string".into()))?;
    let (command, arguments): (Command, &[&str]) = match cmd {
        "tree" => (Command::Tree, &[]),
        "state" => (Command::State, &[]),
        "quit" => (Command::Quit, &[]),
        "click" => (
            Command::Click {
                target: target(&fields).map_err(refuse)?,
                held: held(&fields).map_err(refuse)?,
            },
            &["target", "modifiers"],
        ),
        "hover" => (
            Command::Hover(target(&fields).map_err(refuse)?),
            &["target"],
        ),
        "press" => (Command::Press(keys(&fields).map_err(refuse)?), &["keys"]),
        "type" => (Command::Type(text(&fields).map_err(refuse)?), &["text"]),
        "wait_idle" => (
            Command::WaitIdle {
                timeout_ms: timeout(&fields).map_err(refuse)?,
            },
            &["timeout_ms"],
        ),
        "capture" => (Command::Capture(path(&fields).map_err(refuse)?), &["path"]),
        other => return Err(refuse(format!("unknown command `{}`", clip(other)))),
    };
    if let Some(extra) = fields
        .keys()
        .find(|key| !matches!(key.as_str(), "id" | "cmd") && !arguments.contains(&key.as_str()))
    {
        return Err(refuse(format!(
            "`{cmd}` takes no argument `{}`",
            clip(extra)
        )));
    }
    Ok(Request { id, command })
}

/// At most 40 characters of untrusted text, for an error message.
fn clip(text: &str) -> String {
    text.chars().take(40).collect()
}

fn string<'a>(fields: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    fields
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("`{key}` must be a string"))
}

fn target(fields: &Map<String, Value>) -> Result<String, String> {
    let target = string(fields, "target")?;
    if target.len() > MAX_TARGET || !geppui::automation::well_formed(target) {
        return Err("`target` must be an automation id such as `edit-undo`".into());
    }
    Ok(target.to_owned())
}

/// The optional `modifiers` of a click: `ctrl`, `shift` and `alt`, each at most once,
/// joined by `-`.
fn held(fields: &Map<String, Value>) -> Result<Held, String> {
    let Some(value) = fields.get("modifiers") else {
        return Ok(Held::default());
    };
    let refuse = || "`modifiers` must be `ctrl`, `shift` or `alt`, joined by `-`".to_owned();
    let text = value.as_str().ok_or_else(refuse)?;
    let mut held = Held::default();
    for name in text.split('-') {
        let key = match name {
            "ctrl" => &mut held.control,
            "shift" => &mut held.shift,
            "alt" => &mut held.alt,
            _ => return Err(refuse()),
        };
        if *key {
            return Err(refuse());
        }
        *key = true;
    }
    Ok(held)
}

fn keys(fields: &Map<String, Value>) -> Result<String, String> {
    let keys = string(fields, "keys")?;
    let count = keys.split_whitespace().count();
    let printable = keys.chars().all(|c| c == ' ' || c.is_ascii_graphic());
    if keys.len() > MAX_KEYS || count == 0 || count > MAX_KEYSTROKES || !printable {
        return Err(format!(
            "`keys` must be 1 to {MAX_KEYSTROKES} keystrokes such as `ctrl-z`"
        ));
    }
    Ok(keys.to_owned())
}

fn text(fields: &Map<String, Value>) -> Result<String, String> {
    let text = string(fields, "text")?;
    if text.is_empty() || text.chars().count() > MAX_TEXT || text.chars().any(char::is_control) {
        return Err(format!(
            "`text` must be 1 to {MAX_TEXT} characters without control characters"
        ));
    }
    Ok(text.to_owned())
}

fn timeout(fields: &Map<String, Value>) -> Result<u64, String> {
    match fields.get("timeout_ms") {
        None => Ok(DEFAULT_WAIT_MS),
        Some(value) => value
            .as_u64()
            .filter(|ms| (1..=MAX_WAIT_MS).contains(ms))
            .ok_or_else(|| format!("`timeout_ms` must be 1 to {MAX_WAIT_MS}")),
    }
}

fn path(fields: &Map<String, Value>) -> Result<String, String> {
    let path = string(fields, "path")?;
    capture_path(Path::new("."), path)?;
    Ok(path.to_owned())
}

/// Where a capture named `relative` goes inside `profile`: a relative path of at most
/// [`MAX_DEPTH`] plain names of `[A-Za-z0-9_-]` (the last one ending in `.png`), separated by
/// `/`. Anything else (absolute paths, drives, `.` or `..`, other characters, alternate
/// streams, device names such as `nul.png`) is refused, so the result never leaves the profile
/// lexically. The caller also
/// refuses links and junctions on disk ([`super::capture`]).
pub fn capture_path(profile: &Path, relative: &str) -> Result<PathBuf, String> {
    let refuse = || {
        "`path` must be a relative `name/name.png` path of letters, digits, `-` and `_` \
         inside the test profile"
            .to_owned()
    };
    if relative.is_empty() || relative.len() > MAX_PATH {
        return Err(refuse());
    }
    let parts: Vec<&str> = relative.split('/').collect();
    if parts.len() > MAX_DEPTH {
        return Err(refuse());
    }
    let last = parts.len() - 1;
    let mut path = profile.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        let stem = if i == last {
            part.strip_suffix(".png").ok_or_else(refuse)?
        } else {
            part
        };
        let plain = !stem.is_empty()
            && stem.len() <= MAX_NAME
            && stem
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !plain
            || device_name(stem)
            || !matches!(
                Path::new(part).components().next(),
                Some(Component::Normal(_))
            )
        {
            return Err(refuse());
        }
        path.push(part);
    }
    Ok(path)
}

/// Whether `name` is one of the system's device names (`CON`, `PRN`, `AUX`, `NUL`, `COM0`-`COM9`,
/// `LPT0`-`LPT9`, any case), which name a device rather than a file even with an extension.
fn device_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit())
}

/// The first line the application writes once the channel serves requests.
pub fn ready() -> String {
    json!({ "protocol": PROTOCOL, "ready": true }).to_string()
}

/// A successful reply.
pub fn ok(id: u64, result: Value) -> String {
    json!({ "id": id, "ok": result }).to_string()
}

/// An error reply; `details` adds fields to the error object (such as `ids`).
pub fn error(id: Option<u64>, message: &str, details: Option<Value>) -> String {
    let mut error = json!({ "message": message });
    if let (Some(Value::Object(extra)), Value::Object(error)) = (details, &mut error) {
        error.extend(extra);
    }
    json!({ "id": id, "error": error }).to_string()
}
