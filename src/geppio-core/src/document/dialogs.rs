//! The native dialogs of the document flows: titles, the
//! message (main instruction), the detail, the buttons in order and the default button.
use geppio_i18n::{Msg, Text, TextArg};

/// One message box: `buttons[default]` is focused and Escape answers `cancel`. The view
/// renders every text in the current language; the detail may be a plain value (a path).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageBox {
    pub title: Msg,
    pub message: Text,
    pub detail: TextArg,
    pub buttons: &'static [Msg],
    pub default: usize,
    pub cancel: usize,
    /// `type: 'warning'` (else `'question'`).
    pub warning: bool,
}

/// The unsaved-changes decision (`decide`): Salvar, Descartar, Cancelar (default).
pub const UNSAVED_TITLE: Msg = Msg::DocumentsUnsavedChanges;
pub const SAVE: usize = 0;
pub const DISCARD: usize = 1;
pub const CANCEL: usize = 2;

/// `decide` for the document called `name` (its label); the file's path, when it has one,
/// disambiguates.
pub fn unsaved(name: &str, path: Option<&str>) -> MessageBox {
    let detail = match path {
        Some(path) => Text::new(Msg::DocumentsUnsavedDetailFile).arg(path),
        None => Text::new(Msg::DocumentsUnsavedDetail),
    };
    MessageBox {
        title: UNSAVED_TITLE,
        message: Text::new(Msg::DocumentsUnsavedMessage).arg(name),
        detail: detail.into(),
        buttons: &[Msg::CommonSave, Msg::CommonDiscard, Msg::CommonCancel],
        default: CANCEL,
        cancel: CANCEL,
        warning: false,
    }
}

/// Cancelar (default), Substituir.
pub fn overwrite(path: &str) -> MessageBox {
    MessageBox {
        title: Msg::DocumentsReplaceFileTitle,
        message: Text::new(Msg::DocumentsReplaceFileMessage),
        detail: TextArg::Plain(path.to_owned()),
        buttons: &[Msg::CommonCancel, Msg::CommonReplace],
        default: 0,
        cancel: 0,
        warning: true,
    }
}

/// The reload's discard confirmation: Cancelar (default), Descartar rascunho e recarregar.
pub fn reload() -> MessageBox {
    MessageBox {
        title: Msg::DocumentsReloadFromDisk,
        message: Text::new(Msg::DocumentsReloadMessage),
        detail: Msg::DocumentsReloadDetail.into(),
        buttons: &[Msg::CommonCancel, Msg::DocumentsDiscardAndReload],
        default: 0,
        cancel: 0,
        warning: true,
    }
}

/// The file pickers' titles and button labels.
pub const OPEN_TITLE: Msg = Msg::DocumentsOpenTextFileTitle;
pub const OPEN_BUTTON: Msg = Msg::CommonOpen;
pub const STANDALONE_TITLE: Msg = Msg::DocumentsOpenSingleFileTitle;
pub const STANDALONE_BUTTON: Msg = Msg::DocumentsOpenFile;
pub const SAVE_AS_TITLE: Msg = Msg::DocumentsSaveAsTitle;
pub const SAVE_AS_BUTTON: Msg = Msg::DocumentsChooseDestination;

#[cfg(test)]
mod tests {
    use super::*;
    use geppio_i18n::Locale;

    #[test]
    fn decisions_default_to_cancel() {
        let d = unsaved("docs/LEIA-ME.md", Some(r"C:\p\docs\LEIA-ME.md"));
        assert_eq!(
            d.message.render(Locale::PtBr),
            "Salvar as alterações de docs/LEIA-ME.md antes de continuar?"
        );
        assert_eq!(
            d.detail.render(Locale::PtBr),
            "Arquivo: C:\\p\\docs\\LEIA-ME.md\n\nCancelar mantém as abas e os rascunhos abertos. Nenhum outro arquivo será salvo automaticamente."
        );
        assert_eq!(d.buttons[d.default], Msg::CommonCancel);
        assert_eq!(
            unsaved("Sem título 1", None).detail.render(Locale::PtBr),
            "Cancelar mantém as abas e os rascunhos abertos. Nenhum outro arquivo será salvo automaticamente."
        );
        assert_eq!(overwrite("x").buttons[0], Msg::CommonCancel);
        assert_eq!(
            overwrite(r"C:\a{0}.txt").detail,
            TextArg::Plain(r"C:\a{0}.txt".into())
        );
        assert_eq!(reload().buttons[reload().default], Msg::CommonCancel);
    }
}
