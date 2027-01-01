//! What a `copyButton` copies, and which one says that it did.

use std::collections::HashMap;
use std::sync::Arc;

use geppio_plugin_api::view::kind::Kind;

use super::Kept;
use crate::prepared::{Piece, Prepared, Same, What};
use crate::values::Values;
use crate::written::MOST;

/// What each control copies, and the one that a person copied with last, for as long as it says so.
#[derive(Default)]
pub(super) struct Copied {
    of: HashMap<Same, Own>,
    /// The control that says that it copied, and which of its texts that was.
    says: Option<(Same, u32)>,
    /// The number of the draw under way, or of the last one.
    draw: u64,
}

/// What a control copied when it was on last.
struct Own {
    /// None once it was forgotten: whatever comes next is another one then.
    text: Option<Arc<str>>,
    /// Which one that is of the texts that it copied one after the other, from 1 on.
    nth: u32,
    /// The draw that had the control on last.
    drawn: u64,
}

impl Own {
    fn copies(&self, text: &Arc<str>) -> bool {
        let is_it = |own: &Arc<str>| Arc::ptr_eq(own, text) || own == text;
        self.text.as_ref().is_some_and(is_it)
    }
}

impl Copied {
    /// Another draw begins. What a control that the last one showed copies is there anyway. Of the
    /// others each may hold a text that nobody else has any more: past [`MOST`] of these all are
    /// forgotten.
    pub(super) fn begin(&mut self) {
        let last = self.draw;
        self.draw += 1;
        let others = self.of.values().filter(|own| own.drawn != last);
        let held = others.filter_map(|own| own.text.as_deref());
        if held.map(str::len).sum::<usize>() > MOST {
            let others = self.of.values_mut().filter(|own| own.drawn != last);
            others.for_each(|own| own.text = None);
        }
    }

    pub(super) fn follow(&mut self, prepared: &Prepared) {
        self.of.retain(|same, _| prepared.holds(same));
        self.says.take_if(|(same, _)| !prepared.holds(same));
    }

    /// `same` copies `text` in the draw under way ([`Kept::copies_now`]).
    fn now(&mut self, same: &Same, text: &Arc<str>) -> u32 {
        let own = self.of.entry(same.clone()).or_insert_with(|| Own {
            text: Some(text.clone()),
            nth: 1,
            drawn: 0,
        });
        if !own.copies(text) {
            own.nth = own.nth.wrapping_add(1);
        }
        (own.text, own.drawn) = (Some(text.clone()), self.draw);
        own.nth
    }
}

impl Kept {
    /// The whole of the text `of`, as its plugin wrote it. None while a person cannot see all of
    /// it, here or by scrolling: it is hidden or in a closed tab, it still grows, not all of it was
    /// read, it is cut, or the view ends in it or before it.
    pub(crate) fn to_copy(&self, tree: &Prepared, of: &Same, values: &Values) -> Option<Arc<str>> {
        let piece = tree.find(&of.1)?;
        let What::Written { text, growing, .. } = piece.what() else {
            return None;
        };
        if !tree.answers(of, values)
            || growing.is_on(|bind| values.flag(bind))
            || !self.is_in_open_tabs(tree, piece)
            || self.texts.borrow().is_ended(of)
        {
            return None;
        }
        let raw = text.raw(values)?;
        let shown = self.text_of(piece, values)?;
        // What was read of a text comes with it, or says that it goes on ([`crate::Readers`]).
        let is_read = !shown.read.goes_on() && shown.read.size() == raw.len();
        (shown.is_whole && is_read).then(|| raw.clone())
    }

    /// `same` copies `text` now. Gives which one that is of the texts that it copied one after the other,
    /// from 1 on: a longer one is another one too, since nobody at the control saw what came.
    pub(crate) fn copies_now(&mut self, same: &Same, text: &Arc<str>) -> u32 {
        self.copied.now(same, text)
    }

    /// Whether each tab of `tree` that `piece` is in is the open one of its `tabs`.
    fn is_in_open_tabs(&self, tree: &Prepared, piece: &Piece) -> bool {
        let mut next = Some(piece);
        while let Some(own) = next {
            let around = tree.around(own);
            let tabs = around.filter(|_| own.kind() == Kind::Tab);
            if tabs.is_some_and(|tabs| tabs.same().and_then(|own| self.chosen(own)) != own.key()) {
                return false;
            }
            next = around;
        }
        true
    }

    /// The `text` that a person pressed `same` for was copied: the control says so from now on, if
    /// that is still what it copies, and no other one does. Gives whether that is anything new.
    pub(crate) fn has_copied(&mut self, same: &Same, text: &Arc<str>) -> bool {
        let own = self.copied.of.get(same).filter(|own| own.copies(text));
        let says = own.map(|own| (same.clone(), own.nth));
        let said = std::mem::replace(&mut self.copied.says, says);
        self.copied.says != said
    }

    /// The control that said so did it long enough. Whether one did.
    pub(crate) fn has_said(&mut self) -> bool {
        self.copied.says.take().is_some()
    }

    /// Whether `same` says now that it copied the text of this number ([`Kept::copies_now`]).
    pub(crate) fn says_copied(&self, same: &Same, nth: u32) -> bool {
        let says = self.copied.says.as_ref();
        says.is_some_and(|(own, of)| own == same && *of == nth)
    }
}
