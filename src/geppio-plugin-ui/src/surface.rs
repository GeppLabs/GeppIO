//! A plugin's area on screen: what the application gives a tree to, puts in its place and asks for
//! the focus. The view behind it is [`area::Area`].

mod area;

use std::sync::Arc;

use geppio_plugin_api::protocol::UiHappened;
use geppio_plugin_api::view::Target;
use geppio_plugin_api::view::kind::Kind;
use gpui::{
    App, AppContext, Entity, FocusHandle, Focusable, IntoElement, RenderOnce, SharedString,
    StyleRefinement, Styled, Window,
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
    /// An empty area of the plugin that a person knows as `plugin`. `tell` hears of what the person
    /// does in it, once the area is done with it.
    pub fn new(
        plugin: impl Into<SharedString>,
        application: Application,
        tell: impl Fn(&Happened, &mut App) + 'static,
        cx: &mut App,
    ) -> Surface {
        let plugin = plugin.into();
        let area = cx.new(|cx| Area::new(plugin, application, cx));
        cx.subscribe(&area, move |_, happened: &Happened, cx| tell(happened, cx))
            .detach();
        Surface { area }
    }

    /// Draws `prepared` from now on, or nothing. The one that it drew comes back, and nothing here
    /// keeps a node of it: letting go of a large one takes time, which is not the interface's. What
    /// is on screen keeps the texts that it shows until the next draw, and of a menu, also one that
    /// is closed, the id, the key and the text of every option: those are let go here.
    #[must_use = "the thread that prepares trees is to let go of it"]
    pub fn show(&self, prepared: Option<Arc<Prepared>>, cx: &mut App) -> Option<Arc<Prepared>> {
        self.area.update(cx, |area, cx| area.show(prepared, cx))
    }

    /// The plugin's values are `values` from now on. The area is drawn again only when its tree
    /// shows one that changed. The values before come back, as in [`Surface::show`].
    #[must_use = "the thread that makes the values is to let go of them"]
    pub fn set(&self, values: Arc<Values>, cx: &mut App) -> Arc<Values> {
        self.area.update(cx, |area, cx| area.set(values, cx))
    }

    /// Moves the focus to the node `target` of the tree, or to the area itself, for the plugin's
    /// answer to the act of the number `act`. A row is chosen in its list, which has the focus for
    /// it, and nothing is told; a node that nobody can act on now leaves the focus to the area.
    ///
    /// Nothing moves when the person did something else since, when the focus was in the area at
    /// that act and left it, when the area is not on screen by the next frame, or when a layer that
    /// keeps the keyboard is open over it.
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

    /// The area as an element that fills the place it is put in. That is to have a height of its own: in
    /// one that is as high as its content every draw would build all there is.
    pub fn element(&self) -> impl IntoElement + use<> {
        AreaElement(self.area.clone())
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
struct AreaElement(Entity<Area>);

impl RenderOnce for AreaElement {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        // What the window paints from the frame before has no nodes for assistive technology: the
        // area would be gone for it until something in it changed.
        if window.is_a11y_active() {
            return self.0.into_any_element();
        }
        let filled = StyleRefinement::default().size_full();
        self.0.cached(filled).into_any_element()
    }
}

#[cfg(test)]
mod tests;
