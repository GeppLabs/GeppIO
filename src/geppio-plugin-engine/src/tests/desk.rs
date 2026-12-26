//! A plugin whose host is the test ([`Desk`]): it sees what each delivery sends, in words, and
//! answers when it likes and in the order it likes, so it can look at the pace of the requests
//! and at the order of what goes out (`pacer` in the module's `prelude.js`).

use std::collections::BTreeMap;
use std::time::Instant;

use geppio_plugin_api::budget::{CAPS, DEFAULTS};
use geppio_plugin_api::protocol::{Call, Consumed, Event, GuestError, MethodCall, RequestId};
use geppio_plugin_api::{CallKind, EndpointKind, EndpointVersion, Json, Name, ReplyError};
use geppio_plugin_host::{PluginRuntime, Turn, TurnEnd};

use super::*;

/// How many requests await their answer at once, calls to other plugins apart (the prelude's
/// numbers, which `the_numbers_of_the_pace_fit_what_the_host_takes` reads).
pub(super) const ASKED: usize = 16;
pub(super) const CALLED: usize = 32;

/// Nothing that a delivery said.
pub(super) const NOTHING: [&str; 0] = [];

/// What the prelude has as the constant `name`, as it is written there.
pub(super) fn constant(name: &str) -> &'static str {
    const PRELUDE: &str = include_str!("../../module/guest/src/prelude.js");
    let (_, after) = PRELUDE
        .split_once(&format!("const {name} = "))
        .expect("the prelude has it");
    let (value, _) = after.split_once(';').expect("a statement");
    value
}

/// The number that the prelude has as `name`.
pub(super) fn number(name: &str) -> usize {
    constant(name).parse().expect("a number")
}

/// A plugin whose handlers of `x.get` all wait for one gate, which its timer `open` opens; those
/// called afterwards wait for the next one.
pub(super) const JOINED: &str = r"
    let gate, open;
    const shut = () => { gate = new Promise((resolve) => { open = resolve; }); };
    shut();
    geppio.timer.on('open', () => { open(); shut(); });
    geppio.endpoints.handle({ kind: 'service', name: 'x.get', version: 1 }, () => gate);
";

/// The event of the timer `name`.
pub(super) fn timer(name: &str) -> ToGuest {
    let name = Name::parse(name).expect("a timer's name");
    ToGuest::Event(Event::Timer { name })
}

/// What opens the gate of [`JOINED`].
pub(super) fn open_the_gate() -> ToGuest {
    timer("open")
}

/// The endpoint `name`, version 1, of `kind`.
fn endpoint(kind: EndpointKind, name: &str) -> EndpointKey {
    EndpointKey {
        kind,
        name: Name::parse_endpoint(name).expect("an endpoint's name"),
        version: EndpointVersion::new(1).expect("a version"),
    }
}

/// The plugin whose event `feed.news` the desk's plugin consumes, and which calls it.
fn feed() -> PluginRef {
    PluginRef {
        publisher: Publisher::Local,
        id: PluginId::parse("acme.feed").expect("id"),
    }
}

/// The event `feed.news`.
pub(super) fn news() -> ToGuest {
    let key = endpoint(EndpointKind::Event, "feed.news");
    ToGuest::Event(Event::Endpoint {
        provider: feed(),
        name: key.name,
        version: key.version,
        payload: Json::null(),
        dropped: 0,
    })
}

/// What `frame` says, in a few words: a request of the storage is its key, and one held back has
/// the number of the delivery it was made in after it.
fn said(frame: &ToHost) -> String {
    match frame {
        ToHost::Request { held, call, .. } => {
            let what = match call {
                MethodCall::StorageGet { key } | MethodCall::StorageSet { key, .. } => {
                    key.as_str().to_owned()
                }
                call => format!("{:?}", call.method()),
            };
            match held {
                Some(held) => format!("{what} ({})", held.get()),
                None => what,
            }
        }
        ToHost::Held(id) => format!("held {}", id.get()),
        ToHost::Freed(id) => format!("freed {}", id.get()),
        ToHost::Cancel(id) => format!("cancel {}", id.get()),
        ToHost::Reply { id, outcome } => {
            let answer = match outcome {
                Ok(value) => value.encode(),
                Err(GuestError::Failed { message }) => {
                    format!("failed, {}", message.as_ref().map_or("", |m| m.raw()))
                }
                Err(GuestError::Unavailable) => "unavailable".to_owned(),
            };
            format!("reply {}: {answer}", id.get())
        }
        ToHost::Log { message, .. } => format!("log {}", message.raw()),
        ToHost::Started => "started".to_owned(),
        other => format!("{other:?}"),
    }
}

