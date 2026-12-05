//! Quick Open's pure parts: the ranking, the limits and the dialog's texts.

use geppio_i18n::{Msg, Text};

use super::text::Matcher;
use super::{Status, valid_query};

/// `QUICK_OPEN_LIMITS.results`: names per reply.
pub const RESULTS: usize = 200;
/// The inventory's serialized budget, witnesses included.
pub const METADATA_BYTES: usize = 1024 * 1024;
/// The first term waits this long before the inventory starts.
pub const DEBOUNCE_MS: u64 = 150;
/// A running inventory is read again after this long.
pub const POLL_MS: u64 = 100;

pub const LABEL: Msg = Msg::QuickOpenCommand;
pub const TITLE: Msg = Msg::QuickOpenTitle;
pub const FIELD: Msg = Msg::QuickOpenField;
pub const LIST: Msg = Msg::QuickOpenResults;
pub const INVALID: Msg = Msg::QuickOpenInvalid;

/// UTF-16 code unit order (the `<` order of UTF-16 strings).
fn compare_utf16(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// Basename prefix, then basename substring, then relative-path substring;
/// ties by the lowercased then the original spelling (UTF-16 order, locale-independent). The
/// query is literal and folds case like content search; accents are kept. At most
/// [`RESULTS`] items, and whether more matched.
pub fn rank<'a, T>(items: &'a [T], file: impl Fn(&T) -> &str, query: &str) -> (Vec<&'a T>, bool) {
    if !valid_query(query) {
        return (Vec::new(), false);
    }
    let Some(matcher) = Matcher::new(query, false) else {
        return (Vec::new(), false);
    };
    let mut hits: Vec<(u8, String, &T)> = Vec::new();
    for item in items {
        let name = file(item);
        let basename = name.rsplit('/').next().unwrap_or(name);
        let rank = match matcher.find_at(basename, 0) {
            Some((0, _)) => 0,
            Some(_) => 1,
            None if matcher.is_match(name) => 2,
            None => continue,
        };
        hits.push((rank, name.to_lowercase(), item));
    }
    hits.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| compare_utf16(&a.1, &b.1))
            .then_with(|| compare_utf16(file(a.2), file(b.2)))
    });
    let truncated = hits.len() > RESULTS;
    (
        hits.into_iter()
            .take(RESULTS)
            .map(|(_, _, item)| item)
            .collect(),
        truncated,
    )
}

/// `{n} arquivo(s)`: the singular for exactly one.
fn count(items: usize) -> Text {
    Text::count(items, Msg::QuickOpenFilesOne, Msg::QuickOpenFilesOther)
}

