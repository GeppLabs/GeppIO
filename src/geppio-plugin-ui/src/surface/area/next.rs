//! The next tree and the next values: they wait while the ones that are there fill the view
//! ([`crate::draw::Fill`]), and the latest wins.
//!
//! None waits when there is no tree any more, when the plugin started again or when the area comes back
//! on screen, nor after an act of the person in the area until a fill ended: that is when its answer
//! comes. Whatever there is, none waits longer than [`PATIENCE`](crate::draw::PATIENCE) frames.

use std::sync::Arc;

use gpui::{App, Context, Window};

use super::Area;
use crate::draw::{Fill, PATIENCE};
use crate::kept::Bar;
use crate::prepared::Prepared;
use crate::values::Values;

/// What the plugin gave and is not there yet.
#[derive(Default)]
pub(super) struct Next {
    /// No tree is one too.
    tree: Option<Option<Arc<Prepared>>>,
    values: Option<Arc<Values>>,
    /// For so many more frames what comes is there at once.
    at_once: u16,
}

impl Next {
    pub(super) fn is_there(&self) -> bool {
        self.tree.is_some() || self.values.is_some()
    }

    /// The person did something in the area.
    pub(super) fn answers(&mut self) {
        self.at_once = PATIENCE;
    }

    /// The area comes back on screen: there is nothing that this frame would wait for.
    pub(super) fn comes_back(&mut self) {
        self.at_once = self.at_once.max(1);
    }

    /// A frame left nothing for later: what comes from here on is no answer.
    pub(super) fn is_done(&mut self) {
        self.at_once = 0;
    }
}

/// What a frame begins with ([`crate::draw::Taken`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Begins {
    AsItWas,
    Anew,
    WhereItWas,
}

impl Area {
    /// Draws `prepared` as soon as its turn comes.
    pub(in crate::surface) fn show(
        &mut self,
        prepared: Option<Arc<Prepared>>,
        cx: &mut Context<Self>,
    ) {
        // Nothing in the place of nothing looks as it did.
        if prepared.is_none() && self.shown.is_none() && !self.next.is_there() {
            return;
        }
        if prepared.is_none() {
            // Nobody may draw the area any more, so what it showed goes now.
            self.shows_no_more(cx);
            if let Some(values) = self.next.values.take() {
                self.go_by(values, cx);
            }
        }
        let before = self.next.tree.replace(prepared);
        let_go(before.flatten(), cx);
        cx.notify();
    }

    /// Goes by `values` as soon as their turn comes: at once when nothing that is there shows another
    /// one.
    pub(in crate::surface) fn set(&mut self, values: Arc<Values>, cx: &mut Context<Self>) {
        let waits = matches!(self.next.tree, Some(Some(_))) || self.next.values.is_some();
        if waits || self.shows_other(&values) {
            let_go(self.next.values.replace(values), cx);
            cx.notify();
        } else {
            self.go_by(values, cx);
        }
    }

    /// Whether the tree that is there shows something of `values` that is not as it was.
    fn shows_other(&self, values: &Values) -> bool {
        let shown = self.shown.as_ref();
        shown.is_some_and(|own| self.values.differs(values, own.reads(), own.written()))
    }

    fn go_by(&mut self, values: Arc<Values>, cx: &mut Context<Self>) {
        self.kept.go_by(&values);
        let_go(Some(std::mem::replace(&mut self.values, values)), cx);
    }

    /// Takes the next tree and the next values if it is their turn.
    pub(super) fn take(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Begins {
        let at_once = self.next.at_once > 0;
        self.next.at_once = self.next.at_once.saturating_sub(1);
        if !self.next.is_there() {
            return Begins::AsItWas;
        }
        // No tree is of no run.
        let run = |tree: &Option<Arc<Prepared>>| tree.as_ref().map(|tree| tree.run().number);
        let is_another = self.next.tree.as_ref();
        let is_another =
            is_another.is_some_and(|next| next.is_none() || run(next) != run(&self.shown));
        let is_done = !self.fill.waits();
        if !(is_done || at_once || is_another || self.fill.is_long()) {
            if let Some(asked) = &mut self.asked {
                asked.is_held = asked.waits;
            }
            return Begins::AsItWas;
        }
        let mut changes = false;
        if let Some(values) = self.next.values.take() {
            changes = self.shows_other(&values);
            self.go_by(values, cx);
        }
        if let Some(next) = self.next.tree.take() {
            changes = true;
            self.shows_no_more(cx);
            self.follow(next, window, cx);
        }
        // Its turn is now, also when what came looks as what is there does.
        if let Some(asked) = &mut self.asked {
            asked.waits = false;
        }
        if !changes {
            return Begins::AsItWas;
        }
        self.contents += 1;
        if is_done || at_once || is_another {
            Begins::Anew
        } else {
            Begins::WhereItWas
        }
    }

    /// Lets go of the tree that is there, and of where the person is in it: the next draw finds that
    /// again.
    fn shows_no_more(&mut self, cx: &Context<Self>) {
        let way = std::mem::take(&mut self.way);
        let_go(self.shown.take().map(|tree| (tree, way)), cx);
    }

    /// What was read of its texts goes, once the frame is laid out that shows them no more.
    pub(super) fn lets_go_of_texts(&mut self, cx: &App) {
        let gone = self.kept.gone();
        let_go((!gone.is_empty()).then_some(gone), cx);
    }

    /// `next` is there from now on.
    fn follow(&mut self, next: Option<Arc<Prepared>>, window: &mut Window, cx: &mut Context<Self>) {
        match &next {
            Some(tree) => {
                self.kept.follow(tree);
            }
            None => {
                // What it kept goes with the tree, but no key is left without a place.
                if self.inside {
                    window.focus(&self.focus, cx);
                }
                self.bar = Bar::default();
                let_go(Some(self.kept.end()), cx);
                self.kept.go_by(&self.values);
                self.fill = Fill::default();
            }
        }
        self.shown = next;
    }
}

/// Lets go of what the area shows no more on a thread of its own: of a large tree or a long text that
/// takes time, which is not the interface's.
pub(super) fn let_go<T: Send + 'static>(own: Option<T>, cx: &App) {
    if let Some(own) = own {
        let on_its_own = cx.background_executor();
        on_its_own.spawn(async move { drop(own) }).detach();
    }
}
