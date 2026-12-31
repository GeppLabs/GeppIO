//! What the window says to the plugins' thread of its own: the language, the text tables of each
//! plugin, where each area is, and the answer to a surface that the host closed. Each is said once,
//! and again only when what was answered may change; what finds no room goes with the next report.
//!
//! **A placement is told once it is answered.** It is sent when the one wanted is neither told nor
//! on its way. A refused one waits for something that may change the answer: the plugin is another
//! edition, also one that came while the placement was on its way, or it began again, a surface that
//! the host closed was answered, or how the plugin stands moved. An area that the window closes is
//! told so before it opens again, however soon that is.

use std::cell::Cell;
use std::rc::Rc;

use geppio_app_core::plugins::{Answer, Message, Plugins, RequestNo, SendProblem};
use geppio_plugin_api::SurfaceName;
use geppio_plugin_host::InstallationId;
use geppio_plugin_host::broker::{Edition, Placement, Run};
use gpui::App;

use super::Areas;
use super::record::Given;

/// Whether a frame of the window is being drawn ([`super::frame`]), in builds with debug assertions.
/// The window has it beside its areas; clones share it.
pub(crate) type Drawing = Rc<Cell<bool>>;

/// The way to the plugins' thread. Nothing takes it while a frame is drawn: a message there would be
/// one in each frame, for as long as something moves.
pub(super) struct Speaker {
    plugins: Plugins,
    drawing: Drawing,
    /// The messages that were sent, or found no room.
    #[cfg(test)]
    pub(super) said: usize,
}

impl Speaker {
    pub(super) fn new(plugins: Plugins, drawing: Drawing) -> Speaker {
        Speaker {
            plugins,
            drawing,
            #[cfg(test)]
            said: 0,
        }
    }

    pub(super) fn say(&mut self, message: Message) -> Result<RequestNo, SendProblem> {
        debug_assert!(
            !self.drawing.get(),
            "a message to the plugins' thread while a frame is drawn"
        );
        #[cfg(test)]
        {
            self.said += 1;
        }
        self.plugins.send(message)
    }
}

/// What was sent and waits for its answer, where that says something.
pub(super) struct Sent {
    pub(super) of: InstallationId,
    what: What,
}

enum What {
    /// Where an area is, as said to the plugin of this edition.
    Place(SurfaceName, Placement, Edition),
    /// That a surface is closed here, which the host closed.
    IsClosed(SurfaceName),
}

impl Areas {
    /// Says what waits to be said, until there is no room.
    pub(super) fn tells(&mut self) {
        // Without room, or without a host, what waits stays as it is.
        let _ = self.tell_all();
    }

    fn tell_all(&mut self) -> Result<(), SendProblem> {
        if self.says_locale {
            match self.speaker.say(Message::Locale(self.locale)) {
                Err(SendProblem::Full) => return Err(SendProblem::Full),
                // A host that starts later starts with the language of then.
                Ok(_) | Err(_) => self.says_locale = false,
            }
        }
        for (&of, owner) in &mut self.owners {
            // Closed here and there: nothing is left to say of it.
            owner.areas.retain(|_, area| {
                let settled = area.told == Placement::Closed || area.refused;
                area.wanted != Placement::Closed || area.going || !settled
            });
            let Some(edition) = owner.edition else {
                continue;
            };
            // In this order: an area opens only after the answer that it is closed, and after the
            // text tables.
            for (surface, answered) in &mut owner.closed {
                if !*answered {
                    let closed = Message::Place(of, surface.clone(), Placement::Closed);
                    let no = self.speaker.say(closed)?;
                    *answered = true;
                    let what = What::IsClosed(surface.clone());
                    self.sent.insert(no, Sent { of, what });
                }
            }
            if let (Given::Waits, Some(files)) = (owner.texts, &owner.files) {
                let texts = Message::Texts(of, edition, files.texts.clone());
                self.speaker.say(texts)?;
                owner.texts = Given::Sent;
            }
            for (surface, area) in &mut owner.areas {
                let Some(next) = area.next() else {
                    continue;
                };
                if next != Placement::Closed && owner.texts == Given::Waits {
                    continue;
                }
                let place = Message::Place(of, surface.clone(), next);
                let no = self.speaker.say(place)?;
                area.going = true;
                let what = What::Place(surface.clone(), next, edition);
                self.sent.insert(no, Sent { of, what });
            }
        }
        Ok(())
    }

    /// The person has the plugin `of` go on after its failures, and only after these: a frame can be
    /// older than what they decided since. When there is no room to say so, what they pressed is there
    /// still.
    pub(crate) fn starts_again(&mut self, of: InstallationId) {
        if self.standing.run(&of) == Some(Run::Suspended) {
            let _ = self.speaker.say(Message::Resume(of));
        }
    }

    /// The host answered the message `no`.
    pub(super) fn answered(&mut self, no: RequestNo, answer: &Answer, cx: &mut App) {
        let Some(Sent { of, what }) = self.sent.remove(&no) else {
            return;
        };
        let Some(owner) = self.owners.get_mut(&of) else {
            return;
        };
        let done = *answer == Answer::Done;
        match what {
            What::Place(surface, placement, edition) => {
                // The host had another edition already, whose text tables it did not have: it is
                // asked again once it has them.
                let refused = !done && owner.edition == Some(edition);
                if let Some(area) = owner.areas.get_mut(&surface) {
                    area.going = false;
                    area.refused = refused;
                    area.is_told(if done { placement } else { area.told });
                }
                if refused {
                    // It is not there for the plugin, so nothing of the plugin's shows in it.
                    self.empties(of, &surface, cx);
                } else if done && placement != Placement::Closed {
                    // One that the host closed shows its view file once it is open again.
                    let may = self.standing.may(&of);
                    owner.shows_file(&surface, may, &mut self.left);
                }
            }
            What::IsClosed(surface) => {
                owner.closed.remove(&surface);
                owner.retries();
            }
        }
    }
}
