//! What goes on in an area from one tree to the next: what each control holds, what is written in
//! a field, where a list and a scroll are, which code of a text is open, and the focus. A node is the
//! one that was drawn before when its kind and its [`Target`](geppio_plugin_api::view::Target) are the
//! same ([`Same`]), wherever it is now, hidden or not.

mod bar;
mod copies;
mod focus;
mod heights;
mod held;
mod rows;
mod texts;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use geppio_plugin_api::limits::TEXT_DATA_UNITS;
use geppio_plugin_api::view::kind::Kind;
use geppio_plugin_api::view::{Data, NodeKey, Target, drawable_in_place};
use geppui::{ListState, TabStripState, TabWay, TextField, TextFieldEvent};
use gpui::{
    App, AppContext, Entity, EntityInputHandler, FocusHandle, Pixels, Subscription, Window,
};

use crate::act::{Did, Seen, Teller};
use crate::flat::Now;
use crate::prepared::{Piece, Prepared, Same, TREE_SIZE, What};
use crate::values::Values;
use crate::words::size_of;
use crate::written::Read;
pub(crate) use bar::{Bar, Stay};
use copies::Copied;
use focus::Focuses;
pub(crate) use focus::Place;
use heights::Heights;
pub(crate) use held::Held;
use held::Own;
pub(crate) use rows::Shown;
use rows::{Lines, Present, Strip};
pub(crate) use texts::Text;
use texts::Texts;

/// What is kept of the nodes of an area.
#[derive(Default)]
pub(crate) struct Kept {
    /// The run of the plugin that gave the last tree that was drawn.
    run: Option<u64>,
    owns: HashMap<Same, Own>,
    focuses: Focuses,
    scrolls: HashMap<Same, Bar>,
    fields: HashMap<Same, Field>,
    lists: HashMap<Same, Lines>,
    strips: HashMap<Same, Strip>,
    texts: RefCell<Texts>,
    copied: Copied,
    heights: Heights,
    present: Present,
}

/// A field to write in, and what hears of what is written.
struct Field {
    entity: Entity<TextField>,
    /// What its last draw showed.
    seen: Rc<Cell<Seen>>,
    _heard: Subscription,
}

impl Kept {
    /// `prepared` is drawn from now on. What its nodes hold is what they held, unless the tree
    /// changes it; a node that it leaves out is gone with all that was kept of it.
    pub(crate) fn follow(&mut self, prepared: &Prepared) {
        let run = prepared.run();
        let first = self.run.replace(run.number) != Some(run.number);
        let hears_from = first.then_some(run.hears_from);
        let mut before = std::mem::take(&mut self.owns);
        // What the fields may still hold. Without a limit, one tree after another could fill each
        // of thousands of them and leave it so.
        let mut left = TREE_SIZE;
        for piece in prepared.holders() {
            let Some(same) = piece.same() else { continue };
            let own = match before.remove(same) {
                Some(mut own) => {
                    own.follow(piece, hears_from);
                    Some(own)
                }
                None => Own::new(piece),
            };
            let Some(mut own) = own else { continue };
            let size = own.text().map_or(0, |text| size_of(text.raw()));
            if size > left {
                own.empty();
            } else {
                left -= size;
            }
            self.owns.insert(same.clone(), own);
        }
        self.scrolls.retain(|same, _| prepared.holds(same));
        self.fields.retain(|same, _| prepared.holds(same));
        self.lists.retain(|same, _| prepared.holds(same));
        self.strips.retain(|same, _| prepared.holds(same));
        self.texts.get_mut().follow(prepared);
        self.copied.follow(prepared);
    }

    /// Nothing is kept any more, as before the first tree.
    pub(crate) fn end(&mut self) -> Vec<Arc<Read>> {
        self.texts.get_mut().end();
        std::mem::take(self).gone()
    }

    /// `values` are the ones that the area goes by, whether it is drawn for them or not.
    pub(crate) fn go_by(&self, values: &Arc<Values>) {
        self.present.set(values);
    }

    /// Whether the node holds `held` already.
    pub(crate) fn is_held(&self, same: &Same, held: &Held) -> bool {
        self.owns.get(same).is_some_and(|own| own.held() == held)
    }

