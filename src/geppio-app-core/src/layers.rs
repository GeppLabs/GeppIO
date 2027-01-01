//! What GeppIO itself draws above everything in its window while something is dragged: the picture
//! or the label at the pointer, and the cover that keeps the pointer. They are layers of the
//! window's stack ([`geppui::layers`]) in bands of GeppIO's own, above every band of the library's
//! components, and so also above an open menu or dialog.
//!
//! These bands are for GeppIO's code; a plugin is to name a narrower type, which does not hold them.
//! Above all of them, and above whatever another part draws, is the question by which a person
//! allows something ([`crate::protected`]): the library gives nobody a band as high.
use geppui::automation::AutomationId;
use geppui::layers::{Band, Layer, layer};
use gpui::{Div, InteractiveElement, IntoElement, Stateful, Styled, div};

/// The picture of a layout on its way to another place of the library.
const DRAG_PICTURE: Band = Band::new(100);
/// The label of a bar on its way out of its library.
const DRAG_LABEL: Band = Band::new(110);
/// What keeps the pointer while a border, a panel, a pair or a floating window is dragged.
const COVER: Band = Band::new(120);
/// The label of a widget that changes places with another. It is above the cover that keeps the
/// pointer for it.
const SWAP_LABEL: Band = Band::new(130);

/// `picture` at the pointer.
pub fn drag_picture(picture: impl IntoElement) -> Layer {
    layer("drag-picture", DRAG_PICTURE, picture)
}

/// `label` at the pointer.
pub fn drag_label(label: impl IntoElement) -> Layer {
    layer("drag-label", DRAG_LABEL, label)
}

/// `label` at the pointer, above the [`cover`] of the same gesture.
pub fn swap_label(label: impl IntoElement) -> Layer {
    layer("swap-label", SWAP_LABEL, label)
}

/// A cover over the whole window: while a gesture draws it, nothing under it gets the pointer.
/// `hears` gives it the gesture's cursor and what it does as the pointer moves and lets go. `id` is
/// its automation id and names its layer.
///
/// It does not keep the keyboard, and Escape is not its: the root ends the gesture.
pub fn cover(id: &'static str, hears: impl FnOnce(Stateful<Div>) -> Stateful<Div>) -> Layer {
    let over = div().automation_id(id).absolute().inset_0().occlude();
    layer(id, COVER, hears(over))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use geppui::testing::ViewTest;
    use gpui::{
        Context, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Render,
        ScrollEvent, TestAppContext, Window,
    };

    use super::*;

    /// All of them at once, the highest first in the tree.
    struct All;

    impl Render for All {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(swap_label(div()))
                .child(cover("cover", |cover| cover))
                .child(drag_label(div()))
                .child(drag_picture(div()))
                .child(layer("list", Band::LIST, div()))
        }
    }

    #[gpui::test]
    fn each_is_drawn_in_its_own_band(cx: &mut TestAppContext) {
        let mut view = ViewTest::open(cx, (320.0, 200.0), |_, _| All);
        let open = view.layers();
        let open: Vec<(&str, Band)> = open.iter().map(|(id, band)| (id.as_ref(), *band)).collect();
        let from_back_to_front = [
            ("list", Band::LIST),
            ("drag-picture", DRAG_PICTURE),
            ("drag-label", DRAG_LABEL),
            ("cover", COVER),
            ("swap-label", SWAP_LABEL),
        ];
        assert_eq!(open, from_back_to_front);
    }

    type Heard = Rc<RefCell<Vec<&'static str>>>;

    /// A control that notes what the pointer does over it, and the cover above it, or not.
    struct Covered(bool, Heard);

    impl Render for Covered {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let notes = |what| {
                let heard = self.1.clone();
                move || heard.borrow_mut().push(what)
            };
            let (moved, turned) = (notes("move"), notes("wheel"));
            let (left, right) = (notes("left"), notes("right"));
            let under = div()
                .automation_id("under")
                .size_full()
                .on_mouse_move(move |_: &MouseMoveEvent, _, _| moved())
                .on_scroll(move |_: &ScrollEvent, _, _| turned())
                .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, _, _| left())
                .on_mouse_down(MouseButton::Right, move |_: &MouseDownEvent, _, _| right());
            let cover = self.0.then(|| cover("cover", |cover| cover));
            div().size_full().relative().child(under).children(cover)
        }
    }

    #[gpui::test]
    fn nothing_under_a_cover_gets_the_pointer(cx: &mut TestAppContext) {
        let heard = Heard::default();
        let mut view = ViewTest::open(cx, (320.0, 200.0), |_, _| Covered(false, heard.clone()));
        for covered in [false, true, false] {
            view.update(|view, _, cx| {
                view.0 = covered;
                cx.notify();
            });
            let at = view.bounds("under").center();
            heard.borrow_mut().clear();
            let none = Modifiers::none();
            view.cx().simulate_mouse_move(at, None::<MouseButton>, none);
            for button in [MouseButton::Left, MouseButton::Right] {
                view.cx().simulate_mouse_down(at, button, none);
                view.cx().simulate_mouse_up(at, button, none);
            }
            view.cx().simulate_event(ScrollEvent {
                position: at,
                ..ScrollEvent::default()
            });
            let all = ["move", "left", "right", "wheel"];
            let expected: &[&str] = if covered { &[] } else { &all };
            assert_eq!(*heard.borrow(), expected, "covered: {covered}");
        }
    }

    #[test]
    fn the_bands_keep_their_order() {
        let from_back_to_front = [
            Band::NOTICE,
            Band::MENU,
            Band::DIALOG,
            Band::LIST,
            DRAG_PICTURE,
            DRAG_LABEL,
            COVER,
            SWAP_LABEL,
        ];
        assert!(from_back_to_front.is_sorted_by(|below, above| below < above));
    }
}
