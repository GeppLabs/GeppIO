//! The texts GeppUI's primitives show on their own: a dialog's close button, a framed text
//! input's clear button, the message of a required field left empty, a spacing guide's
//! measure and the code editor's texts.
//!
//! They are English by default. A host that shows another language installs its own with
//! [`Labels::install`] (again whenever its language changes); every primitive reads them
//! when it draws, so a primitive drawn before any install shows the English defaults. A
//! text a caller passes to one element (a dialog's [`crate::Dialog::close_label`], the
//! message of a [`crate::validation_bubble`]) wins over these.
use std::sync::LazyLock;

use gpui::{App, Global, SharedString};

use crate::editor::EditorLabels;

/// Every text GeppUI shows without its caller passing it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Labels {
    /// The close button of a dialog: its accessible name and tooltip.
    pub close: SharedString,
    /// The clear button of a framed text input ([`crate::InputFrame`]): its accessible name
    /// and tooltip.
    pub clear: SharedString,
    /// The validation message of a required field left empty.
    pub value_missing: SharedString,
    /// The measure on a spacing guide while a widget moves: `{0}` is the gap in CSS pixels.
    pub spacing: SharedString,
    /// The code editor and its find widget.
    pub editor: EditorLabels,
}

impl Default for Labels {
    /// The English texts.
    fn default() -> Self {
        Self {
            close: "Close".into(),
            clear: "Clear".into(),
            value_missing: "Please fill out this field.".into(),
            spacing: "{0}px".into(),
            editor: EditorLabels::default(),
        }
    }
}

impl Global for Labels {}

impl Labels {
    /// Makes these the texts of every primitive of the application.
    pub fn install(self, cx: &mut App) {
        cx.set_global(self);
    }

    /// The spacing guide's measure for a gap of `gap` CSS pixels.
    pub fn spacing(&self, gap: f32) -> String {
        fill(&self.spacing, &[&gap.to_string()])
    }
}

/// What a primitive reads when the host installed no labels.
static DEFAULT: LazyLock<Labels> = LazyLock::new(Labels::default);

/// The installed labels, or the English defaults when none were installed.
pub fn labels(cx: &App) -> &Labels {
    cx.try_global::<Labels>().unwrap_or(&DEFAULT)
}

/// `text` with each `{n}` replaced by `values[n]`, in one pass: a value that itself holds a
/// placeholder stays as written, and a placeholder without a value stays too.
pub(crate) fn fill(text: &str, values: &[&str]) -> String {
    let mut out = String::with_capacity(text.len() + values.iter().map(|v| v.len()).sum::<usize>());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let tail = &rest[open..];
        let value = tail.find('}').and_then(|close| {
            let index: usize = tail[1..close].parse().ok()?;
            Some((values.get(index)?, close))
        });
        match value {
            Some((value, close)) => {
                out.push_str(value);
                rest = &tail[close + 1..];
            }
            None => {
                out.push('{');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_fill_in_one_pass() {
        assert_eq!(fill("{0} of {1}", &["3", "12"]), "3 of 12");
        assert_eq!(fill("{1} / {0}", &["a", "b"]), "b / a");
        assert_eq!(fill("{0}", &["{1}", "x"]), "{1}");
        assert_eq!(fill("{2} {x} {", &["a"]), "{2} {x} {");
        assert_eq!(Labels::default().spacing(12.0), "12px");
        assert_eq!(Labels::default().spacing(7.5), "7.5px");
    }
}