    /// The person made the node hold `held`, by the act of this number.
    pub(crate) fn did(&mut self, same: &Same, held: Held, act: u64) {
        if let Some(own) = self.owns.get_mut(same) {
            own.did(held, act);
        }
    }

    /// Whether a switch or a checkbox is on.
    pub(crate) fn is_on(&self, same: &Same) -> bool {
        self.owns.get(same).is_some_and(Own::is_on)
    }

    /// The option, the row or the tab that is chosen.
    pub(crate) fn chosen(&self, same: &Same) -> Option<&NodeKey> {
        self.owns.get(same)?.chosen()
    }

    /// The field that the person is in.
    pub(crate) fn is_writing_in(&self, window: &Window, cx: &App) -> Option<&Same> {
        let mut fields = self.fields.iter();
        fields
            .find(|(_, field)| field.entity.read(cx).is_focused(window))
            .map(|(same, _)| same)
    }

    /// Whether an input method is at work on a word in the field that the person is in.
    pub(crate) fn composes(&self, window: &mut Window, cx: &mut App) -> bool {
        let field = self.writing_in(window, cx);
        field.is_some_and(|field| {
            field.update(cx, |field, cx| {
                field.marked_text_range(window, cx).is_some()
            })
        })
    }

    /// The field that the person is in, itself.
    pub(crate) fn writing_in(&self, window: &Window, cx: &App) -> Option<Entity<TextField>> {
        let mut fields = self.fields.values().map(|field| &field.entity);
        let own = fields.find(|field| field.read(cx).is_focused(window));
        own.cloned()
    }

    /// The field of `target`.
    #[cfg(test)]
    pub(crate) fn line(&self, target: &Target) -> Option<Entity<TextField>> {
        let mut fields = self.fields.iter();
        let (_, field) = fields.find(|(same, _)| same.1 == *target)?;
        Some(field.entity.clone())
    }

    /// What a tree wrote in a field; none for what the person did.
    pub(crate) fn given(&self, same: &Same) -> Option<&Data> {
        self.owns.get(same)?.given_text()
    }

    /// What is written in a field.
    #[cfg(test)]
    pub(crate) fn text(&self, same: &Same) -> Option<&Data> {
        self.owns.get(same)?.text()
    }

    /// The key of the row or of the tab `number` of the node, as it is on screen.
    pub(crate) fn key_of(&self, same: &Same, number: u64) -> Option<NodeKey> {
        let numbers = match same.0 {
            Kind::Tabs => &self.strips.get(same)?.numbers,
            _ => &self.lists.get(same)?.numbers,
        };
        numbers.key(number).cloned()
    }

    /// The field of `piece`, which `teller` hears of, with what it holds written in it.
    pub(crate) fn field(
        &mut self,
        piece: &Piece,
        teller: Teller,
        cx: &mut App,
    ) -> Entity<TextField> {
        let same = teller.same.clone();
        let shows = teller.seen;
        let field = self.fields.entry(same.clone()).or_insert_with(|| {
            let id = gpui::SharedString::from(piece.id());
            let entity = cx.new(|cx| {
                TextField::new(id, cx)
                    .max_units(TEXT_DATA_UNITS)
                    .drawn_as(drawable_in_place)
                    .font(12.0, 18.0)
            });
            let seen = Rc::new(Cell::new(shows));
            let now = seen.clone();
            let heard = cx.subscribe(&entity, move |field, event: &TextFieldEvent, cx| {
                // It holds no more than what a text of the contract does.
                let Some(text) = Data::new(field.read(cx).text()) else {
                    return;
                };
                let did = match event {
                    TextFieldEvent::Changed => Did::Typed(text),
                    TextFieldEvent::Submitted => Did::Submitted(text),
                };
                (teller.tell)(&teller.same, now.get(), did, cx);
            });
            Field {
                entity,
                seen,
                _heard: heard,
            }
        });
        field.seen.set(shows);
        if let Some(own) = self.owns.get_mut(&same)
            && own.take_news()
            && let Some(text) = own.text()
        {
            field
                .entity
                .update(cx, |field, cx| field.set_text(text.raw(), cx));
        }
        field.entity.clone()
    }

