//! What goes on from draw to draw of something that scrolls: how far it was scrolled, whether its bar
//! shows, and, while it is laid flat, its parts.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use geppui::{FlowState, ScrollTarget};
use gpui::{Pixels, ScrollHandle, Size, point, px};

use crate::flat::Laid;

/// While this stays the same a bar that showed goes on showing: what is in the area, by a number
/// that changes with another tree, with values that it shows and with another tab, and the size of
/// the area.
pub(crate) type Stay = (u64, Size<Pixels>);

/// How far something was scrolled, and its bar.
///
/// The bar takes room from what scrolls, and what has less room can be lower for it: lines that
/// wrap fall in another way. A bar that went by the last draw alone would then come and go with
/// every draw, for ever. So it stays once it showed ([`Stay`]).
#[derive(Clone, Default)]
pub(crate) struct Bar {
    handle: ScrollHandle,
    /// What is laid flat has its own; none while all of it is laid out.
    flat: Rc<RefCell<Option<Flat>>>,
    /// How much more was in it than it had room for, until what is laid out in the other way than
    /// before has its first layout.
    before: Rc<Cell<Option<Pixels>>>,
    of: Rc<Cell<Of>>,
    /// How far it was scrolled in the last draw that had it laid flat.
    was_at: Rc<Cell<f64>>,
}

struct Flat {
    state: FlowState,
    laid: Rc<Laid>,
}

#[derive(Clone, Copy, Default)]
struct Of {
    /// What it was laid out for last.
    laid: Option<Stay>,
    /// What it showed for.
    showed: Option<Stay>,
}

impl Bar {
    /// What scrolls is laid out as a whole in the draw under way, from where it was; `css` is how
    /// large a CSS pixel is.
    pub(crate) fn whole(&self, css: Pixels) -> &ScrollHandle {
        if let Some(flat) = self.flat.take() {
            let top = css * flat.state.scroll_top() as f32;
            self.handle.set_offset(point(px(0.0), -top));
            self.before.set(Some(flat.state.max_offset().y));
        }
        &self.handle
    }

    /// It is laid flat in the draw under way, from where it was, with the parts that `lay` gives when
    /// what is in the area is another thing (`contents`) than before, or the person opened a code in it.
    /// Where those are like the ones before, the library goes on with what it knows of them, and does not
    /// go over them.
    pub(crate) fn flat(
        &self,
        css: Pixels,
        contents: u64,
        lay: impl FnOnce() -> Laid,
    ) -> (FlowState, Rc<Laid>) {
        let mut flat = self.flat.borrow_mut();
        let flat = match &mut *flat {
            Some(flat) => {
                if flat.laid.contents != contents || flat.laid.is_old() {
                    let mut laid = lay();
                    let changes = !laid.is_like(&flat.laid);
                    laid.revision = flat.laid.revision + u64::from(changes);
                    flat.laid = Rc::new(laid);
                    // Who is at the start sees what comes in there, as in what is laid out whole.
                    if flat.state.is_at_start() {
                        flat.state.scroll_to_start();
                    }
                }
                flat
            }
            None => {
                let top = -self.handle.offset().y / css.max(px(f32::EPSILON));
                self.before.set(Some(self.handle.max_offset().y));
                flat.insert(Flat {
                    state: FlowState::scrolled(f64::from(top)),
                    laid: Rc::new(lay()),
                })
            }
        };
        (flat.state.clone(), flat.laid.clone())
    }

    /// The same, as the draw under way or the last one has it.
    pub(crate) fn as_flat(&self) -> Option<(FlowState, Rc<Laid>)> {
        let flat = self.flat.borrow();
        flat.as_ref()
            .map(|flat| (flat.state.clone(), flat.laid.clone()))
    }

    /// Whether it is scrolled to another place than in the last draw that had it laid flat.
    pub(crate) fn moves(&self, top: f64) -> bool {
        (self.was_at.replace(top) - top).abs() > f64::EPSILON
    }

    /// Where it is when it is laid out as a whole.
    pub(crate) fn handle(&self) -> &ScrollHandle {
        &self.handle
    }

    /// How much more is in it than it has room for, by its last layout.
    pub(crate) fn past(&self) -> Pixels {
        self.before.get().unwrap_or_else(|| self.sees().1)
    }

    /// How high all that is in it is, by its last layout, where it is laid flat.
    pub(crate) fn height(&self) -> Pixels {
        let (view, past) = self.sees();
        view + past
    }

    /// The height of the view and how much more there is.
    fn sees(&self) -> (Pixels, Pixels) {
        let of = |own: &dyn ScrollTarget| (own.viewport().size.height, own.max_offset().y);
        let flat = self.flat.borrow();
        flat.as_ref()
            .map_or_else(|| of(&self.handle), |flat| of(&flat.state))
    }

    /// Whether what scrolls had more in it than it had room for, when it was laid out last.
    pub(crate) fn is_higher(&self) -> bool {
        f32::from(self.past()) > 0.5
    }

    /// Whether the bar shows in the draw under way. Before the first layout of what is in the area
    /// now it goes by that of what was there before, and does not stay for that.
    pub(crate) fn draw(&self, stay: Stay) -> bool {
        let mut of = self.of.get();
        if self.is_higher() && of.laid == Some(stay) {
            of.showed = Some(stay);
            self.of.set(of);
        }
        self.shows(stay)
    }

    /// It was laid out. Whether the bar is to show in the next draw.
    pub(crate) fn laid_out(&self, stay: Stay) -> bool {
        self.before.set(None);
        let laid = Some(stay);
        self.of.update(|of| Of { laid, ..of });
        self.shows(stay)
    }

    fn shows(&self, stay: Stay) -> bool {
        self.is_higher() || self.of.get().showed == Some(stay)
    }
}
