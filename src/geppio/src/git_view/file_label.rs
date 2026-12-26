//! A file in a row of Git's lists ([`super`]): its own name, then the folder it is in, lighter.
//! Where the row is narrow the end gives way, so files are told apart by their names. It is one
//! text in one element, since the lists draw every row they have.
use std::ops::Range;

use gpui::{
    Div, HighlightStyle, InteractiveElement, ParentElement, SharedString, Styled, StyledText, div,
};

use crate::i18n::{beside, own_path};

/// What stands between the name and the folder.
const GAP: &str = "  ";

/// The text of the file at `path`, which is written with `/`, as it is shown ([`beside`]), and
/// where the folder is in it. A folder's own path ends with a slash, which stays with its name.
fn label_text(path: &str) -> (SharedString, Range<usize>) {
    let end = path.strip_suffix('/').unwrap_or(path);
    let Some(slash) = end.rfind('/') else {
        let path = own_path(path);
        let none = path.len()..path.len();
        return (path, none);
    };
    let names = beside(&[&path[slash + 1..], &path[..slash]]);
    let text = names.join(GAP);
    let folder = names[0].len() + GAP.len()..text.len();
    (text.into(), folder)
}

/// The label of the file at `path`, for the start of the row `id`: it takes the room that the
/// rest of the row leaves.
pub(super) fn file_label(id: &SharedString, path: &str) -> Div {
    let (text, folder) = label_text(path);
    let lighter = HighlightStyle {
        fade_out: Some(0.25),
        ..HighlightStyle::default()
    };
    let folder = (!folder.is_empty()).then_some((folder, lighter));
    div()
        .debug_selector(|| format!("label-{id}"))
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(StyledText::new(text).with_highlights(folder))
}

#[cfg(test)]
mod tests {
    use super::label_text;

    #[test]
    fn a_label_is_the_name_and_then_the_folder_it_is_in() {
        for (path, name, folder) in [
            ("notes.txt", "notes.txt", ""),
            ("src/lib.rs", "lib.rs  ", "src"),
            ("a/b/c.txt", "c.txt  ", "a/b"),
            // A folder that Git does not follow yet.
            ("new/", "new/", ""),
            ("a/new/", "new/  ", "a"),
            // The mark takes a byte more than what it stands for.
            ("a\u{61c}b/c.txt", "c.txt  ", "a\u{fffd}b"),
            ("a\u{61c}b", "a\u{fffd}b", ""),
            // A folder is after its file, and not the other way around.
            ("1/\u{5d0}", "\u{5d0}\u{200e}  ", "1"),
            ("\u{5d0}/1", "1  ", "\u{5d0}\u{200e}"),
            ("1/\u{5d0}/", "\u{5d0}\u{200e}/  ", "1"),
            ("a/\u{5d0}/1/b.txt", "b.txt  ", "a/\u{5d0}\u{200e}/1"),
        ] {
            let (text, place) = label_text(path);
            assert_eq!(
                (&text[..place.start], &text[place]),
                (name, folder),
                "{path}"
            );
        }
    }
}