    /// Whether a list is scrolled to another place than in the last draw.
    pub(crate) fn list_moves(&mut self, same: &Same) -> bool {
        self.lists.get_mut(same).is_some_and(Lines::moves)
    }

    /// The state of the list `piece` and its rows that show, with the row that is chosen as the one
    /// that the list's keys are on.
    pub(crate) fn list(
        &mut self,
        piece: &Arc<Piece>,
        same: &Same,
        values: &Arc<Values>,
    ) -> (ListState, Rc<Shown>) {
        let present = &self.present;
        let lines = self
            .lists
            .entry(same.clone())
            .or_insert_with(|| Lines::new(piece, values, present.clone()));
        let shown = lines.shown(piece, values).clone();
        if let Some(own) = self.owns.get_mut(same) {
            let bring = own.take_news();
            lines.choose(own.chosen(), bring);
        }
        (lines.state.clone(), shown)
    }

    /// The state of the strip of `piece`, and the numbers of its tabs, in order.
    pub(crate) fn strip(&mut self, piece: &Arc<Piece>, same: &Same) -> (TabStripState, Vec<u64>) {
        let strip = self
            .strips
            .entry(same.clone())
            .or_insert_with(|| Strip::new(piece));
        strip.numbers.follow(piece);
        (strip.state.clone(), strip.numbers.order().to_vec())
    }

    /// The written text `piece` as it shows with these `values`; none when nothing of it is there.
    pub(crate) fn text_of(&self, piece: &Piece, values: &Values) -> Option<Text> {
        let What::Written { text, growing, .. } = piece.what() else {
            return None;
        };
        let read = text.now(values).filter(|own| !own.is_empty())?;
        let growing = growing.is_on(|bind| values.flag(bind));
        self.texts.borrow_mut().of(piece, read, growing)
    }

    /// How many blocks of such texts were given to the library, or gone over, since this was asked last.
    pub(crate) fn blocks_given(&mut self) -> usize {
        self.texts.get_mut().given()
    }

    /// The view `ends` in the text `same`, or before it, or it shows to its end: this is told of
    /// each draw that a person sees, and nobody copies all of a text that ended in the last one
    /// ([`Kept::to_copy`]).
    pub(crate) fn text_ends(&mut self, same: &Same, ends: bool) {
        self.texts.get_mut().ends(same, ends);
    }

    /// Whether the view ends in other texts than when this was asked last.
    pub(crate) fn has_another_end(&mut self) -> bool {
        self.texts.get_mut().has_another_end()
    }

    /// What was read of such texts and is not kept any more. It may be much, so somebody else than the
    /// interface's thread is to let go of it.
    pub(crate) fn gone(&mut self) -> Vec<Arc<Read>> {
        self.texts.get_mut().gone()
    }

    /// The written text that has the control `id`, one of the library's own, and the part of it that this
    /// is in.
    pub(crate) fn text_with(&self, id: &str) -> Option<(Same, usize)> {
        self.texts.borrow().with(id)
    }

