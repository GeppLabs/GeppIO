//! The native dialogs of the document flows: titles, the
//! message (main instruction), the detail, the buttons in order and the default button.

/// One message box: `buttons[default]` is focused and Escape answers `cancel`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageBox {
    pub title: &'static str,
    pub message: String,
    pub detail: String,
    pub buttons: &'static [&'static str],
    pub default: usize,
    pub cancel: usize,
    /// `type: 'warning'` (else `'question'`).
    pub warning: bool,
}

/// The unsaved-changes decision (`decide`): Salvar, Descartar, Cancelar (default).
pub const UNSAVED_TITLE: &str = "Alterações não salvas";
pub const SAVE: usize = 0;
pub const DISCARD: usize = 1;
pub const CANCEL: usize = 2;

/// `decide` for the document called `name` (its label); the file's path, when it has one,
/// disambiguates.
pub fn unsaved(name: &str, path: Option<&str>) -> MessageBox {
    let file = path.map_or(String::new(), |p| format!("Arquivo: {p}\n\n"));
    MessageBox {
        title: UNSAVED_TITLE,
        message: format!("Salvar as alterações de {name} antes de continuar?"),
        detail: format!(
            "{file}Cancelar mantém as abas e os rascunhos abertos. Nenhum outro arquivo será salvo automaticamente."
        ),
        buttons: &["Salvar", "Descartar", "Cancelar"],
        default: CANCEL,
        cancel: CANCEL,
        warning: false,
    }
}

/// Cancelar (default), Substituir.
pub fn overwrite(path: &str) -> MessageBox {
    MessageBox {
        title: "Substituir arquivo",
        message: "Substituir o conteúdo do arquivo selecionado?".to_owned(),
        detail: path.to_owned(),
        buttons: &["Cancelar", "Substituir"],
        default: 0,
        cancel: 0,
        warning: true,
    }
}

/// The reload's discard confirmation: Cancelar (default), Descartar rascunho e recarregar.
pub fn reload() -> MessageBox {
    MessageBox {
        title: "Recarregar do disco",
        message: "Descartar o rascunho desta aba e recarregar o arquivo?".to_owned(),
        detail: "Cancelar mantém o rascunho e o histórico de desfazer. Recarregar substitui o texto pelo conteúdo do disco e descarta o histórico se o texto mudar.".to_owned(),
        buttons: &["Cancelar", "Descartar rascunho e recarregar"],
        default: 0,
        cancel: 0,
        warning: true,
    }
}

/// The file pickers' titles and button labels.
pub const OPEN_TITLE: &str = "Abrir arquivo de texto";
pub const OPEN_BUTTON: &str = "Abrir";
pub const STANDALONE_TITLE: &str = "Abrir arquivo avulso";
pub const STANDALONE_BUTTON: &str = "Abrir arquivo";
pub const SAVE_AS_TITLE: &str = "Salvar documento como";
pub const SAVE_AS_BUTTON: &str = "Escolher destino";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decisions_default_to_cancel() {
        let d = unsaved("docs/LEIA-ME.md", Some(r"C:\p\docs\LEIA-ME.md"));
        assert_eq!(
            d.message,
            "Salvar as alterações de docs/LEIA-ME.md antes de continuar?"
        );
        assert!(
            d.detail
                .starts_with("Arquivo: C:\\p\\docs\\LEIA-ME.md\n\nCancelar")
        );
        assert_eq!(d.buttons[d.default], "Cancelar");
        assert!(!unsaved("Sem título 1", None).detail.starts_with("Arquivo"));
        assert_eq!(overwrite("x").buttons[0], "Cancelar");
        assert_eq!(reload().buttons[reload().default], "Cancelar");
    }
}
