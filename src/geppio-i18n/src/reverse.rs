//! The pt-BR text → message index of the transitional lookup, built once on first use.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::Msg;
use crate::messages::PT_BR;

pub fn lookup(sentence: &str) -> Option<Msg> {
    static INDEX: OnceLock<HashMap<&'static str, Msg>> = OnceLock::new();
    INDEX
        .get_or_init(|| {
            let mut index = HashMap::with_capacity(PT_BR.len());
            // In id order, so that the first id wins if two ever shared a text.
            for msg in Msg::ALL {
                index.entry(PT_BR[msg as usize]).or_insert(msg);
            }
            index
        })
        .get(sentence)
        .copied()
}