    /// What `look` finds in `tree` as it is now, with these `values`.
    pub(crate) fn now<R>(
        &self,
        tree: Option<&Prepared>,
        values: &Values,
        look: impl FnOnce(Now<'_>) -> R,
    ) -> R {
        look(Now {
            values,
            chosen: &|same| self.chosen(same).cloned(),
            text: &|piece| self.text_of(piece, values),
            copies: &|of| tree.is_some_and(|tree| self.to_copy(tree, of, values).is_some()),
        })
    }

    /// How far the scroll was scrolled.
    pub(crate) fn scroll(&mut self, same: &Same) -> Bar {
        self.scrolls.entry(same.clone()).or_default().clone()
    }

    /// Another draw begins, of what is in the area by this number ([`Stay`]).
    pub(crate) fn begin(&mut self, contents: u64, window: &Window) {
        self.focuses.begin(window);
        self.heights.begin();
        self.copied.begin();
        self.texts.get_mut().begin(contents);
    }

    /// The height of the node `id`, at least `least`, as the last draw saw it ([`Heights::of`]).
    pub(crate) fn height(&mut self, id: &Arc<str>, least: Pixels) -> Rc<Cell<Pixels>> {
        self.heights.of(id, least)
    }

    /// The focus of the node, or of its option `part`, which is drawn now and can have it.
    pub(crate) fn focus(&mut self, same: &Same, part: Option<&NodeKey>, cx: &App) -> FocusHandle {
        let place = (same.clone(), part.cloned());
        self.focuses.drawn(place, || cx.focus_handle())
    }

    /// The same, for a control that is there for the text of number `nth` ([`Kept::copies_now`]).
    pub(crate) fn focus_for(&mut self, nth: u32, same: &Same, cx: &App) -> FocusHandle {
        let place = (same.clone(), None);
        self.focuses.drawn_for(nth, place, || cx.focus_handle())
    }

    /// The same, for a node that has the focus `own`.
    pub(crate) fn focus_of(&mut self, same: &Same, own: FocusHandle) -> FocusHandle {
        self.focuses.drawn((same.clone(), None), || own)
    }

    /// The focus that a person finds first in `piece`, if the draw under way showed it: that of the
    /// option that is chosen, or of the first one that can be, for options side by side.
    pub(crate) fn way_in(&self, piece: &Piece) -> Option<FocusHandle> {
        let same = piece.same()?;
        let of = |part: Option<&NodeKey>| self.focuses.of(&(same.clone(), part.cloned()));
        let What::Segmented(own) = piece.what() else {
            return of(None);
        };
        self.chosen(same)
            .and_then(|chosen| of(Some(chosen)))
            .or_else(|| own.options.iter().find_map(|option| of(Some(&option.key))))
    }

    /// The focus of what Tab stops at first in `piece` itself, going this way, if the draw under way
    /// showed it.
    pub(crate) fn stop_of(&self, piece: &Piece, way: TabWay) -> Option<FocusHandle> {
        let same = piece.same()?;
        let of = |part: Option<&NodeKey>| self.focuses.of(&(same.clone(), part.cloned()));
        let What::Segmented(own) = piece.what() else {
            return of(None);
        };
        let options = own.options.iter();
        let mut options = options.filter_map(|option| of(Some(&option.key)));
        match way {
            TabWay::Forward => options.next(),
            TabWay::Backward => options.next_back(),
        }
    }

    /// The focus of `list`, if the draw under way showed it.
    pub(crate) fn way_into_list(&self, list: &NodeKey) -> Option<FocusHandle> {
        self.focuses.of(&(list_of(list), None))
    }

    /// What has the focus, drawn or not.
    pub(crate) fn focused(&self, window: &Window) -> Option<&Place> {
        self.focuses.focused(window)
    }

    /// What has the focus though the draw under way did not show it.
    pub(crate) fn lost(&self, window: &Window) -> Option<&Place> {
        self.focuses.lost(window)
    }

    /// Whether the draw under way showed `place`, as something that can have the focus.
    pub(crate) fn is_drawn(&self, place: &Place) -> bool {
        self.focuses.of(place).is_some()
    }

    /// Whether `place`, which had the focus as this draw began, does not have it to keep
    /// ([`Focuses::has_left`]).
    pub(crate) fn has_left(&self, place: &Place, window: &Window) -> bool {
        self.focuses.has_left(place, window)
    }

    /// The plugin puts the person on the row `row` of `list`: it is the one that is chosen, and in
    /// view.
    pub(crate) fn go_to_row(&mut self, list: &NodeKey, row: &NodeKey) {
        let list = list_of(list);
        if let Some(own) = self.owns.get_mut(&list) {
            own.place(Held::Chosen(Some(row.clone())));
        }
        if let Some(lines) = self.lists.get(&list) {
            lines.choose(Some(row), true);
        }
    }

    /// Brings the row `row` of `list` into view.
    pub(crate) fn bring_row(&self, list: &NodeKey, row: &NodeKey) {
        if let Some(lines) = self.lists.get(&list_of(list)) {
            lines.bring(row);
        }
    }
}

/// How the list of the key `list` is known. A list is never inside a row.
fn list_of(list: &NodeKey) -> Same {
    Arc::new((Kind::List, Target::node(list.clone())))
}

#[cfg(test)]
mod tests;
