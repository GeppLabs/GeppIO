//! A widget catalog category's icon and automation id word. Categories are messages; the
//! id word is fixed data, the same in every language.
use crate::i18n::Msg;

/// `WidgetIcon` for a category: any other category (files and editor, terminal and tasks,
/// plugins) is the document glyph; every category (`None`) is the grid.
pub fn glyph(category: Option<Msg>) -> &'static str {
    match category {
        None => "squares-2x2",
        Some(Msg::CatalogCategoryIndicators) => "chart-bar",
        Some(Msg::CommonOrganization) => "queue-list",
        Some(Msg::CommonNotes) => "clipboard-document-list",
        Some(Msg::CommonDevelopment) => "code-bracket",
        Some(_) => "document-text",
    }
}

/// The automation id word of a category (`catalog-category-{word}`), `all` for every
/// category.
pub fn key(category: Option<Msg>) -> &'static str {
    match category {
        None => "all",
        Some(Msg::CatalogCategoryIndicators) => "indicadores",
        Some(Msg::CommonOrganization) => "organizacao",
        Some(Msg::CommonNotes) => "anotacoes",
        Some(Msg::CommonDevelopment) => "desenvolvimento",
        Some(Msg::CatalogCategoryFilesEditor) => "arquivos-editor",
        Some(Msg::CatalogCategoryTerminalTasks) => "terminal-tarefas",
        Some(Msg::CatalogCategoryPlugins) => "plugins",
        Some(other) => other.id(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_words_do_not_follow_the_language() {
        assert_eq!(key(None), "all");
        assert_eq!(key(Some(Msg::CommonOrganization)), "organizacao");
        assert_eq!(key(Some(Msg::CommonNotes)), "anotacoes");
        assert_eq!(glyph(Some(Msg::CatalogCategoryPlugins)), "document-text");
        assert_eq!(glyph(None), "squares-2x2");
    }
}
