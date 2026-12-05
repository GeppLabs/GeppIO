//! The element ids of one board. Every id the component draws derives from them, so two
//! boards in one window never share one: a board made with [`BoardIds::new`] starts each id
//! with its own id and a hyphen (`notes-board-frame-clock`). The only board of a window may
//! go without the prefix ([`BoardIds::sole`]: `frame-clock`). The widget's part of an id is
//! its model id as automation words ([`geppui::automation::id_part`]).
use geppui::automation::id_part;
use geppui_board::Direction;
use gpui::SharedString;

/// The element ids of one board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardIds {
    /// The prefix of every id (`None` for the only board of a window).
    scope: Option<SharedString>,
}

impl BoardIds {
    /// The ids of the board `id`: each starts with `{id}-`. `id` is a well-formed automation
    /// id chosen by the consumer.
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self {
            scope: Some(id.into()),
        }
    }

    /// The ids of the only board of a window: no prefix.
    pub fn sole() -> Self {
        Self { scope: None }
    }

    fn scoped(&self, name: String) -> SharedString {
        match &self.scope {
            Some(scope) => SharedString::from(format!("{scope}-{name}")),
            None => SharedString::from(name),
        }
    }

    /// The board itself, for the consumer's element around its areas: its own id, or
    /// `board` for the only board of a window.
    pub fn board(&self) -> SharedString {
        self.scope.clone().unwrap_or_else(|| "board".into())
    }

    /// The container of the consumer's area named `area`: `area-{area}`.
    pub fn area(&self, area: &str) -> SharedString {
        self.scoped(format!("area-{}", id_part(area)))
    }

    /// The frame box of `widget`: `frame-{widget}`.
    pub fn frame(&self, widget: &str) -> SharedString {
        self.scoped(format!("frame-{}", id_part(widget)))
    }

    /// The hover group of the frame of `widget` (a grip shows while it is hovered). Not an
    /// automation id: the widget's model id is kept as it is.
    pub fn group(&self, widget: &str) -> SharedString {
        self.scoped(format!("frame-{widget}"))
    }

    /// The move heading across the top of the frame of `widget`: `heading-{widget}`.
    pub fn heading(&self, widget: &str) -> SharedString {
        self.scoped(format!("heading-{}", id_part(widget)))
    }

    /// The resize zone of `widget` towards `direction`: `resize-{widget}-{direction}`.
    pub fn resize(&self, widget: &str, direction: Direction) -> SharedString {
        self.scoped(format!("resize-{}-{}", id_part(widget), direction.as_str()))
    }

    /// The grip of `widget`: `grip-{widget}`.
    pub fn grip(&self, widget: &str) -> SharedString {
        self.scoped(format!("grip-{}", id_part(widget)))
    }

    /// The guide shown `index`-th (from 1) while a gesture snaps: `guide-{index}`.
    pub fn guide(&self, index: usize) -> SharedString {
        self.scoped(format!("guide-{index}"))
    }
}

impl From<&str> for BoardIds {
    /// The ids of the board `id` ([`BoardIds::new`]).
    fn from(id: &str) -> Self {
        Self::new(SharedString::from(id.to_owned()))
    }
}

impl From<String> for BoardIds {
    /// The ids of the board `id` ([`BoardIds::new`]).
    fn from(id: String) -> Self {
        Self::new(id)
    }
}

impl From<SharedString> for BoardIds {
    /// The ids of the board `id` ([`BoardIds::new`]).
    fn from(id: SharedString) -> Self {
        Self::new(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_take_the_board_prefix_or_none() {
        let two = BoardIds::new("left");
        assert_eq!(two.frame("host:notes"), "left-frame-host-notes");
        assert_eq!(two.heading("notes"), "left-heading-notes");
        assert_eq!(two.resize("notes", Direction::Se), "left-resize-notes-se");
        assert_eq!(two.grip("notes"), "left-grip-notes");
        assert_eq!(two.guide(2), "left-guide-2");
        assert_eq!(two.area("Main"), "left-area-main");
        assert_eq!(two.board(), "left");
        // The hover group keeps the model id.
        assert_eq!(two.group("host:notes"), "left-frame-host:notes");
        let one = BoardIds::sole();
        assert_eq!(one.frame("host:notes"), "frame-host-notes");
        assert_eq!(one.grip("notes"), "grip-notes");
        assert_eq!(one.group("notes"), "frame-notes");
        assert_eq!(one.board(), "board");
        for id in [
            two.frame("a b"),
            one.resize("a:b", Direction::N),
            one.guide(1),
            two.area("x"),
        ] {
            assert!(geppui::automation::well_formed(&id), "{id}");
        }
    }
}
