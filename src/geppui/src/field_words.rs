//! Character and word boundaries of a single-line text field: a word is a run of
//! non-whitespace characters.

pub(crate) fn prev_boundary(text: &str, at: usize) -> usize {
    text[..at].char_indices().next_back().map_or(0, |(i, _)| i)
}

pub(crate) fn next_boundary(text: &str, at: usize) -> usize {
    text[at..]
        .chars()
        .next()
        .map_or(text.len(), |c| at + c.len_utf8())
}

/// Start of the word before `at` (whitespace, then a run of non-whitespace).
pub fn word_start(text: &str, at: usize) -> usize {
    let mut i = at;
    while i > 0
        && text[prev_boundary(text, i)..i]
            .chars()
            .all(char::is_whitespace)
    {
        i = prev_boundary(text, i);
    }
    while i > 0
        && !text[prev_boundary(text, i)..i]
            .chars()
            .all(char::is_whitespace)
    {
        i = prev_boundary(text, i);
    }
    i
}

/// End of the word after `at`.
pub fn word_end(text: &str, at: usize) -> usize {
    let mut i = at;
    while i < text.len()
        && text[i..next_boundary(text, i)]
            .chars()
            .all(char::is_whitespace)
    {
        i = next_boundary(text, i);
    }
    while i < text.len()
        && !text[i..next_boundary(text, i)]
            .chars()
            .all(char::is_whitespace)
    {
        i = next_boundary(text, i);
    }
    i
}
