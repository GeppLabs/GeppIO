//! Packs the plugin engine's module into what the crate embeds: the artefact, only when its
//! SHA-256 is the one the platform crate pins (`geppio_platform::engine::MODULE_SHA256`), so a
//! build never embeds another; its calls rewritten (`src/calls.rs`) and compressed (raw DEFLATE,
//! without a header or a checksum of its own: the pin is the check, and the crate's loader makes it
//! again on what it unpacks); and unpacked again and compared, so a fault of either fails the build
//! and not a start. The artefact and the pin change together, through `scripts/engine.sh write`.

use std::path::{Path, PathBuf};

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;

#[path = "src/calls.rs"]
mod calls;

/// The precompiled module, from the crate's folder.
const MODULE: &str = "module/engine.cwasm";

/// How hard the compressor looks: its highest level. Only a build waits for it.
const LEVEL: u8 = 10;

fn main() {
    println!("cargo::rerun-if-changed={MODULE}");
    if let Err(problem) = pack() {
        println!("cargo::error={MODULE}: {problem}");
    }
}

/// Writes `engine.deflate`, the packed module, and `engine_bytes.rs`, its length unpacked.
fn pack() -> Result<(), String> {
    let module = std::fs::read(Path::new(MODULE)).map_err(|error| error.to_string())?;
    if !geppio_platform::engine::is_pinned(&module).map_err(|error| error.to_string())? {
        return Err(
            "not the pinned engine module (geppio_platform::engine::MODULE_SHA256); rebuild it \
             with scripts/engine.sh"
                .to_owned(),
        );
    }
    let mut rewritten = module.clone();
    calls::rewrite(&mut rewritten, false);
    let packed = compress_to_vec(&rewritten, LEVEL);
    let mut unpacked = decompress_to_vec_with_limit(&packed, module.len()).unwrap_or_default();
    calls::rewrite(&mut unpacked, true);
    if unpacked != module {
        return Err("what was packed does not unpack to it".to_owned());
    }
    let out = std::env::var_os("OUT_DIR").ok_or("no folder to write to")?;
    let out = PathBuf::from(out);
    let length = format!(
        "/// The bytes of the module, unpacked.\npub(crate) const MODULE_BYTES: usize = {};\n",
        module.len()
    );
    std::fs::write(out.join("engine.deflate"), packed)
        .and_then(|()| std::fs::write(out.join("engine_bytes.rs"), length))
        .map_err(|error| error.to_string())
}
