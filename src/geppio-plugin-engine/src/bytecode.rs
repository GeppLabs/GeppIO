//! [`Bytecode`]: a plugin's code as the engine runs it, and the cache of it in host memory.
//!
//! The engine does not verify bytecode: a malformed one could do anything inside its instance.
//! So the only bytecode an instance ever loads is what the engine's compile-only instance made
//! from source the host hashed: [`Bytecode`] has no public constructor and only
//! [`Engine::compile`](crate::Engine::compile) makes one, and the cache is keyed by the
//! pinned module's SHA-256 and the source's, in memory only.

use std::collections::VecDeque;
use std::sync::Arc;

/// A plugin's module as bytecode, made by [`Engine::compile`](crate::Engine::compile) and by
/// nothing else: it cannot be built from bytes.
///
/// ```compile_fail
/// let forged = geppio_plugin_engine::Bytecode { bytes: Vec::new(), source: [0; 32] };
/// ```
#[derive(PartialEq, Eq)]
pub struct Bytecode {
    bytes: Vec<u8>,
    source: [u8; 32],
}

impl std::fmt::Debug for Bytecode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bytecode")
            .field("len", &self.bytes.len())
            .finish_non_exhaustive()
    }
}

impl Bytecode {
    /// Bytecode the compile-only instance made from the source whose SHA-256 is `source`.
    pub(crate) fn new(bytes: Vec<u8>, source: [u8; 32]) -> Bytecode {
        Bytecode { bytes, source }
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The SHA-256 of the source it was made from.
    pub fn source_sha256(&self) -> [u8; 32] {
        self.source
    }

    /// Its size in bytes.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Whether it is empty (never, for bytecode the engine made).
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

/// The most entries the cache keeps.
const ENTRIES: usize = 64;
/// The most bytes of bytecode the cache keeps.
const BYTES: usize = 64 * 1_048_576;

/// The bytecode of recent sources, keyed by the pinned module's SHA-256 and the source's;
/// bounded by [`ENTRIES`] and [`BYTES`], the oldest entry forgotten first.
#[derive(Default)]
pub(crate) struct Cache {
    entries: VecDeque<(&'static str, [u8; 32], Arc<Bytecode>)>,
    bytes: usize,
}

impl Cache {
    /// The bytecode of the source whose SHA-256 is `source`, for the module `module`.
    pub(crate) fn get(&self, module: &'static str, source: &[u8; 32]) -> Option<Arc<Bytecode>> {
        self.entries
            .iter()
            .find(|(pin, key, _)| *pin == module && key == source)
            .map(|(_, _, bytecode)| Arc::clone(bytecode))
    }

    /// Keeps `bytecode` for `module`, forgetting the oldest entries past the bounds.
    pub(crate) fn put(&mut self, module: &'static str, bytecode: Arc<Bytecode>) {
        if bytecode.len() > BYTES {
            return;
        }
        self.bytes += bytecode.len();
        self.entries
            .push_back((module, bytecode.source_sha256(), bytecode));
        while self.entries.len() > ENTRIES || self.bytes > BYTES {
            match self.entries.pop_front() {
                Some((_, _, old)) => self.bytes -= old.len(),
                None => break,
            }
        }
    }

    /// How many entries it keeps.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}
