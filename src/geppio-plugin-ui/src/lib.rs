//! What a plugin's area looks like: its tree of components ([`geppio_plugin_api::Tree`]) drawn
//! with GeppUI. The rules it follows are the contract's (`docs/architecture/plugin-api.md`,
//! "Trees").
//!
//! It works in two places, so that a large tree costs the interface only what it draws of it:
//!
//! 1. **Off the interface's thread**, [`Prepared`] works a tree out: every text as it is drawn, in
//!    the person's language, and the id of every node; and [`Values`] does the same with what the
//!    plugin sets for its texts and flags. What a tree shows of that with a format is read there by
//!    [`Readers`], in turns. Neither names a type of the interface framework, and nothing changes one
//!    after it was made. Both are let go there too: a [`Surface`] keeps nothing of the one that another
//!    takes the place of, but for the blocks of a text that it shows.
//! 2. **On it**, a [`Surface`] draws the latest of both. Each time that it is drawn it builds what
//!    shows of the tree again, at a cost that has a limit: a view that is more than that is there
//!    after some frames, and what comes next waits for it. What scrolls and holds much is built as
//!    far as it is in view. It is drawn when it was given something that it shows, when the person
//!    did something in it, and with the window when all of that is drawn again, as when the focus
//!    moves. While only something beside it changes, the window paints it from the frame before,
//!    except while assistive technology reads the window. It keeps what the person typed, chose and
//!    scrolled from one tree to the next, by the contract's rules.
//!
//! Nothing here runs a plugin's code or waits for it.

mod act;
mod draw;
mod flat;
mod kept;
mod look;
mod prepared;
mod surface;
mod values;
mod words;
mod worth;
mod written;

pub use act::Seen;
pub use look::{OWN_GLYPHS, glyph};
pub use prepared::{Prepared, Run};
pub use surface::{Application, Happened, Lock, Surface};
pub use values::Values;
pub use written::{Readers, Reads};

#[cfg(test)]
mod testkit;
