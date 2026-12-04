//! What the recovery controls show: the editor's control and popover,
//! the header notice and the confirmation dialog of the host's configure and clear
//! requests.
use super::editor::{Phase, RecoveryView};
use crate::document::dialogs::MessageBox;

/// The popover's title.
pub const POPOVER_TITLE: &str = "Cópias de rascunhos";
/// The popover's first paragraph.
pub const INTRO: &str = "O editor guarda cópias em texto simples neste perfil. Uma interrupção pode perder as últimas teclas. Desfazer e processos valem só para a sessão atual.";
/// The paragraph shown while copies wait.
pub const RESTORE_HINT: &str =
    "Abra a cópia como documento sem destino. Salvar como permite escolher o arquivo.";
/// The suffix of the control's label while recovery is enabled.
pub const PLAIN_TEXT: &str = " · texto simples";
pub const LATER: &str = "Deixar para depois";
pub const CLEAR: &str = "Limpar cópias locais";
pub const RETRY: &str = "Conferir cópias";
/// A copy's button title with eight tabs open.
pub const FULL: &str = "Feche uma aba para recuperar.";
/// A copy's button title while disabled.
pub const WAIT: &str = "Aguarde a operação em andamento.";
/// The toggle's and clear's title while disabled.
pub const WAIT_READ: &str = "Aguarde a leitura ou operação em andamento.";

/// The control's label without the suffix: loading, failed, disabled, pending, the copies
/// waiting, confirmed, else active.
pub fn phase_label(view: &RecoveryView) -> String {
    let count = view.status.as_ref().map_or(0, |s| s.choices.len());
    let enabled = view.status.as_ref().is_some_and(|s| s.enabled);
    match view.phase {
        Phase::Loading => "Carregando cópias".to_owned(),
        Phase::Failed => "Falha na cópia local".to_owned(),
        _ if !enabled => "Recuperação desativada".to_owned(),
        Phase::Pending => "Cópia pendente".to_owned(),
        _ if count > 0 => format!("{count} para recuperar"),
        Phase::Confirmed => "Cópia confirmada".to_owned(),
        _ => "Recuperação ativa".to_owned(),
    }
}

/// The control's text: [`phase_label`] plus [`PLAIN_TEXT`] while enabled.
pub fn control_label(view: &RecoveryView) -> String {
    let mut label = phase_label(view);
    if view.status.as_ref().is_some_and(|s| s.enabled) {
        label.push_str(PLAIN_TEXT);
    }
    label
}

/// A popover button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub label: String,
    pub enabled: bool,
    pub title: Option<String>,
}

/// One "Recuperar {name}" button and the copy it restores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChoiceButton {
    pub key: String,
    pub button: Button,
}

/// The popover's content, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Popover {
    pub title: &'static str,
    pub intro: &'static str,
    /// The last message, as a status line.
    pub message: Option<String>,
    /// [`RESTORE_HINT`] while copies wait.
    pub hint: Option<&'static str>,
    pub choices: Vec<ChoiceButton>,
    /// "Deixar para depois" (closes the popover) while copies wait.
    pub later: Option<Button>,
    pub toggle: Button,
    pub clear: Button,
    /// "Conferir cópias" after a failure.
    pub retry: Option<Button>,
}

/// The popover for `view`; `blocked` is the editor's `busy || locked` and `full` whether
/// eight documents are open.
pub fn popover(view: &RecoveryView, blocked: bool, full: bool) -> Popover {
    let status = view.status.as_ref();
    let count = status.map_or(0, |s| s.choices.len());
    let disabled = blocked || view.busy || status.is_none();
    let wait = |label: &str| Button {
        label: label.to_owned(),
        enabled: !disabled,
        title: disabled.then(|| WAIT_READ.to_owned()),
    };
    Popover {
        title: POPOVER_TITLE,
        intro: INTRO,
        message: view.message.clone(),
        hint: (count > 0).then_some(RESTORE_HINT),
        choices: status
            .map(|s| s.choices.as_slice())
            .unwrap_or_default()
            .iter()
            .map(|choice| ChoiceButton {
                key: choice.key.clone(),
                button: Button {
                    label: format!("Recuperar {}", choice.name),
                    enabled: !disabled && !full,
                    title: Some(if full {
                        FULL.to_owned()
                    } else if disabled {
                        WAIT.to_owned()
                    } else {
                        choice.name.clone()
                    }),
                },
            })
            .collect(),
        later: (count > 0).then(|| Button {
            label: LATER.to_owned(),
            enabled: true,
            title: None,
        }),
        toggle: wait(if status.is_some_and(|s| s.enabled) {
            "Desativar recuperação"
        } else {
            "Ativar recuperação"
        }),
        clear: wait(CLEAR),
        retry: (view.phase == Phase::Failed).then(|| Button {
            label: RETRY.to_owned(),
            enabled: !view.busy && !blocked,
            title: None,
        }),
    }
}

