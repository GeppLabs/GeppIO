//! The Git views' display values in the current language: status labels, the branch, a
//! commit's subject and message, each in its own order ([`own_order`]), and the stable part of a
//! group's automation id.

use geppio_core::git::GitStatus;
use geppio_core::git::labels::{Branch, Group, StatusLabel};
use geppui::{own_lines, own_order};
use gpui::SharedString;

use crate::i18n::{Locale, Msg, TextArg, Tr, own_path};

/// A status label: its message, or the porcelain column as written.
pub fn status(tr: Tr, label: StatusLabel) -> SharedString {
    match label {
        StatusLabel::Known(msg) => tr.t(msg),
        StatusLabel::Column(column) => column.to_string().into(),
    }
}

/// A branch: its name as written, or the detached `HEAD` and its object name.
pub fn branch(tr: Tr, branch: &Branch) -> SharedString {
    match branch {
        Branch::Name(name) => own_path(name),
        Branch::Detached(object) => tr.f(Msg::GitDetachedHead, &[object.as_str()]),
    }
}

/// A snapshot's branch line.
pub fn status_branch(tr: Tr, status: &GitStatus) -> SharedString {
    branch(tr, &Branch::of(status))
}

/// The context chip's branch; before the first snapshot, the product name, which reads the
/// same in every language.
pub fn branch_chip(tr: Tr, chip: Option<&Branch>) -> SharedString {
    chip.map_or_else(|| SharedString::new_static("Git"), |b| branch(tr, b))
}

/// The header's refresh action for the shown mode.
pub fn refresh(history: bool) -> Msg {
    if history {
        Msg::GitRefreshHistory
    } else {
        Msg::GitRefresh
    }
}

/// A history entry's subject, or the note for a commit without one.
pub fn subject(tr: Tr, subject: &str) -> SharedString {
    if subject.is_empty() {
        tr.t(Msg::GitNoSubject)
    } else {
        own_order(subject.to_owned())
    }
}

/// An expanded commit's message without its final line breaks, or the note for a commit
/// without one.
pub fn message(tr: Tr, message: &str) -> SharedString {
    if message.is_empty() {
        tr.t(Msg::GitNoMessage)
    } else {
        own_lines(message.trim_end_matches('\n').to_owned())
    }
}

/// A group's heading: its title and how many changes it has, the ones that are not listed
/// among them.
pub fn group_heading(tr: Tr, group: &Group) -> SharedString {
    let count = tr.arg(&TextArg::grouped(group.count));
    format!("{} ({count})", tr.t(group.title)).into()
}

/// The part of a group's automation id that names it: its pt-BR title in every language,
/// so that the ids stay the same whatever language the interface shows.
pub fn group_key(title: Msg) -> &'static str {
    geppio_i18n::text(Locale::PtBr, title)
}
