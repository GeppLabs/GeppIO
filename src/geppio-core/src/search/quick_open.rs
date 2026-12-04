//! Quick Open's pure parts: the ranking, the limits and the dialog's texts.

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

pub const LABEL: &str = "Abrir arquivo do projeto...";
pub const TITLE: &str = "Abrir arquivo do projeto";
pub const FIELD: &str = "Nome ou caminho relativo";
pub const LIST: &str = "Arquivos encontrados";
pub const INVALID: &str = "Informe um nome sem quebras de linha ou caracteres de controle.";
pub const OPEN_FAILED: &str = "Não foi possível abrir o arquivo.";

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

/// `{n} arquivo(s)`.
fn count(items: usize) -> String {
    format!(
        "{items}{}",
        if items == 1 { " arquivo" } else { " arquivos" }
    )
}

/// The dialog's status line (`role="status"`). `page` is the last reply: its status, how
/// many names it holds and whether it was truncated.
pub fn status_line(
    opening: bool,
    error: Option<&str>,
    query: &str,
    page: Option<(Status, usize, bool)>,
) -> String {
    let mut line = if opening {
        "Abrindo arquivo…".to_owned()
    } else if let Some(error) = error {
        error.to_owned()
    } else if query.is_empty() {
        "Digite parte do nome ou do caminho do arquivo.".to_owned()
    } else {
        match page {
            None | Some((Status::Running, _, _)) => "Procurando arquivos…".to_owned(),
            Some((Status::Failed, _, _)) => "Não foi possível concluir a listagem.".to_owned(),
            Some((Status::Partial, items, _)) => format!("Listagem parcial · {}", count(items)),
            Some((_, 0, _)) => "Nenhum arquivo encontrado.".to_owned(),
            Some((_, items, _)) => count(items),
        }
    };
    if page.is_some_and(|(_, _, truncated)| truncated) {
        line.push_str(&format!(" · Exibindo os primeiros {RESULTS} resultados."));
    }
    line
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
        assert_eq!(
            status_line(false, None, "", None),
            "Digite parte do nome ou do caminho do arquivo."
        );
        assert_eq!(status_line(false, None, "ma", None), "Procurando arquivos…");
        assert_eq!(
            status_line(false, None, "ma", Some((Status::Running, 3, false))),
            "Procurando arquivos…"
        );
        assert_eq!(
            status_line(false, None, "ma", Some((Status::Complete, 3, false))),
            "3 arquivos"
        );
        assert_eq!(
            status_line(false, None, "ma", Some((Status::Complete, 1, false))),
            "1 arquivo"
        );
        assert_eq!(
            status_line(false, None, "zz", Some((Status::Complete, 0, false))),
            "Nenhum arquivo encontrado."
        );
        assert_eq!(
            status_line(false, None, "a", Some((Status::Partial, 200, true))),
            "Listagem parcial · 200 arquivos · Exibindo os primeiros 200 resultados."
        );
        assert_eq!(
            status_line(false, None, "a", Some((Status::Failed, 0, false))),
            "Não foi possível concluir a listagem."
        );
        assert_eq!(status_line(true, Some("x"), "a", None), "Abrindo arquivo…");
        assert_eq!(status_line(false, Some(INVALID), "a\n", None), INVALID);
    }
}