/// A plugin whose host is the test.
pub(super) struct Desk {
    pub(super) plugin: Started,
    /// What its start said.
    pub(super) start: Vec<String>,
    /// The requests that await their answer, by id, each as [`said`] says it.
    pub(super) open: BTreeMap<u64, String>,
    /// The id of its last request.
    pub(super) last: u64,
}

impl Desk {
    /// A plugin running `source`, which exposes the service `x.get` and consumes `feed.news`.
    pub(super) fn new(source: &str) -> Desk {
        Desk::with(source, DEFAULTS)
    }

    /// The same with the most time a manifest may ask for, so that a slow machine ends nothing.
    pub(super) fn patient(source: &str) -> Desk {
        let budgets = Budgets::new(DEFAULTS.memory_mib(), CAPS.event_ms()).expect("budgets");
        Desk::with(source, budgets)
    }

    /// A plugin that may draw: the same of the level that has `geppio.ui`.
    pub(super) fn drawing(source: &str) -> Desk {
        Desk::of("1.1", source, DEFAULTS)
    }

    fn with(source: &str, budgets: Budgets) -> Desk {
        Desk::of(FIRST_LEVEL, source, budgets)
    }

    fn of(level: &str, source: &str, budgets: Budgets) -> Desk {
        let exposes = vec![endpoint(EndpointKind::Service, "x.get")];
        let consumes = vec![Consumed {
            provider: feed(),
            key: endpoint(EndpointKind::Event, "feed.news"),
        }];
        let mut plugin = start_of(level, source, budgets, exposes, consumes);
        assert!(
            matches!(plugin.end, TurnEnd::Settled { .. }),
            "{:?}",
            plugin.end
        );
        let first = std::mem::take(&mut plugin.frames);
        let mut desk = Desk {
            plugin,
            start: Vec::new(),
            open: BTreeMap::new(),
            last: 0,
        };
        desk.start = first.iter().map(|frame| desk.note(frame)).collect();
        desk
    }

    /// Keeps count of what `frame` asks or gives up; what it says.
    fn note(&mut self, frame: &ToHost) -> String {
        match frame {
            ToHost::Request { id, .. } => {
                self.last += 1;
                assert_eq!(id.get(), self.last, "the ids follow one another");
                self.open.insert(self.last, said(frame));
            }
            ToHost::Cancel(id) => {
                assert!(
                    self.open.remove(&id.get()).is_some(),
                    "it awaited an answer"
                );
            }
            _ => {}
        }
        said(frame)
    }

    /// The turn of `frame`, unread.
    pub(super) fn turn(&mut self, frame: &ToGuest) -> Turn {
        self.raw(frame.encode().as_bytes())
    }

    /// The turns of `frame`, unread: the host goes on with a delivery until nothing of it is left.
    pub(super) fn turns(&mut self, frame: &ToGuest) -> Vec<Turn> {
        let mut turns = vec![self.turn(frame)];
        while matches!(turns.last().map(Turn::end), Some(TurnEnd::More { .. })) {
            let Started {
                runtime, instance, ..
            } = &mut self.plugin;
            turns.push(runtime.go_on(instance, wall()));
        }
        turns
    }

    pub(super) fn raw(&mut self, frame: &[u8]) -> Turn {
        let Started {
            runtime, instance, ..
        } = &mut self.plugin;
        runtime.deliver(instance, frame, wall())
    }

