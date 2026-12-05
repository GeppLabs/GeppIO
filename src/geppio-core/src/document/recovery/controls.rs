//! What the recovery controls show: the editor's control and popover,
//! the header notice and the confirmation dialog of the host's configure and clear
//! requests.
use geppio_i18n::{Msg, Text, TextArg};

use super::editor::{Phase, RecoveryView};
use crate::document::dialogs::MessageBox;

/// The popover's title.
pub const POPOVER_TITLE: Msg = Msg::DraftsPopoverTitle;
/// The popover's first paragraph.
pub const INTRO: Msg = Msg::DraftsIntro;
/// The paragraph shown while copies wait.
pub const RESTORE_HINT: Msg = Msg::DraftsRestoreHint;
pub const LATER: Msg = Msg::DraftsLater;
pub const CLEAR: Msg = Msg::DraftsClear;
pub const RETRY: Msg = Msg::DraftsRetry;
/// A copy's button title with eight tabs open.
pub const FULL: Msg = Msg::DraftsFull;
/// A copy's button title while disabled.
pub const WAIT: Msg = Msg::CommonWaitOperation;
/// The toggle's and clear's title while disabled.
pub const WAIT_READ: Msg = Msg::DraftsWaitRead;

/// The control's label without the suffix: loading, failed, disabled, pending, the copies
/// waiting, confirmed, else active.
pub fn phase_label(view: &RecoveryView) -> Text {
    let count = view.status.as_ref().map_or(0, |s| s.choices.len());
    let enabled = view.status.as_ref().is_some_and(|s| s.enabled);
    let msg = match view.phase {
        Phase::Loading => Msg::DraftsPhaseLoading,
        Phase::Failed => Msg::DraftsPhaseFailed,
        _ if !enabled => Msg::DraftsPhaseDisabled,
        Phase::Pending => Msg::DraftsPhasePending,
        _ if count > 0 => return Text::new(Msg::DraftsPhaseWaiting).arg(count),
        Phase::Confirmed => Msg::DraftsPhaseConfirmed,
        _ => Msg::DraftsPhaseActive,
    };
    Text::new(msg)
}

/// The control's text: [`phase_label`], followed by " · texto simples" while enabled.
pub fn control_label(view: &RecoveryView) -> Text {
    let label = phase_label(view);
    if view.status.as_ref().is_some_and(|s| s.enabled) {
        Text::new(Msg::DraftsControlPlainText).arg(label)
    } else {
        label
    }
}

/// A popover button. The title is a message or, for a copy, its name as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub label: Text,
    pub enabled: bool,
    pub title: Option<TextArg>,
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
    pub title: Msg,
    pub intro: Msg,
    /// The last message, as a status line.
    pub message: Option<Msg>,
    /// [`RESTORE_HINT`] while copies wait.
    pub hint: Option<Msg>,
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
    let wait = |label: Msg| Button {
        label: label.into(),
        enabled: !disabled,
        title: disabled.then(|| WAIT_READ.into()),
    };
    Popover {
        title: POPOVER_TITLE,
        intro: INTRO,
        message: view.message,
        hint: (count > 0).then_some(RESTORE_HINT),
        choices: status
            .map(|s| s.choices.as_slice())
            .unwrap_or_default()
            .iter()
            .map(|choice| ChoiceButton {
                key: choice.key.clone(),
                button: Button {
                    label: Text::new(Msg::DraftsRestoreNamed).arg(&choice.name),
                    enabled: !disabled && !full,
                    title: Some(if full {
                        FULL.into()
                    } else if disabled {
                        WAIT.into()
                    } else {
                        TextArg::Plain(choice.name.clone())
                    }),
                },
            })
            .collect(),
        later: (count > 0).then(|| Button {
            label: LATER.into(),
            enabled: true,
            title: None,
        }),
        toggle: wait(if status.is_some_and(|s| s.enabled) {
            Msg::DraftsTurnOff
        } else {
            Msg::DraftsTurnOn
        }),
        clear: wait(CLEAR),
        retry: (view.phase == Phase::Failed).then(|| Button {
            label: RETRY.into(),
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
        label: Text::new(Msg::DraftsNoticeLabel).arg(count),
        enabled: !blocked,
        title: Some(
            if blocked {
                Msg::DraftsNoticeBlocked
            } else {
                Msg::DraftsNoticeTitle
            }
            .into(),
        ),
    })
}

