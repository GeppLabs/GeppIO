//! [`Channel`]: the strict reader of one instance's frames. A new instance is a new channel:
//! ids restart at 1.
//!
//! A frame is read in this order, stopping at the first failure; steps 1 to 6 end the
//! instance ([`FrameProblem`]), steps 7 to 10 refuse the request with a reply
//! ([`Received::Refused`]), step 11 fails the call a reply answers
//! ([`Received::ReplyTooLarge`]):
//!
//! 1. at most [`limits::FRAME_BYTES`] ([`Channel::admit`] before reading it);
//! 2. UTF-8, no byte-order mark, one JSON object and nothing after it;
//! 3. no repeated key (escapes decoded) at any depth, at most 40 levels and 65,536 values;
//! 4. strings of Unicode scalar values (an escaped lone surrogate is refused), finite numbers;
//! 5. a `type` an instance sends, exactly that frame's members with their types, ids integers
//!    from 1 to 2^53 - 1 written as integers, texts within their lengths, a reply's value
//!    within the depth of a plugin value and its error only `failed`, `unavailable` or
//!    `tooLarge`;
//! 6. the sequence: request ids follow one another from 1, a reply names a call the host
//!    issued, a cancel names a request sent, the numbers of the deliveries whose requests wait
//!    follow one another from 1, at most [`limits::HELD_OPEN`] of them open, and a request and a
//!    `freed` name an open one, `started` or `startFailed` once, before any reply, nothing after
//!    `startFailed`;
//! 7. a request's method, known at the plugin's level (`invalid`/`method`);
//! 8. its params, exactly the method's record (`invalid`/`params` and the member);
//! 9. each plugin value within [`limits::VALUE_DEPTH`] levels (`invalid`/`params`);
//! 10. each plugin value, as the host encodes it, within [`limits::VALUE_BYTES`], and one for
//!     another plugin within [`limits::VALUE_WEIGHT`] too (`budgetExceeded`/`messageSize`);
//! 11. a reply's value within the same two, or `tooLarge` in its place, which says that the
//!     prelude found so and did not send it.
//!
//! **The tree of a `ui.render` comes after all of it** (`invalid`/`params`, at its place in the
//! tree): [`Channel::open`] leaves it unread ([`Render`]) for the broker, which reads it once the
//! surface may be drawn, so a tree nobody may draw costs its frame and no more.
//! [`Channel::receive`] reads it at once, for a test's host.
//!
//! The host never relies on the prelude's own checks: everything is enforced on the frame.
//!
//! Every request read here counts for the pace of its plugin, one refused here included.

use alloc::boxed::Box;
use alloc::collections::BTreeSet;
use alloc::string::String;
use core::fmt;

use geppio_format::Document;
use serde_json::{Map, Value};

use super::decode::json;
use super::fields::{exactly, id, member, object, string, text};
use super::method::{self, Asked, Method, MethodCall};
use super::reply::{GuestError, InvalidReason, ReplyError};
use super::{CallId, FRAME_LIMITS, HeldId, LogLevel, RequestId, ToHost, frame_problem, ui};
use crate::error::{FrameProblem, ViewProblem};
use crate::id::SurfaceName;
use crate::level::ApiLevel;
use crate::limits;
use crate::view::Tree;

/// Whether a frame of a length may be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    /// Read it with [`Channel::open`].
    Accepted,
    /// Not read: the prelude rejects the request with `budgetExceeded`/`messageSize`.
    TooLarge,
}

/// A frame a [`Channel`] read and accepted: the only form in which a frame of an instance
/// reaches the broker. Only the channel builds one.
#[derive(Debug, PartialEq)]
pub struct GuestFrame(ToHost);

impl GuestFrame {
    /// The frame.
    pub fn frame(&self) -> &ToHost {
        &self.0
    }

    /// The frame, taken out.
    pub fn into_frame(self) -> ToHost {
        self.0
    }
}