/// The dialog's status line (`role="status"`). `page` is the last reply: its status, how
/// many names it holds and whether it was truncated.
pub fn status_line(
    opening: bool,
    error: Option<&Text>,
    query: &str,
    page: Option<(Status, usize, bool)>,
) -> Text {
    let line = if opening {
        Text::new(Msg::QuickOpenOpening)
    } else if let Some(error) = error {
        error.clone()
    } else if query.is_empty() {
        Text::new(Msg::QuickOpenPrompt)
    } else {
        match page {
            None | Some((Status::Running, _, _)) => Text::new(Msg::QuickOpenSearching),
            Some((Status::Failed, _, _)) => Text::new(Msg::QuickOpenFailed),
            Some((Status::Partial, items, _)) => Text::new(Msg::QuickOpenPartial).arg(count(items)),
            Some((_, 0, _)) => Text::new(Msg::QuickOpenNone),
            Some((_, items, _)) => count(items),
        }
    };
    if page.is_some_and(|(_, _, truncated)| truncated) {
        Text::new(Msg::QuickOpenTruncated).arg(line).arg(RESULTS)
    } else {
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranked(files: &[&str], query: &str) -> (Vec<String>, bool) {
        let (items, truncated) = rank(files, |f| f, query);
        (
            items.into_iter().map(|f| (*f).to_owned()).collect(),
            truncated,
        )
    }

    #[test]
    fn ranking_follows_the_recorded_order() {
        // Prefix, substring, path; lexical ties.
        let files = [
            "src/util/formatar.ts",
            "src/util/manual.txt",
            "docs/guia.md",
            "src/main.ts",
            "notas.txt",
        ];
        assert_eq!(
            ranked(&files, "ma").0,
            ["src/main.ts", "src/util/manual.txt", "src/util/formatar.ts"]
        );
        // A path-only match ranks last.
        assert_eq!(
            ranked(&["util/zeta.ts", "src/utilidades.ts", "util.rs"], "util").0,
            ["src/utilidades.ts", "util.rs", "util/zeta.ts"]
        );
        // Case folds for the match; ties use the folded spelling, then the original.
        assert_eq!(
            ranked(&["b/Main.ts", "a/main.ts", "A/main.ts"], "MAIN").0,
            ["A/main.ts", "a/main.ts", "b/Main.ts"]
        );
        // Accents are kept and punctuation is literal.
        assert_eq!(ranked(&["ação.txt", "acao.txt"], "ação").0, ["ação.txt"]);
        assert_eq!(ranked(&["a.b", "axb"], "a.b").0, ["a.b"]);
        assert_eq!(ranked(&["a(b).ts"], "(b)").0, ["a(b).ts"]);
        // Invalid queries match nothing.
        assert_eq!(ranked(&files, "").0, Vec::<String>::new());
        assert_eq!(ranked(&files, "a\nb").0, Vec::<String>::new());
    }

    #[test]
    fn utf16_order_breaks_ties() {
        // An astral character sorts after U+FF5E in code points but before it in UTF-16.
        let (items, _) = ranked(&["x\u{FF5E}", "x\u{1F600}"], "x");
        assert_eq!(items, ["x\u{1F600}", "x\u{FF5E}"]);
    }

    #[test]
    fn at_most_two_hundred_results() {
        let files: Vec<String> = (0..250).map(|i| format!("f{i:03}.txt")).collect();
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        let (items, truncated) = ranked(&refs, "f");
        assert_eq!(items.len(), 200);
        assert!(truncated);
        assert_eq!(items[0], "f000.txt");
    }

    #[test]
    fn status_texts() {
        let line = |opening: bool,
                    error: Option<&Text>,
                    query: &str,
                    page: Option<(Status, usize, bool)>| {
            status_line(opening, error, query, page).render(geppio_i18n::Locale::PtBr)
        };
        assert_eq!(
            line(false, None, "", None),
            "Digite parte do nome ou do caminho do arquivo."
        );
        assert_eq!(line(false, None, "ma", None), "Procurando arquivos…");
        assert_eq!(
            line(false, None, "ma", Some((Status::Running, 3, false))),
            "Procurando arquivos…"
        );
        assert_eq!(
            line(false, None, "ma", Some((Status::Complete, 3, false))),
            "3 arquivos"
        );
        assert_eq!(
            line(false, None, "ma", Some((Status::Complete, 1, false))),
            "1 arquivo"
        );
        assert_eq!(
            line(false, None, "zz", Some((Status::Complete, 0, false))),
            "Nenhum arquivo encontrado."
        );
        assert_eq!(
            line(false, None, "a", Some((Status::Partial, 200, true))),
            "Listagem parcial · 200 arquivos · Exibindo os primeiros 200 resultados."
        );
        assert_eq!(
            line(false, None, "a", Some((Status::Failed, 0, false))),
            "Não foi possível concluir a listagem."
        );
        let invalid = Text::new(INVALID);
        assert_eq!(line(true, Some(&invalid), "a", None), "Abrindo arquivo…");
        assert_eq!(status_line(false, Some(&invalid), "a\n", None), invalid);
        assert_eq!(
            status_line(false, None, "a", Some((Status::Partial, 1, true)))
                .render(geppio_i18n::Locale::En),
            "Partial listing · 1 file · Showing the first 200 results."
        );
    }
}
