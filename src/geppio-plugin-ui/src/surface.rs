//! A plugin's area on screen: what the application gives a tree to, puts in its place and asks for
//! the focus. The view behind it is [`area::Area`].

mod area;

use std::sync::Arc;

use geppio_plugin_api::protocol::UiHappened;
use geppio_plugin_api::view::Target;
use geppio_plugin_api::view::kind::Kind;
use gpui::{
    App, AppContext, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StyleRefinement, Styled, Window, div,
};

use crate::act::Seen;
use crate::prepared::Prepared;
use crate::values::Values;
use area::Area;

/// What the application gives to every area.
#[derive(Clone)]
pub struct Application {
    /// What an area of the plugin of this name is called, in the person's language: assistive
    /// technology says it when a person comes into the area.
    pub area: fn(&SharedString, &App) -> SharedString,
    /// What assistive technology says of an area that has nothing to draw yet, in the person's
    /// language: there is no text on screen.
    pub loading: fn(&App) -> SharedString,
    /// What a node of a kind is called that has no name to see, in the person's language.
    pub kind: fn(Kind, &App) -> SharedString,
    /// The number of what the person does now: higher than that of anything they did before, in
    /// whatever area.
    pub act: fn(&mut App) -> u64,
    /// The number of the last thing that the person did: every key and every press of the window
    /// counts, in an area or not, and not only what an area asked a number for
    /// ([`Application::act`]). An answer that comes after another of them moves no focus
    /// ([`Surface::focus_on`]).
    pub last: fn(&App) -> u64,
}

/// What a person can do with an area in the place it is put in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    /// What it draws answers them.
    Open,
    /// It only shows: no press, no Tab, no wheel and no focus comes to anything in it, a menu that was
    /// open in it is closed, and its plugin is told of nothing. It is drawn as the plugin has it now.
    Locked,
    /// The same while the person drags something: the pointer goes to what is behind the area, which
    /// may be where that is dropped, but for the wheel.
    Crossed,
}

/// Something that the person did in an area.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Happened {
    /// Its number ([`Application::act`]).
    pub act: u64,
    /// What it was, as the contract writes it.
    pub what: UiHappened,
    /// What the person saw of the node then.
    pub seen: Seen,
}

/// An area of a plugin. Another one like it, by `clone`, is the same area.
#[derive(Clone)]
pub struct Surface {
    area: Entity<Area>,
}

impl Surface {
    /// An empty area, whose element is `id`, of the plugin that a person knows as `plugin`. `tell`
    /// hears of what the person does in it, once the area is done with it.
    pub fn new(
        id: impl Into<SharedString>,
        plugin: impl Into<SharedString>,
        application: Application,
        tell: impl Fn(&Happened, &mut App) + 'static,
        cx: &mut App,
    ) -> Surface {
        let (id, plugin) = (id.into(), plugin.into());
        let area = cx.new(|cx| Area::new(id, plugin, application, cx));
        cx.subscribe(&area, move |_, happened: &Happened, cx| tell(happened, cx))
            .detach();
        Surface { area }
    }

    /// Draws `prepared` from its turn on, which was made for this area's id, or nothing. That is the
    /// next frame, unless the tree that is there takes more than one to fill the view: then this one
    /// waits for that, 30 frames at the most, and one that comes meanwhile takes its place.
    ///
    /// The one that is drawn no more is let go of on a thread that is not the interface's, for a large
    /// one takes time. What is on screen keeps the texts that it shows until the next draw, and of a
    /// menu, also one that is closed, the id, the key and the text of every option: those are let go
    /// here.
    pub fn show(&self, prepared: Option<Arc<Prepared>>, cx: &mut App) {
        self.area.update(cx, |area, cx| area.show(prepared, cx));
    }

    /// The plugin's values are `values` from their turn on, as in [`Surface::show`]. The area is drawn
    /// again only when its tree shows one that changed.
    pub fn set(&self, values: Arc<Values>, cx: &mut App) {
        self.area.update(cx, |area, cx| area.set(values, cx));
    }

    /// Moves the focus to the node `target` of the tree, or to the area itself, for the plugin's
    /// answer to the act of the number `act`. A row is chosen in its list, which has the focus for
    /// it, and nothing is told; a node that nobody can act on now leaves the focus to the area.
    ///
    /// Nothing moves when the person did something else since, when the focus was in the area at
    /// that act and left it, when the area is not on screen by the next frame or is locked, or when a
    /// layer that keeps the keyboard is open over it.
    pub fn focus_on(&self, target: Option<Target>, act: u64, window: &mut Window, cx: &mut App) {
        self.area
            .update(cx, |area, cx| area.focus_on(target, act, window, cx));
    }

    /// Whether an input method is at work on a word in the field that the person is in here: the
    /// focus is not to go from there, and no key that it takes is counted.
    pub fn composes(&self, window: &mut Window, cx: &mut App) -> bool {
        self.area
            .update(cx, |area, cx| area.kept.composes(window, cx))
    }

    /// The person knows its plugin as `plugin` from now on, in another language.
    pub fn rename(&self, plugin: impl Into<SharedString>, cx: &mut App) {
        let plugin = plugin.into();
        self.area.update(cx, |area, cx| area.rename(plugin, cx));
    }

    /// An input method writes `text` in the field that the person is in, and goes on with the word.
    #[cfg(any(test, feature = "test-support"))]
    pub fn compose(&self, text: &str, window: &mut Window, cx: &mut App) {
        use gpui::EntityInputHandler as _;

        let field = self.area.read(cx).kept.writing_in(window, cx);
        let field = field.expect("the person is in a field of the area");
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, text, None, window, cx);
        });
    }

    /// The area as an element that fills the place it is put in, with what a person can do with it
    /// there. That place is to have a height of its own: in one that is as high as its content every
    /// draw would build all there is.
    pub fn element(&self, lock: Lock) -> impl IntoElement + use<> {
        AreaElement {
            area: self.area.clone(),
            lock,
        }
    }

    /// How many times the area was drawn, and how many rows of lists and parts of what is laid flat it
    /// built.
    #[cfg(any(test, feature = "test-support"))]
    pub fn drawn(&self, cx: &App) -> (usize, usize) {
        let area = self.area.read(cx);
        (area.draws, area.built + area.parts)
    }
}

impl Focusable for Surface {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.area.focus_handle(cx)
    }
}

/// An area in its place.
#[derive(IntoElement)]
struct AreaElement {
    area: Entity<Area>,
    lock: Lock,
}

impl RenderOnce for AreaElement {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let is_locked = self.lock != Lock::Open;
        self.area.update(cx, |area, _| area.locked = is_locked);
        // What the window paints from the frame before has no nodes for assistive technology: the
        // area would be gone for it until something in it changed.
        let area = if window.is_a11y_active() {
            self.area.into_any_element()
        } else {
            let filled = StyleRefinement::default().size_full();
            self.area.cached(filled).into_any_element()
        };
        if !is_locked {
            return area;
        }
        // What the window keeps by the ids of its elements stays with the area that is open, or with
        // this one: the first frame of each draws the area anew, and a menu or a tooltip of the one
        // is closed in the other.
        let cover = div().absolute().inset_0();
        let cover = match self.lock {
            Lock::Crossed => cover.on_scroll(|_, _, cx| cx.stop_propagation()),
            _ => cover.occlude(),
        };
        let locked = div().id("locked").relative().size_full();
        locked.child(area).child(cover).into_any_element()
    }
}

#[cfg(test)]
mod tests;