/// What a frame from an instance is.
#[derive(Debug, PartialEq)]
pub enum Received {
    /// A frame to act on.
    Frame(GuestFrame),
    /// A request refused before any effect: the host replies with `error`.
    Refused {
        /// The request's id.
        id: RequestId,
        /// The delivery it was made in, when it was held back there.
        held: Option<HeldId>,
        /// The error to reply with.
        error: ReplyError,
        /// For a tree, what is wrong at the place the error names. The reply does not say it: it
        /// goes to the plugin's own log, for its author.
        problem: Option<ViewProblem>,
    },
    /// A provider's reply whose value is larger, as the host encodes it, than
    /// [`limits::VALUE_BYTES`], or weighs more than [`limits::VALUE_WEIGHT`]; or one that says so
    /// itself (`tooLarge`). Not an error of the instance: it continues.
    ///
    /// - The caller's request is answered `budgetExceeded`/`messageSize`, exactly as if its
    ///   own value had been too large; it never receives any part of the value.
    /// - The provider's call `id` is answered, as after any reply: it is no longer pending
    ///   and a later reply to it is the broker's to drop. The provider observes nothing, since
    ///   no frame acknowledges a reply; for the broker and the plugin's own log the call
    ///   failed, as if the provider had answered `failed` without a message.
    ReplyTooLarge {
        /// The call answered.
        id: CallId,
    },
}

/// What a frame from an instance is, the tree of a `ui.render` not read yet.
#[derive(Debug, PartialEq)]
pub enum Opened {
    /// Any other frame, read whole.
    Read(Received),
    /// A `ui.render` whose members are its method's.
    Render(Render),
}

/// A `ui.render` whose tree is not read yet: the broker decides about the request first.
#[derive(PartialEq)]
pub struct Render {
    id: RequestId,
    held: Option<HeldId>,
    surface: SurfaceName,
    /// The whole frame, which holds the tree.
    frame: Document,
    level: ApiLevel,
}

impl Render {
    /// The request's id.
    pub fn id(&self) -> RequestId {
        self.id
    }

    /// The delivery it was made in, when it was held back there.
    pub fn held(&self) -> Option<HeldId> {
        self.held
    }

    /// The surface to draw in, a name of its grammar: whether the plugin has it is the broker's
    /// to say.
    pub fn surface(&self) -> &SurfaceName {
        &self.surface
    }

    /// Reads the tree, at the channel's level. The error is what the plugin is answered and, for
    /// its author, what is wrong at the place the answer names ([`Received::Refused`]).
    pub fn tree(&self) -> Result<Tree, (ReplyError, Option<ViewProblem>)> {
        let tree = self.frame.value().pointer("/params/tree");
        ui::tree(tree.unwrap_or(&Value::Null), self.level)
    }

    fn read(self) -> Received {
        let (id, held) = (self.id, self.held);
        match self.tree() {
            Ok(tree) => {
                let call = MethodCall::UiRender {
                    surface: self.surface,
                    tree: Box::new(tree),
                };
                Received::Frame(GuestFrame(ToHost::Request { id, held, call }))
            }
            Err((error, problem)) => Received::Refused {
                id,
                held,
                error,
                problem,
            },
        }
    }
}

/// Without what the plugin drew.
impl fmt::Debug for Render {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Render")
            .field("id", &self.id)
            .field("surface", &self.surface)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Start {
    Waiting,
    Started,
    Failed,
}

/// The reader of one instance's frames: its level, the last request id it received, the last
/// call id the host issued, the deliveries whose requests wait, whether its module started, and
/// whether it ended. Not `Clone`: one
/// instance has one sequence. After any [`FrameProblem`] the channel is dead: every later
/// [`Channel::open`] is [`FrameProblem::Order`] and [`Channel::next_call_id`] is `None`.
#[derive(Debug)]
pub struct Channel {
    level: ApiLevel,
    last_request: u64,
    pub(super) last_call: u64,
    /// The last number of a delivery whose requests wait, and those that are open.
    last_held: u64,
    held: BTreeSet<HeldId>,
    start: Start,
    dead: bool,
}

/// A request's id, the delivery it was made in when it was held back there, and what it asks.
type Asking = (RequestId, Option<HeldId>, Result<Asked, ReplyError>);

impl Channel {
    /// A new instance's channel, for a plugin at `level`.
    pub fn new(level: ApiLevel) -> Channel {
        Channel {
            level,
            last_request: 0,
            last_call: 0,
            last_held: 0,
            held: BTreeSet::new(),
            start: Start::Waiting,
            dead: false,
        }
    }

