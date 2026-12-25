//! The document session's texts at the edge, in the current language: the native message
//! boxes ([`ask`]), the status bar's document items and state, the editor without
//! documents, the local copies' buttons and name, and the documents' automation state.
use geppio_core::document::DOCUMENT_LANGUAGES;
use geppio_core::document::dialogs::MessageBox;
use geppio_core::document::eol::document_eol;
use geppio_core::document::groups::{self, Side};
use geppio_core::document::recovery::controls;
use geppio_core::document::registry::{Document, DocumentId, named_error};
use geppio_core::document::status::{self, CursorPosition, DocumentState, FeedbackDocument};
use geppui::{Accessible, Metrics, Theme, own_order, titled};
use gpui::{
    AnyElement, AsyncApp, Context, Div, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _,
};

use crate::i18n::{Msg, Text, Tr};
use crate::workbench::Workbench;

/// The window that owns a native dialog, captured on the UI thread when the action starts
/// ([`geppio_platform::active_window`]); `None` shows the dialog unowned.
pub(crate) type DialogOwner = Option<geppio_platform::Window>;

/// The message of `dialog` and its detail, as the system's message box shows them.
pub(crate) fn said(dialog: &MessageBox, tr: Tr) -> [SharedString; 2] {
    [tr.text(&dialog.message), tr.arg(&dialog.detail)]
}

/// A native message box on a thread of its own, its texts rendered in the current language
/// first; Escape and failures answer its cancel. View tests never open one
/// ([`test_dialogs`]).
pub(crate) async fn ask(cx: &mut AsyncApp, owner: DialogOwner, dialog: MessageBox) -> usize {
    #[cfg(test)]
    if let Some(answer) = test_dialogs::answer(&dialog) {
        return answer;
    }
    let cancel = dialog.cancel;
    let tr = crate::i18n::current();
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

/// The name of a local copy whose document's name is not a valid file name.
pub(crate) fn copy_name() -> String {
    crate::i18n::t(geppio_core::document::recovery::FALLBACK_NAME).into()
}

/// A button of the local copies' popover, its label and tooltip in the current language.
pub(crate) fn recovery_button(id: SharedString, b: &controls::Button) -> geppui::Button {
    let tr = crate::i18n::current();
    geppui::button(id)
        .plain()
        .label(tr.text(&b.label))
        .text(12.0, 400.0)
        .disabled(!b.enabled)
        .when_some(b.title.as_ref(), |el, title| el.tooltip(tr.arg(title)))
}

/// `.file-editor-empty` without a document.
pub(crate) fn empty_state(m: Metrics) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .child(
            div()
                .max_w(m.px(520.0))
                .p(m.px(24.0))
                .child(
                    div()
                        .id("code-editor-heading")
                        .accessible_role(gpui::Role::Heading)
                        .aria_level(2)
                        .text_size(m.px(20.0))
                        .line_height(m.px((20.0f32 * 1.33).round()))
                        .mb(m.px(12.0))
                        .child(crate::i18n::t(groups::FIRST_DOCUMENT)),
                )
                .child(
                    div()
                        .mb(m.px(10.0))
                        .child(crate::i18n::t(groups::FIRST_DOCUMENT_HINT)),
                ),
        )
}

impl Workbench {
    /// The status bar's document items when one is active: "Ln, Col", the encoding, the
    /// actual line endings and the language select (the language's stable id is the
    /// option's value, its name the option's label).
    pub(crate) fn document_status_items(
        &self,
        m: Metrics,
        t: Theme,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> Option<Vec<AnyElement>> {
        let tr = crate::i18n::tr(cx);
        let document = self.documents.current()?;
        let position = self
            .documents
            .active_editor()
            .map(|e| e.read(cx).cursor_position())
            .map_or((1, 1), |p| (p.line, p.column));
        let cursor = tr.text(&status::cursor_label(CursorPosition {
            line: position.0,
            column: position.1,
        }));
        let options: Vec<(SharedString, SharedString)> = DOCUMENT_LANGUAGES
            .iter()
            .map(|l| (l.id().into(), tr.t(l.label())))
            .collect();
        let language = document.language().id();
        let view = cx.entity().downgrade();
        let item = |id: &'static str, text: SharedString, title: Msg| {
            titled(div().id(id).child(text), id, Some(tr.t(title))).into_any_element()
        };
        Some(vec![
            item("status-cursor", cursor, status::CURSOR_TITLE),
            item(
                "status-encoding",
                status::encoding_label(document.bom).into(),
                status::ENCODING_TITLE,
            ),
            item(
                "status-eol",
                tr.t(document_eol(&document.draft).label()),
                status::EOL_TITLE,
            ),
            titled(
                div().id("status-language-box").mt(m.px(-4.0)).child(
                    geppui::select("status-language", options, language)
                        .label(tr.t(status::LANGUAGE_LABEL))
                        .metrics(23.0, 11.0, 15.0)
                        .boxed(0.0, t.region, t.region, 3.0)
                        .on_change(move |value, _, cx| {
                            let value = value.to_string();
                            let _ = view.update(cx, |this, cx| {
                                if !locked {
                                    this.document_set_language(&value, cx)
                                }
                            });
                        }),
                ),
                "status-language-box",
                Some(tr.t(status::LANGUAGE_TITLE)),
            )
            .into_any_element(),
        ])
    }

