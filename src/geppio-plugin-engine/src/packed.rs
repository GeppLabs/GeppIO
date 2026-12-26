//! The engine's module as this crate embeds it: its calls rewritten ([`calls`]) and compressed by
//! the build script, which made sure that it unpacks to the pinned artefact, and unpacked here each
//! time an engine loads.
//!
//! Nothing here decides whether the bytes are to be trusted: the platform crate loads what comes
//! out only when its SHA-256 is the pinned one (`geppio_platform::engine::load`). What is certain
//! here is how much memory it takes, whatever the stream says: one buffer of the module's own
//! length, made before the stream is read, and never another.

use geppio_platform::engine as platform;
use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
use miniz_oxide::inflate::core::{DecompressorOxide, decompress};

use crate::calls;
use crate::engine::EngineError;

/// The module, packed.
pub(crate) static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/engine.deflate"));

include!(concat!(env!("OUT_DIR"), "/engine_bytes.rs"));

/// The runtime with the module that `packed` holds, unpacked for as long as it takes to load it.
pub(crate) fn load(packed: &[u8]) -> Result<(wasmtime::Engine, wasmtime::Module), EngineError> {
    let unpacked = unpack(packed)?;
    platform::load(&unpacked).map_err(EngineError::Module)
}

/// What `packed` holds, when it is as long as the module, no more and no less, and all of
/// `packed` was needed for it.
pub(crate) fn unpack(packed: &[u8]) -> Result<Vec<u8>, EngineError> {
    let mut unpacked = vec![0; MODULE_BYTES];
    let mut state = Box::<DecompressorOxide>::default();
    // The buffer holds the whole of it: what does not fit ends the unpacking.
    let flags = TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
    let (status, read, written) = decompress(&mut state, packed, &mut unpacked, 0, flags);
    if status != TINFLStatus::Done || read != packed.len() || written != MODULE_BYTES {
        return Err(EngineError::Unpack);
    }
    calls::rewrite(&mut unpacked, true);
    Ok(unpacked)
}