    /// The plugin's level.
    pub fn level(&self) -> ApiLevel {
        self.level
    }

    /// Whether the instance sent `started`.
    pub fn started(&self) -> bool {
        self.start == Start::Started
    }

    /// Whether a frame ended the instance: nothing more is read on this channel.
    pub fn dead(&self) -> bool {
        self.dead
    }

    /// Whether a frame of `len` bytes may be read.
    pub fn admit(&self, len: usize) -> Admission {
        if len <= limits::FRAME_BYTES {
            Admission::Accepted
        } else {
            Admission::TooLarge
        }
    }

    /// The id of the next call the host delivers to this instance; `None` once 2^53 - 1 calls
    /// were issued (the broker then ends the instance) or once the channel is dead.
    pub fn next_call_id(&mut self) -> Option<CallId> {
        if self.dead {
            return None;
        }
        let next = CallId::new(self.last_call + 1)?;
        self.last_call = next.get();
        Some(next)
    }

    /// Reads one frame the instance sent, the tree of a `ui.render` included. `Err` ends the
    /// instance: nothing in the frame takes effect, and the channel is dead.
    pub fn receive(&mut self, bytes: &[u8]) -> Result<Received, FrameProblem> {
        Ok(match self.open(bytes)? {
            Opened::Read(received) => received,
            Opened::Render(render) => render.read(),
        })
    }

    /// [`Channel::receive`], but for the tree of a `ui.render`, which is left unread.
    pub fn open(&mut self, bytes: &[u8]) -> Result<Opened, FrameProblem> {
        if self.dead {
            return Err(FrameProblem::Order);
        }
        let opened = self.read(bytes);
        if opened.is_err() {
            self.dead = true;
        }
        opened
    }

    fn read(&mut self, bytes: &[u8]) -> Result<Opened, FrameProblem> {
        if self.start == Start::Failed {
            return Err(FrameProblem::Order);
        }
        if bytes.len() > limits::FRAME_BYTES {
            return Err(FrameProblem::TooLarge);
        }
        let source = core::str::from_utf8(bytes).map_err(|_| FrameProblem::NotUtf8)?;
        if source.starts_with('\u{feff}') {
            return Err(FrameProblem::Syntax);
        }
        let document = geppio_format::parse_with(source, FRAME_LIMITS).map_err(frame_problem)?;
        let frame = document
            .value()
            .as_object()
            .ok_or(FrameProblem::NotObject)?;
        let kind = frame
            .get("type")
            .and_then(Value::as_str)
            .ok_or(FrameProblem::Shape)?;
        let accepted = |frame: ToHost| Ok(Opened::Read(Received::Frame(GuestFrame(frame))));
        match kind {
            "request" => {
                let (id, held, asked) = self.request(frame)?;
                match asked {
                    Ok(Asked::Call(call)) => accepted(ToHost::Request { id, held, call }),
                    Ok(Asked::Render(surface)) => Ok(Opened::Render(Render {
                        id,
                        held,
                        surface,
                        frame: document,
                        level: self.level,
                    })),
                    Err(error) => Ok(Opened::Read(Received::Refused {
                        id,
                        held,
                        error,
                        problem: None,
                    })),
                }
            }
            "reply" => self.reply(frame).map(Opened::Read),
            "cancel" => {
                exactly(frame, &["type", "id"], &[])?;
                let id = id(member(frame, "id")?)?;
                if id > self.last_request {
                    return Err(FrameProblem::Sequence);
                }
                accepted(ToHost::Cancel(RequestId(id)))
            }
            "held" => {
                exactly(frame, &["type", "id"], &[])?;
                let id = HeldId(id(member(frame, "id")?)?);
                self.hold(id)?;
                accepted(ToHost::Held(id))
            }
            "freed" => {
                exactly(frame, &["type", "id"], &[])?;
                let id = HeldId(id(member(frame, "id")?)?);
                if !self.held.remove(&id) {
                    return Err(FrameProblem::Sequence);
                }
                accepted(ToHost::Freed(id))
            }
            "log" => {
                exactly(frame, &["type", "level", "message"], &[])?;
                let level =
                    LogLevel::parse(string(member(frame, "level")?)?).ok_or(FrameProblem::Shape)?;
                let message = text(member(frame, "message")?, limits::LOG_UNITS)?;
                accepted(ToHost::Log { level, message })
            }
            "started" => {
                exactly(frame, &["type"], &[])?;
                self.begin(Start::Started)?;
                accepted(ToHost::Started)
            }
            "startFailed" => {
                exactly(frame, &["type", "message"], &[])?;
                let message = text(member(frame, "message")?, limits::START_FAILED_UNITS)?;
                self.begin(Start::Failed)?;
                accepted(ToHost::StartFailed(message))
            }
            _ => Err(FrameProblem::UnknownType),
        }
    }