    /// What `turn` says.
    pub(super) fn read(&mut self, turn: &Turn) -> Vec<String> {
        assert!(
            !matches!(turn.end(), TurnEnd::Breach(_)),
            "{:?}",
            turn.end()
        );
        let mut said = Vec::new();
        for bytes in turn.frames().iter() {
            said.push(match self.plugin.channel.receive(bytes) {
                Ok(Received::ReplyTooLarge { id }) => format!("reply {}: too large", id.get()),
                other => self.note(&accepted(other, bytes)),
            });
        }
        said
    }

    /// Delivers `frame`, which takes one turn; what it says.
    pub(super) fn deliver(&mut self, frame: &ToGuest) -> Vec<String> {
        let turn = self.turn(frame);
        self.settled(&turn)
    }

    /// The same of a turn that leaves nothing.
    fn settled(&mut self, turn: &Turn) -> Vec<String> {
        assert!(
            matches!(turn.end(), TurnEnd::Settled { .. }),
            "{:?}",
            turn.end()
        );
        self.read(turn)
    }

    /// Delivers a call of `x.get`; what that delivery says.
    pub(super) fn call(&mut self) -> Vec<String> {
        self.call_with("null")
    }

    /// The same with an input, as JSON text.
    pub(super) fn call_with(&mut self, input: &str) -> Vec<String> {
        let key = endpoint(EndpointKind::Service, "x.get");
        let id = self.plugin.channel.next_call_id().expect("a call's id");
        let call = ToGuest::Call(Call {
            id,
            kind: CallKind::Service,
            name: key.name,
            version: key.version,
            caller: feed(),
            input: Json::null(),
        });
        let input = format!(r#""input":{input}"#);
        let frame = call.encode().replace(r#""input":null"#, &input);
        let turn = self.raw(frame.as_bytes());
        self.settled(&turn)
    }

    /// How long the delivery of the timer `name` takes, in seconds and in all its turns, and the
    /// bytes it sends.
    pub(super) fn timed(&mut self, name: &str) -> (f64, usize) {
        let begun = Instant::now();
        let turns = self.turns(&timer(name));
        let took = begun.elapsed().as_secs_f64();
        let end = turns.last().map(Turn::end);
        assert!(matches!(end, Some(TurnEnd::Settled { .. })), "{end:?}");
        let frames = turns.iter().flat_map(|turn| turn.frames().iter());
        (took, frames.map(<[u8]>::len).sum())
    }

    /// How many times as long the delivery of the timer `one` takes as that of the timer `other`,
    /// each after `ready`: by the least of three of each, taken by turns. What else a machine does
    /// only adds to a time, and both are of the same machine, so this says what the work takes
    /// on a fast one and on a slow one.
    pub(super) fn ratio(&mut self, one: &str, other: &str, ready: impl Fn(&mut Desk)) -> f64 {
        let mut least = [f64::INFINITY; 2];
        for _ in 0..3 {
            for (name, least) in [one, other].into_iter().zip(&mut least) {
                ready(self);
                *least = least.min(self.timed(name).0);
            }
        }
        least[0] / least[1]
    }

    /// Answers the request `id` with `null`; what that delivery says.
    pub(super) fn answer(&mut self, id: u64) -> Vec<String> {
        self.answer_with(id, Ok(Json::null()))
    }

    /// Answers the request `id` with `outcome`; what that delivery says.
    pub(super) fn answer_with(
        &mut self,
        id: u64,
        outcome: Result<Json, ReplyError>,
    ) -> Vec<String> {
        assert!(self.open.remove(&id).is_some(), "{id} awaits no answer");
        let id = RequestId::new(id).expect("a request's id");
        self.deliver(&ToGuest::Reply { id, outcome })
    }

    /// Answers the request made last; what that delivery says.
    pub(super) fn answer_last(&mut self) -> Vec<String> {
        self.answer(self.last)
    }

    /// Answers the request that waited longest, as the host does; `None` when none waits.
    pub(super) fn answer_next(&mut self) -> Option<Vec<String>> {
        let id = *self.open.keys().next()?;
        Some(self.answer(id))
    }

    /// Answers until nothing awaits an answer; what all those deliveries say.
    pub(super) fn settle(&mut self) -> Vec<String> {
        std::iter::from_fn(|| self.answer_next())
            .flatten()
            .collect()
    }
}
