//! The application's questions in the system's own windows, their texts in the current language: a
//! message box, on a thread of its own, and the dialog that picks a folder.
use std::future::Future;
use std::path::PathBuf;

use geppio_core::document::dialogs::MessageBox;
use gpui::{App, AsyncApp, PathPromptOptions, SharedString};

use crate::text::{Msg, Tr};

/// The window that owns a native dialog, captured on the UI thread when the action starts
/// ([`geppio_platform::active_window`]); `None` shows the dialog unowned.
pub type DialogOwner = Option<geppio_platform::Window>;

/// The message of `dialog` and its detail, a text or a path, as the system's message box shows
/// them. [`ask`] draws them; a test reads them here, since it never opens a box.
pub fn said(dialog: &MessageBox, tr: Tr) -> [SharedString; 2] {
    [tr.text(&dialog.message), tr.path(&dialog.detail)]
}

/// A native message box on a thread of its own, its texts rendered in the current language
/// first; Escape and failures answer its cancel. View tests never open one
/// ([`test_dialogs`]).
pub async fn ask(cx: &mut AsyncApp, owner: DialogOwner, dialog: MessageBox) -> usize {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(answer) = test_dialogs::answer(&dialog) {
        return answer;
    }
    let cancel = dialog.cancel;
    let tr = crate::text::current();
    let title = tr.t(dialog.title);
    let [message, detail] = said(&dialog, tr);
    let buttons: Vec<SharedString> = dialog.buttons.iter().map(|b| tr.t(*b)).collect();
    let (default, warning) = (dialog.default, dialog.warning);
    let (sender, receiver) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("geppio-document-dialog".into())
        .spawn(move || {
            let labels: Vec<&str> = buttons.iter().map(|b| b.as_ref()).collect();
            let answer = geppio_platform::choose(
                owner, &title, &message, &detail, &labels, default, warning,
            );
            let _ = sender.send(answer.unwrap_or(cancel));
        });
    if spawned.is_err() {
        return cancel;
    }
    cx.background_executor()
        .spawn(async move { receiver.recv().unwrap_or(cancel) })
        .await
}

/// The folder "Abrir pasta" opens: the test project (`GEPPIO_TEST_PROJECT`) when there is
/// one, else the one picked in the system's folder dialog, which keeps its own title; its
/// confirm button reads "Abrir pasta" in the current language.
pub fn pick_folder(
    test: Option<PathBuf>,
    cx: &mut App,
) -> impl Future<Output = Option<PathBuf>> + 'static {
    let dialog = test.is_none().then(|| {
        let prompt = crate::text::tr(cx).t(Msg::ExplorerOpenFolder);
        cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt),
        })
    });
    async move {
        match dialog {
            None => test,
            Some(dialog) => match dialog.await {
                Ok(Ok(Some(paths))) if paths.len() == 1 => paths.into_iter().next(),
                _ => None,
            },
        }
    }
}

/// The message boxes of view tests: each one is recorded and answered on the spot with the
/// answer the test chose (its cancel unless one was chosen), never shown. One test runs on
/// one thread, so the record is per thread.
#[cfg(any(test, feature = "test-support"))]
pub mod test_dialogs {
    use std::cell::RefCell;

    use geppio_core::document::dialogs::MessageBox;
    use geppio_i18n::Msg;

    thread_local! {
        static STATE: RefCell<(Vec<Msg>, Option<usize>)> = const { RefCell::new((Vec::new(), None)) };
    }

    /// Answers the next dialogs with `answer` (a button index), or with their cancel.
    pub fn answer_with(answer: Option<usize>) {
        STATE.with(|state| state.borrow_mut().1 = answer);
    }

    /// The titles of the dialogs asked since the last call.
    pub fn asked() -> Vec<Msg> {
        STATE.with(|state| std::mem::take(&mut state.borrow_mut().0))
    }

    pub(super) fn answer(dialog: &MessageBox) -> Option<usize> {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.0.push(dialog.title);
            Some(state.1.unwrap_or(dialog.cancel))
        })
    }
}
