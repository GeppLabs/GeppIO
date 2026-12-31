//! Where the keyboard is, is shown by the library's ring (`geppui::Ring`): a shadow that is wider than
//! its control looks like one only behind an opaque ground. Without such a ground it fills the control,
//! and its words are lost.

use crate::report::Violation;
use crate::rust_source::{find_word, line_of, strip};

/// GeppIO's own sources; GeppUI has a test for its own.
const OWN: &str = "src/";
/// What makes a shadow wider or narrower than what has it.
const SPREAD: &str = "spread_radius";
/// The same in the library's own kind of shadow (`geppui::Shadow`).
const FIELD: &str = "spread";
/// A shadow of another width that does not say where the keyboard is.
struct Other {
    file: &'static str,
    /// The variable that sets the width there, which says what it is for.
    by: &'static str,
    /// What the shadow is.
    what: &'static str,
}
/// All there are.
const OTHERS: [Other; 4] = [
    Other {
        file: "src/geppio/src/compositions_view.rs",
        by: "under_drag",
        what: "the shadow under a composition that is dragged",
    },
    Other {
        file: "src/geppio/src/edit_chrome.rs",
        by: "under_pointer",
        what: "the outline of a button of Edit's banner under the pointer",
    },
    Other {
        file: "src/geppio/src/edit_view.rs",
        by: "slot_pulse",
        what: "the pulse of the slot that was chosen",
    },
    Other {
        file: "src/geppio/src/widgets.rs",
        by: "refused",
        what: "the line around a widget that cannot stay where it was put",
    },
];
/// The look of a control that the keyboard is on.
const LOOK: &str = "focus_visible";
const SHADOW: &str = "shadow";

/// A focus ring that is drawn as a shadow, tests included: a control's look for the keyboard with a shadow,
/// and any spread shadow that is not one of [`OTHERS`], of the framework's kind or of the library's.
/// Comments and strings may say it.
pub fn check_focus_rings(path: &str, source: &str) -> Vec<Violation> {
    if !path.starts_with(OWN) {
        return Vec::new();
    }
    let code = strip(source);
    let mut violations = check_spreads(path, &code);
    violations.extend(check_fields(path, &code));
    let looks = find_word(&code, LOOK).into_iter();
    let looks =
        looks.filter(|at| !find_word(arguments(&code[at + LOOK.len()..]), SHADOW).is_empty());
    violations.extend(looks.map(|at| {
        let message = format!(
            "`{LOOK}` with a shadow draws a focus ring by hand; use `geppui::Ring` \
             (docs/architecture/crates.md)"
        );
        Violation::at(path, line_of(&code, at), message)
    }));
    violations
}

/// Each spread shadow that is not one of [`OTHERS`], each of which is there once; and each of
/// [`OTHERS`] that the file has no more, so that the list stays true.
fn check_spreads(path: &str, code: &str) -> Vec<Violation> {
    let mut known: Vec<&Other> = OTHERS.iter().filter(|other| other.file == path).collect();
    let mut violations = Vec::new();
    for at in find_word(code, SPREAD) {
        let width = arguments(&code[at + SPREAD.len()..]);
        let width = width.strip_prefix('(').unwrap_or(width).trim();
        if let Some(own) = known.iter().position(|other| other.by == width) {
            known.remove(own);
            continue;
        }
        let message = format!(
            "`{SPREAD}({width})` is no shadow that the check knows; a focus ring is \
             `geppui::Ring` (docs/architecture/crates.md)"
        );
        violations.push(Violation::at(path, line_of(code, at), message));
    }
    violations.extend(known.into_iter().map(|other| {
        let message = format!("no `{SPREAD}({})`: {}", other.by, other.what);
        Violation::at(path, 1, message)
    }));
    violations
}

/// Each `geppui::Shadow` whose spread is not written as zero: none of GeppIO's has one. It sees a field
/// that is given its value there, not one that takes that of a variable with its own name.
fn check_fields(path: &str, code: &str) -> Vec<Violation> {
    let found = find_word(code, FIELD).into_iter().filter_map(|at| {
        let width = code[at + FIELD.len()..].trim_start().strip_prefix(':')?;
        let width = width.split([',', '}', '\n']).next()?.trim();
        // The second is a type, that of a parameter with this name.
        if ["0.0", "f32"].contains(&width) {
            return None;
        }
        let message = format!(
            "`{FIELD}: {width}` makes a shadow of another width; a focus ring is `geppui::Ring` \
             (docs/architecture/crates.md)"
        );
        Some(Violation::at(path, line_of(code, at), message))
    });
    found.collect()
}

/// What is between the parentheses that `code` begins with.
fn arguments(code: &str) -> &str {
    let mut open = 0_usize;
    for (at, character) in code.char_indices() {
        match character {
            '(' => open += 1,
            ')' => open = open.saturating_sub(1),
            _ => {}
        }
        if open == 0 {
            return &code[..at];
        }
    }
    code
}
