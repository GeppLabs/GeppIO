//! A question by which a person allows something has GeppIO's own words, so one module of the
//! interface asks them, and a list of them is a list of its functions. The check finds a question
//! that is drawn elsewhere; it is no wall, since the module's own review is what looks at the words.

use crate::report::Violation;
use crate::rust_source::{find_word, is_identifier_char, line_of, strip};

/// The one module that draws them, and its tests.
const OWNERS: [&str; 2] = [
    "src/geppio-app-core/src/protected.rs",
    "src/geppio-app-core/src/protected/",
];
/// The library's own files.
const LIBRARIES: &str = "../GeppUI/";
const LIBRARY: &str = "geppui";
/// What draws a question, and its module.
const QUESTION: [&str; 2] = ["question", "Question"];

/// A file outside [`OWNERS`] that takes the question from the library, tests included: by its path,
/// in a `use`, or with all the library has. Comments and strings may say it.
pub fn check_questions(path: &str, source: &str) -> Vec<Violation> {
    let owned = OWNERS.iter().any(|owner| path.starts_with(owner));
    if owned || path.starts_with(LIBRARIES) {
        return Vec::new();
    }
    let code = strip(source);
    let named = find_word(&code, LIBRARY).into_iter();
    named
        .filter(|at| takes_question(&code[at + LIBRARY.len()..]))
        .map(|at| {
            let message = format!(
                "a question that allows something is asked by `{}` alone, in GeppIO's own words; \
                 give it a function there (docs/architecture/plugins.md)",
                OWNERS[0]
            );
            Violation::at(path, line_of(&code, at), message)
        })
        .collect()
}

/// Whether the path that goes on with `after`, behind the library's name, leads to the question or
/// gives the library another name. A path with a raw name or with a macro's variable is one: what it
/// leads to is not written there.
fn takes_question(after: &str) -> bool {
    if after.trim_start().starts_with("as ") {
        return true;
    }
    let Some(taken) = after.strip_prefix("::") else {
        return false;
    };
    let taken = if taken.starts_with('{') {
        group(taken)
    } else {
        let part = |c: char| is_identifier_char(c) || matches!(c, ':' | '*' | '#' | '$');
        taken.split(|c| !part(c)).next().unwrap_or_default()
    };
    if taken.contains("r#") || taken.contains('$') {
        return true;
    }
    let mut items = taken.split([',', '{', '}']).map(str::trim);
    items.any(|item| item == "*" || item.starts_with("self as "))
        || QUESTION
            .iter()
            .any(|name| !find_word(taken, name).is_empty())
}

/// The group in braces that `text` begins with.
fn group(text: &str) -> &str {
    let mut depth = 0_usize;
    for (at, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 1 => return &text[..at],
            '}' => depth -= 1,
            _ => {}
        }
    }
    text
}
