//! What a completed gesture did, for assistive technology. [`crate::BoardView`] keeps the
//! announcement of the last gesture that ended (a commit, a transfer, an insertion, a drop
//! on a target, a cancel or a refusal) with the widget's new rectangle; the consumer turns
//! it into a sentence in its language ([`Announcement::english`] is the default) and gives
//! it to the frame's grip ([`crate::KeyboardChrome::description`]), where assistive
//! technology reads it as the grip's description.
use geppui::Rect;
use geppui_board::Refusal;

/// What the last completed gesture of a board did.
#[derive(Clone, Debug, PartialEq)]
pub enum Announcement<A> {
    /// The widget moved inside its area.
    Moved {
        /// The widget.
        widget: String,
        /// Its area.
        area: A,
        /// Its new rectangle, in the area's content coordinates.
        rect: Rect,
    },
    /// The widget was resized.
    Resized {
        /// The widget.
        widget: String,
        /// Its area.
        area: A,
        /// Its new rectangle, in the area's content coordinates.
        rect: Rect,
    },
    /// The widget moved into another area.
    Transferred {
        /// The widget.
        widget: String,
        /// Its new area.
        area: A,
        /// Its rectangle there, in the area's content coordinates.
        rect: Rect,
    },
    /// A drag from outside the board placed a widget.
    Added {
        /// The new widget.
        widget: String,
        /// Its area.
        area: A,
        /// Its rectangle, in the area's content coordinates.
        rect: Rect,
    },
    /// The widget was dropped on one of the consumer's targets.
    Dropped {
        /// The widget.
        widget: String,
        /// The target.
        target: String,
    },
    /// The gesture ended without a change.
    Cancelled {
        /// The widget.
        widget: String,
    },
    /// The model refused the gesture: the widget is where it was.
    Refused {
        /// The widget.
        widget: String,
        /// Why.
        refusal: Refusal,
    },
}

impl<A> Announcement<A> {
    /// The widget the announcement is about.
    pub fn widget(&self) -> &str {
        match self {
            Self::Moved { widget, .. }
            | Self::Resized { widget, .. }
            | Self::Transferred { widget, .. }
            | Self::Added { widget, .. }
            | Self::Dropped { widget, .. }
            | Self::Cancelled { widget }
            | Self::Refused { widget, .. } => widget,
        }
    }

    /// The default sentence, in English, about the widget the consumer calls `name`:
    /// positions and sizes in whole CSS pixels.
    pub fn english(&self, name: &str) -> String {
        match self {
            Self::Moved { rect, .. } => {
                format!("{name} moved to {}, {}.", whole(rect.x), whole(rect.y))
            }
            Self::Resized { rect, .. } => {
                format!("{name} resized to {} by {}.", whole(rect.w), whole(rect.h))
            }
            Self::Transferred { rect, .. } => format!(
                "{name} moved to another area, at {}, {}.",
                whole(rect.x),
                whole(rect.y)
            ),
            Self::Added { rect, .. } => {
                format!("{name} added at {}, {}.", whole(rect.x), whole(rect.y))
            }
            Self::Dropped { .. } => format!("{name} placed."),
            Self::Cancelled { .. } => format!("{name}: change cancelled."),
            Self::Refused { .. } => format!("{name} stays where it was."),
        }
    }
}

/// `value` rounded to a whole number, without a negative zero.
fn whole(value: f32) -> String {
    let rounded = value.round();
    if rounded == 0.0 {
        "0".to_owned()
    } else {
        format!("{rounded}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_english_sentences_round_to_whole_pixels() {
        let moved = Announcement::Moved {
            widget: "notes".into(),
            area: 0u8,
            rect: Rect::new(120.4, -0.2, 220.0, 140.0),
        };
        assert_eq!(moved.widget(), "notes");
        assert_eq!(moved.english("Notes"), "Notes moved to 120, 0.");
        let resized = Announcement::Resized {
            widget: "notes".into(),
            area: 0u8,
            rect: Rect::new(0.0, 0.0, 230.6, 150.0),
        };
        assert_eq!(resized.english("Notes"), "Notes resized to 231 by 150.");
        let refused: Announcement<u8> = Announcement::Refused {
            widget: "notes".into(),
            refusal: Refusal::Full,
        };
        assert_eq!(refused.english("Notes"), "Notes stays where it was.");
    }
}
