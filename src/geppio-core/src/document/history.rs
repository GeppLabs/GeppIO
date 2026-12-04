//! The accepted-history ledger and the
//! presentation's use of it: a window reserves, for every tab
//! slot, its initial endings and one full-document repair, and accepted edits share the rest.
//! This is a budget of edit text and endings metadata, not a measure of editor memory.
use std::collections::HashMap;

use super::{DOCUMENT_LIMIT, SESSION_COUNT};

/// Bytes of accepted history in a window (`DOCUMENT_HISTORY_LIMITS.bytes`).
pub const HISTORY_BYTES: u64 = 96 * 1024 * 1024;
/// Accepted versions per tab (`DOCUMENT_HISTORY_LIMITS.versions`).
pub const HISTORY_VERSIONS: u64 = 20_000;
/// What accepted edits share once every slot's reserve is set aside: 96 MiB less 8 MiB per
/// slot, 32 MiB.
pub const HISTORY_SHARED_BYTES: u64 = HISTORY_BYTES - (SESSION_COUNT * DOCUMENT_LIMIT * 8) as u64;

/// The notice when an edit no longer fits the history budget.
pub const HISTORY_LIMIT_NOTICE: &str = "Limite de histórico atingido (96 MiB reservados na sessão ou 20.000 versões por aba). Desfaça/refaça, copie ou salve; feche e reabra a aba para continuar editando. Nenhum rascunho foi descartado.";
/// The notice when a refused edit was repaired from the draft.
pub const EDIT_REPAIRED_NOTICE: &str = "Edição recusada; o rascunho foi recuperado com o histórico preservado. Salve ou copie e feche/reabra esta aba para continuar editando. Desfazer/refazer continua disponível.";
/// The notice an active tab keeps while it is limited.
pub const LIMITED_TAB_NOTICE: &str = "Esta aba atingiu um limite de histórico ou precisou recuperar uma edição recusada. Desfaça/refaça, salve ou copie; feche e reabra a aba para continuar editando.";

/// `Number.MAX_SAFE_INTEGER`.
const MAX_SAFE: i64 = (1 << 53) - 1;

fn safe(value: i64) -> bool {
    (-MAX_SAFE..=MAX_SAFE).contains(&value)
}

/// A budget whose limits are not safe positive integers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidBudget;

impl std::fmt::Display for InvalidBudget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Invalid history budget")
    }
}

impl std::error::Error for InvalidBudget {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Entry {
    bytes: u64,
    versions: u64,
}

/// Accepted history per tab against one shared byte limit and a per-tab version limit.
/// Growth that does not fit is refused; nothing is ever evicted from another tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentHistoryBudget {
    entries: HashMap<String, Entry>,
    total: u64,
    bytes: u64,
    versions: u64,
}

impl Default for DocumentHistoryBudget {
    fn default() -> Self {
        Self::new(HISTORY_BYTES as i64, HISTORY_VERSIONS as i64).expect("valid limits")
    }
}

impl DocumentHistoryBudget {
    pub fn new(bytes: i64, versions: i64) -> Result<Self, InvalidBudget> {
        if !safe(bytes) || bytes < 1 || !safe(versions) || versions < 1 {
            return Err(InvalidBudget);
        }
        Ok(Self {
            entries: HashMap::new(),
            total: 0,
            bytes: bytes as u64,
            versions: versions as u64,
        })
    }

    /// The budget the presentation uses: the shared part of the window's history.
    pub fn presentation() -> Self {
        Self::new(HISTORY_SHARED_BYTES as i64, HISTORY_VERSIONS as i64).expect("valid limits")
    }

    /// Whether `bytes` more history for `id` fits.
    pub fn fits(&self, id: &str, bytes: i64) -> bool {
        safe(bytes)
            && bytes >= 0
            && self.total + bytes as u64 <= self.bytes
            && self.entries.get(id).map_or(0, |e| e.versions) < self.versions
    }

    /// Charges one accepted version of `bytes` to `id`; `false` (and nothing charged) when
    /// it does not fit.
    pub fn retain(&mut self, id: &str, bytes: i64) -> bool {
        if !self.fits(id, bytes) {
            return false;
        }
        let entry = self.entries.entry(id.to_owned()).or_default();
        entry.bytes += bytes as u64;
        entry.versions += 1;
        self.total += bytes as u64;
        true
    }

    /// Frees everything `id` holds (its tab closed or its model was replaced).
    pub fn release(&mut self, id: &str) {
        if let Some(entry) = self.entries.remove(id) {
            self.total -= entry.bytes;
        }
    }

    pub fn total(&self) -> u64 {
        self.total
    }
}

/// The charge of one accepted edit: two bytes per endings letter of the accepted draft and,
/// per change, 128 bytes plus two per replaced and inserted UTF-16 unit
/// (`nextPattern.length * 2 + Σ 128 + (rangeLength + text.length) * 2`).
pub fn edit_cost(endings: usize, changes: impl IntoIterator<Item = (usize, usize)>) -> i64 {
    let changes: usize = changes
        .into_iter()
        .map(|(removed, inserted)| 128 + (removed + inserted) * 2)
        .sum();
    (endings * 2 + changes) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn growth_is_refused_without_evicting_other_tabs() {
        let mut budget = DocumentHistoryBudget::new(100, 2).unwrap();
        assert!(budget.retain("first", 40) && budget.retain("second", 50));
        assert!(!budget.retain("first", 11) && !budget.retain("first", -1));
        assert!(budget.retain("first", 10) && !budget.retain("first", 0));
        budget.release("second");
        assert!(budget.retain("third", 50) && !budget.retain("first", 0));
        budget.release("first");
        assert!(budget.retain("first", 20));
        assert_eq!(DocumentHistoryBudget::new(0, 1), Err(InvalidBudget));
        assert_eq!(HISTORY_SHARED_BYTES, 32 * 1024 * 1024);
        assert_eq!(edit_cost(3, [(1, 2)]), 6 + 128 + 6);
    }
}