/// `DraftRecoveryNotice` beside the experience switch: shown only while copies wait; it
/// opens GeppIO Code. `blocked` while the layout is being edited or saved.
pub fn notice(view: &RecoveryView, blocked: bool) -> Option<Button> {
    let count = view.status.as_ref().map_or(0, |s| s.choices.len());
    (count > 0).then(|| Button {
        label: format!("Ver rascunhos no Code ({count})"),
        enabled: !blocked,
        title: Some(
            if blocked {
                "Conclua a edição do layout."
            } else {
                "Consultar cópias no GeppIO Code"
            }
            .to_owned(),
        ),
    })
}

/// The confirmation before clearing (`enabled`) or disabling (`!enabled`) recovery:
/// Cancelar (default and cancel), Confirmar.
pub fn confirm_dialog(enabled: bool) -> MessageBox {
    MessageBox {
        title: POPOVER_TITLE,
        message: if enabled {
            "Limpar todas as cópias de recuperação?"
        } else {
            "Desativar a recuperação e apagar as cópias locais?"
        }
        .to_owned(),
        detail: "Rascunhos ainda abertos continuam no editor. Cópias de sessões anteriores serão perdidas.".to_owned(),
        buttons: &["Cancelar", "Confirmar"],
        default: 0,
        cancel: 0,
        warning: true,
    }
}
/// The answer of [`confirm_dialog`] that proceeds.
pub const CONFIRM: usize = 1;

/// The warning after a window close resolved its files but the profile update (recovery
/// copies or the remembered project) could not be confirmed.
pub const PROFILE_TITLE: &str = "Sessão local";
pub const PROFILE_MESSAGE: &str =
    "Os arquivos foram resolvidos, mas a atualização do perfil não pôde ser confirmada.";
pub const PROFILE_DETAIL: &str = "Cópias em texto simples podem continuar no perfil, inclusive após um descarte. Confira as cópias e a lembrança do projeto ao reabrir.";

#[cfg(test)]
mod tests {
    use super::super::{RecoveryChoice, RecoveryStatus};
    use super::*;

    fn view(phase: Phase, enabled: bool, choices: usize) -> RecoveryView {
        RecoveryView {
            status: Some(RecoveryStatus {
                epoch: "e".into(),
                enabled,
                choices: (0..choices)
                    .map(|n| RecoveryChoice {
                        key: format!("k{n}"),
                        name: format!("n{n}.txt"),
                        bom: false,
                    })
                    .collect(),
                error: None,
                stale_ids: None,
            }),
            phase,
            message: None,
            busy: false,
        }
    }

    #[test]
    fn labels_follow_the_phase_then_the_copies() {
        assert_eq!(control_label(&RecoveryView::default()), "Carregando cópias");
        assert_eq!(
            control_label(&view(Phase::Ready, true, 0)),
            "Recuperação ativa · texto simples"
        );
        assert_eq!(
            control_label(&view(Phase::Confirmed, true, 2)),
            "2 para recuperar · texto simples"
        );
        assert_eq!(
            control_label(&view(Phase::Pending, false, 2)),
            "Recuperação desativada"
        );
        assert_eq!(
            control_label(&view(Phase::Failed, true, 0)),
            "Falha na cópia local · texto simples"
        );
        let p = popover(&view(Phase::Failed, true, 1), false, true);
        assert_eq!(p.choices[0].button.title.as_deref(), Some(FULL));
        assert!(p.retry.is_some() && p.later.is_some());
        assert_eq!(p.toggle.label, "Desativar recuperação");
        assert_eq!(
            notice(&view(Phase::Ready, true, 3), true).unwrap().label,
            "Ver rascunhos no Code (3)"
        );
        assert!(notice(&view(Phase::Ready, true, 0), false).is_none());
        assert_eq!(confirm_dialog(false).buttons[CONFIRM], "Confirmar");
    }
}
