//! A contribution's texts as the host's own screens show them: the catalog, the button of a
//! panel, the status bar. Around them is text of the host, so they keep the display rules
//! ([`text::check`](crate::text::check)), stricter than those of a plugin's own area, and what
//! stands among the host's own labels, a title or a status text, never names the host.
//!
//! No method of a contribution gives the key of one of them. Each of these must not compile;
//! the same call with `name` does, in [`super`]:
//!
//! ```compile_fail
//! fn unchecked(widget: &geppio_plugin_api::contribute::Widget) {
//!     let _ = widget.title();
//! }
//! ```
//! ```compile_fail
//! fn unchecked(widget: &geppio_plugin_api::contribute::Widget) {
//!     let _ = widget.description();
//! }
//! ```
//! ```compile_fail
//! fn unchecked(item: &geppio_plugin_api::contribute::StatusItem) {
//!     let _ = item.title();
//! }
//! ```
//! ```compile_fail
//! fn unchecked(item: &geppio_plugin_api::contribute::StatusItem) {
//!     let _ = item.text();
//! }
//! ```

use alloc::collections::BTreeMap;

use super::{Contributions, Entry};
use crate::error::{ApiError, ManifestProblem};
use crate::id::SurfaceName;
use crate::limits;
use crate::manifest::at;
use crate::table::{TextKey, Texts};
use crate::text::{LocalText, Locale, reserved_name};

/// The texts of one contribution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    title: LocalText,
    description: Option<LocalText>,
    text: Option<LocalText>,
}

impl Shown {
    /// Its title. It never names the host.
    pub fn title(&self) -> &LocalText {
        &self.title
    }

    /// A widget's sentence in the catalog.
    pub fn description(&self) -> Option<&LocalText> {
        self.description.as_ref()
    }

    /// A status item's text before its binding has a value. It never names the host.
    pub fn text(&self) -> Option<&LocalText> {
        self.text.as_ref()
    }
}

/// The texts of every contribution, by its name. A key no table has is a problem of the
/// manifest, at the member that names it; a text that breaks a rule is a problem of its table.
pub(crate) fn shown(
    contributions: &Contributions,
    texts: &Texts,
) -> Result<BTreeMap<SurfaceName, Shown>, ApiError> {
    let mut out = BTreeMap::new();
    for entry in contributions.entries() {
        let title = label(&entry, "title", entry.title, texts)?;
        let description = entry
            .description
            .map(|key| line(&entry, "description", key, texts, limits::PURPOSE_UNITS))
            .transpose()?;
        let text = entry
            .text
            .map(|key| label(&entry, "text", key, texts))
            .transpose()?;
        let shown = Shown {
            title,
            description,
            text,
        };
        out.insert(entry.name.clone(), shown);
    }
    Ok(out)
}

/// A text among the host's own labels: as short as a name, and never naming the host.
fn label(
    entry: &Entry<'_>,
    member: &str,
    key: &TextKey,
    texts: &Texts,
) -> Result<LocalText, ApiError> {
    let label = line(entry, member, key, texts, limits::NAME_UNITS)?;
    if let Some((locale, _)) = label.texts().find(|(_, text)| reserved_name(text)) {
        return Err(in_table(locale, key, ManifestProblem::Reserved));
    }
    Ok(label)
}

/// The text of `key`, which `member` of `entry` names, in each language: a display text of at
/// most `units`.
fn line(
    entry: &Entry<'_>,
    member: &str,
    key: &TextKey,
    texts: &Texts,
    units: usize,
) -> Result<LocalText, ApiError> {
    let own = |locale: Locale| texts.table(locale).and_then(|table| table.get(key));
    let missing = || at(entry.path.key(member), ManifestProblem::TextMissing);
    let en = own(Locale::En).ok_or_else(missing)?;
    LocalText::new(en.into(), own(Locale::PtBr).map(Into::into), units)
        .map_err(|(locale, problem)| in_table(locale, key, ManifestProblem::Text(problem)))
}

/// A problem of the text of `key` in the table of `locale`.
fn in_table(locale: Locale, key: &TextKey, problem: ManifestProblem) -> ApiError {
    ApiError::Texts {
        locale,
        path: key.pointer(),
        problem,
    }
}
