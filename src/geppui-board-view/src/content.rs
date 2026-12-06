//! What the consumer draws for each widget. The board positions every frame, hides one a
//! picture or a flight stands for, follows its FLIP and adds the edit chrome; the consumer
//! supplies the widget's content, its own frame around it (a border, a title bar, the look
//! of a selected or refused frame) and the chrome's handlers, through [`WidgetContent`].
//! A consumer whose content needs the state that also holds the board draws each
//! [`Shown`] itself (the frames from [`crate::BoardView::shown`], the picture and the flight
//! from [`crate::BoardView::floating`]) and hands the result to
//! [`crate::BoardView::frame_element`] and [`crate::BoardView::overlays`].
use geppui::Rect;
use gpui::{AnyElement, App, Window};

use crate::chrome::Chrome;

/// Where a widget is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Its frame on the board.
    Board,
    /// The picture a move holds under the pointer.
    Picture,
    /// A released picture flying to its landing or back.
    Flight,
}

/// How a frame on the board is now, for the consumer's frame around its content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameState {
    /// The board is in edit mode.
    pub editing: bool,
    /// The frame was pressed last.
    pub selected: bool,
    /// The frame's last preview or drop was refused.
    pub blocked: bool,
    /// A picture or a flight stands for the frame: it keeps its place invisibly.
    pub hidden: bool,
    /// The frame's grip holds the keyboard focus.
    pub focused: bool,
}

/// One widget as the board draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown<A> {
    /// The widget; for the picture or flight of a drag from outside the board, the drag's
    /// key ([`Self::external`]).
    pub id: String,
    /// Whether `id` is the key of a drag from outside the board.
    pub external: bool,
    /// Its area: on the board, the frame's; for a picture, the area it was picked up in (for
    /// a drag from outside the board, the area of the widget it stands for); for a flight,
    /// the area it lands in (none for a picture that shrinks into its source).
    pub area: Option<A>,
    /// On the board, its rectangle in its area's content coordinates, following a running
    /// FLIP; for a picture or a flight, its window rectangle now.
    pub rect: Rect,
    /// Where it is drawn.
    pub place: Place,
    /// How the frame is now.
    pub state: FrameState,
    /// The opacity and downward offset of a frame entering after a change.
    pub entering: Option<(f32, f32)>,
}

/// What a consumer draws for its widgets.
pub trait WidgetContent<A> {
    /// The content of `shown`, sized to `shown.rect`.
    fn content(&mut self, shown: &Shown<A>, window: &mut Window, cx: &mut App) -> AnyElement;

    /// The consumer's frame around `content` (a border, a title bar, the look of
    /// `shown.state`); the content alone by default.
    fn frame(
        &mut self,
        shown: &Shown<A>,
        content: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let _ = (shown, window, cx);
        content
    }

    /// The edit chrome of a frame on the board, asked only in edit mode; none by default.
    fn chrome(&mut self, shown: &Shown<A>) -> Option<Chrome> {
        let _ = shown;
        None
    }
}