    /// The status bar's document state (`status-document`): its key and its tooltip in the
    /// current language (the error, else `nome · estado`).
    pub(crate) fn document_status(&self) -> (DocumentState, SharedString) {
        let tr = crate::i18n::current();
        let active = self.documents.current();
        let state = DocumentState::of(
            self.documents.busy,
            active.and_then(|d| d.code.filter(|_| d.error.is_some())),
            active.is_some(),
            active.is_some_and(|d| d.dirty()),
        );
        let title = match active.and_then(|d| d.error.as_ref()) {
            Some(error) => tr.text(&self.document_words(error.clone())),
            None => {
                let name = active.map_or(tr.t(status::NO_FILE), |d| d.name.clone().into());
                own_order(format!("{name} · {}", tr.t(state.label())))
            }
        };
        (state, title)
    }

    /// The tooltip of the title over the code: the document's name, and where it is.
    pub(crate) fn document_title_tip(&self) -> Option<SharedString> {
        let document = self.documents.current()?;
        let root = self.explorer.session().root().map(|root| root.id.0);
        let scope = self.documents.registry.scope(document.id, root)?;
        let scope = crate::i18n::current().t(scope.label());
        Some(own_order(format!("{} · {scope}", document.name)))
    }

    /// The feedback line: an operation, a notice, the error, else the document's state.
    pub(crate) fn document_feedback(&self) -> Text {
        let active = self.documents.current();
        let notice = self.documents.notice.as_ref();
        let notice = notice.map(|notice| self.document_words(notice.text.clone()));
        status::feedback_label(
            self.documents.busy,
            notice.as_ref(),
            self.document_error(),
            false,
            active.map(|d| FeedbackDocument {
                untitled: d.untitled,
                bom: d.bom,
                dirty: d.dirty(),
            }),
        )
    }

    /// The trace's view of the documents (names only, never paths): the tabs in opening
    /// order, the session's document, the groups, the find widget of the active view, the
    /// feedback and the status bar, their texts in the current language.
    pub(crate) fn trace_documents(&self, cx: &gpui::App) -> serde_json::Value {
        let tr = crate::i18n::tr(cx);
        let documents = &self.documents;
        let registry = &documents.registry;
        let root = self.explorer.session().root().map(|r| r.id.0);
        let active = documents.current();
        let (state, _) = self.document_status();
        let editor = documents.active_editor().map(|e| e.read(cx));
        let cursor = editor.as_ref().map(|e| {
            let p = e.cursor_position();
            tr.text(&status::cursor_label(CursorPosition {
                line: p.line,
                column: p.column,
            }))
        });
        let g = &documents.groups;
        let name =
            |id: &Option<DocumentId>| id.and_then(|id| registry.get(id)).map(|d| d.name.clone());
        let error = |d: &Document| Some(tr.text(&named_error(&d.name, d.error.clone()?)));
        serde_json::json!({
            "tabs": registry.documents().iter().map(|d| serde_json::json!([
                d.name,
                d.dirty(),
                registry.scope(d.id, root).map(|s| s.key()),
            ])).collect::<Vec<_>>(),
            "active": active.map(|d| d.name.as_str()),
            "busy": documents.busy,
            "feedback": tr.text(&self.document_feedback()),
            "groups": {
                "split": g.split,
                "active": g.active.index(),
                "sides": [documents.names(&g.sides[0].tabs), documents.names(&g.sides[1].tabs)],
                "selected": [name(&g.sides[0].selected), name(&g.sides[1].selected)],
                "pinned": documents.names(g.pinned()),
                "ratio": g.ratio,
                "readOnly": Side::BOTH.map(|side| g
                    .group(side)
                    .selected
                    .and_then(|id| documents.view(id, side))
                    .map(|e| e.read(cx).read_only())),
            },
            "find": editor.as_ref().map(|e| if e.is_find_open() { "open" } else { "closed" }),
            // Whether the active view can undo (a replacement or reload resets the history).
            "undo": editor.as_ref().map(|e| e.can_undo()),
            "redo": editor.as_ref().map(|e| e.can_redo()),
            // The active draft's length in characters (never its text).
            "textLength": active.map(|d| d.draft.chars().count()),
            "errors": registry.documents().iter().filter_map(error).collect::<Vec<_>>(),
            // The primary selection as UTF-16 offsets in the model (anchor, head).
            "selection": editor.as_ref().map(|e| {
                let (anchor, head) = e.selection_utf16();
                [anchor, head]
            }),
            "editor": editor.as_ref().map(|e| serde_json::json!({
                "selections": e.selections().len(),
                "folded": e.folded_lines(),
                "readOnly": e.read_only(),
                "readOnlyMessage": e.is_read_only_message_shown(),
                "findInputs": e.find_inputs(),
            })),
            // The focused view's scroll offset (left, top) in CSS px, whole pixels.
            "scroll": editor.as_ref().map(|e| {
                let (left, top) = e.scroll_offset();
                [left.round(), top.round()]
            }),
            "status": {
                "state": tr.t(state.label()),
                "cursor": cursor,
                "encoding": active.map(|d| status::encoding_label(d.bom)),
                "eol": active.map(|d| tr.t(document_eol(&d.draft).label())),
                "language": active.map(|d| tr.t(d.language().label())),
            },
        })
    }
}

/// The message boxes of view tests: each one is recorded and answered on the spot with the
/// answer the test chose (its cancel unless one was chosen), never shown. One test runs on
/// one thread, so the record is per thread.
#[cfg(test)]
pub(crate) mod test_dialogs {
    use std::cell::RefCell;

    use geppio_core::document::dialogs::MessageBox;
    use geppio_i18n::Msg;

    thread_local! {
        static STATE: RefCell<(Vec<Msg>, Option<usize>)> = const { RefCell::new((Vec::new(), None)) };
    }

    /// Answers the next dialogs with `answer` (a button index), or with their cancel.
    pub(crate) fn answer_with(answer: Option<usize>) {
        STATE.with(|state| state.borrow_mut().1 = answer);
    }

    /// The titles of the dialogs asked since the last call.
    pub(crate) fn asked() -> Vec<Msg> {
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