    fn begin(&mut self, start: Start) -> Result<(), FrameProblem> {
        if self.start != Start::Waiting {
            return Err(FrameProblem::Order);
        }
        self.start = start;
        Ok(())
    }

    /// Requests of the delivery `id` wait: one that is open, or the next.
    fn hold(&mut self, id: HeldId) -> Result<(), FrameProblem> {
        if self.held.contains(&id) {
            return Ok(());
        }
        if id.0 != self.last_held + 1 || self.held.len() >= limits::HELD_OPEN {
            return Err(FrameProblem::Sequence);
        }
        self.last_held = id.0;
        self.held.insert(id);
        Ok(())
    }

    /// The request in `frame`. Its id counts whatever becomes of it.
    fn request(&mut self, frame: &Map<String, Value>) -> Result<Asking, FrameProblem> {
        exactly(frame, &["type", "id", "method", "params"], &["held"])?;
        let held = frame.get("held").map(id).transpose()?.map(HeldId);
        let id = id(member(frame, "id")?)?;
        let name = string(member(frame, "method")?)?;
        let params = object(member(frame, "params")?)?;
        if id != self.last_request + 1 || held.is_some_and(|held| !self.held.contains(&held)) {
            return Err(FrameProblem::Sequence);
        }
        self.last_request = id;
        let asked = match Method::lookup(name, self.level) {
            Some(method) => method::read(method, params, self.level),
            None => Err(ReplyError::Invalid {
                reason: InvalidReason::Method,
                field: None,
            }),
        };
        Ok((RequestId(id), held, asked))
    }

    fn reply(&mut self, frame: &Map<String, Value>) -> Result<Received, FrameProblem> {
        let outcome = match (frame.get("result"), frame.get("error")) {
            (Some(result), None) => {
                exactly(frame, &["type", "id", "result"], &[])?;
                let id = id(member(frame, "id")?)?;
                let value = json(result)?;
                (id, method::for_another(&value).then_some(Ok(value)))
            }
            (None, Some(error)) => {
                exactly(frame, &["type", "id", "error"], &[])?;
                let id = id(member(frame, "id")?)?;
                match guest_error(error)? {
                    Some(error) => (id, Some(Err(error))),
                    None => (id, None),
                }
            }
            _ => return Err(FrameProblem::Shape),
        };
        if self.start != Start::Started {
            return Err(FrameProblem::Order);
        }
        let (id, outcome) = outcome;
        if id > self.last_call {
            return Err(FrameProblem::Sequence);
        }
        let id = CallId(id);
        Ok(match outcome {
            Some(outcome) => Received::Frame(GuestFrame(ToHost::Reply { id, outcome })),
            None => Received::ReplyTooLarge { id },
        })
    }
}

/// A provider's error: `{"code": "failed"}` with an optional message, or
/// `{"code": "unavailable"}`; `None` for `{"code": "tooLarge"}`, which stands for a value too
/// large. Any other code (a decision of the host) ends the instance.
fn guest_error(value: &Value) -> Result<Option<GuestError>, FrameProblem> {
    let error = object(value)?;
    match string(member(error, "code")?)? {
        "failed" => {
            exactly(error, &["code"], &["message"])?;
            let message = match error.get("message") {
                Some(message) => Some(text(message, limits::FAILED_UNITS)?),
                None => None,
            };
            Ok(Some(GuestError::Failed { message }))
        }
        "unavailable" => {
            exactly(error, &["code"], &[])?;
            Ok(Some(GuestError::Unavailable))
        }
        "tooLarge" => {
            exactly(error, &["code"], &[])?;
            Ok(None)
        }
        _ => Err(FrameProblem::Shape),
    }
}