/// The confirmation before clearing (`enabled`) or disabling (`!enabled`) recovery:
/// Cancelar (default and cancel), Confirmar.
pub fn confirm_dialog(enabled: bool) -> MessageBox {
    MessageBox {
        title: POPOVER_TITLE,
        message: Text::new(if enabled {
            Msg::DraftsConfirmClear
        } else {
            Msg::DraftsConfirmDisable
        }),
        detail: Msg::DraftsConfirmDetail.into(),
        buttons: &[Msg::CommonCancel, Msg::CommonConfirm],
        default: 0,
        cancel: 0,
        warning: true,
    }
}
/// The answer of [`confirm_dialog`] that proceeds.
pub const CONFIRM: usize = 1;

/// The warning after a window close resolved its files but the profile update (recovery
/// copies or the remembered project) could not be confirmed.
pub const PROFILE_TITLE: Msg = Msg::DraftsProfileTitle;
pub const PROFILE_MESSAGE: Msg = Msg::DraftsProfileMessage;
pub const PROFILE_DETAIL: Msg = Msg::DraftsProfileDetail;

/// That warning as a message box with one OK button.
pub fn profile_dialog() -> MessageBox {
    MessageBox {
        title: PROFILE_TITLE,
        message: PROFILE_MESSAGE.into(),
        detail: PROFILE_DETAIL.into(),
        buttons: &[Msg::CommonOk],
        default: 0,
        cancel: 0,
        warning: true,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{RecoveryChoice, RecoveryStatus};
    use super::*;
    use geppio_i18n::Locale;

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

    fn label(view: &RecoveryView) -> String {
        control_label(view).render(Locale::PtBr)
    }

    #[test]
    fn labels_follow_the_phase_then_the_copies() {
        assert_eq!(label(&RecoveryView::default()), "Carregando cópias");
        assert_eq!(
            label(&view(Phase::Ready, true, 0)),
            "Recuperação ativa · texto simples"
        );
        assert_eq!(
            label(&view(Phase::Confirmed, true, 2)),
            "2 para recuperar · texto simples"
        );
        assert_eq!(
            label(&view(Phase::Pending, true, 0)),
            "Cópia pendente · texto simples"
        );
        assert_eq!(
            label(&view(Phase::Pending, false, 2)),
            "Recuperação desativada"
        );
        assert_eq!(
            label(&view(Phase::Failed, true, 0)),
            "Falha na cópia local · texto simples"
        );
        let p = popover(&view(Phase::Failed, true, 1), false, true);
        assert_eq!(p.choices[0].button.title, Some(FULL.into()));
        assert_eq!(
            p.choices[0].button.label.render(Locale::PtBr),
            "Recuperar n0.txt"
        );
        assert!(p.retry.is_some() && p.later.is_some());
        assert_eq!(p.toggle.label, Text::new(Msg::DraftsTurnOff));
        let free = popover(&view(Phase::Ready, true, 1), false, false);
        assert_eq!(
            free.choices[0].button.title,
            Some(TextArg::Plain("n0.txt".into()))
        );
        assert_eq!(
            notice(&view(Phase::Ready, true, 3), true)
                .unwrap()
                .label
                .render(Locale::PtBr),
            "Ver rascunhos no Code (3)"
        );
        assert!(notice(&view(Phase::Ready, true, 0), false).is_none());
        assert_eq!(confirm_dialog(false).buttons[CONFIRM], Msg::CommonConfirm);
    }
}
