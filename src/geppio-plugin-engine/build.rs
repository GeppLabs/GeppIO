//! Fails the build when the embedded engine module is not the one whose SHA-256 the platform
//! crate pins (`geppio_platform::engine::MODULE_SHA256`): the artefact and the pin change
//! together, through `scripts/engine.sh write`.

use std::path::Path;

/// The precompiled module the crate embeds, from the crate's folder.
const MODULE: &str = "module/engine.cwasm";

fn main() {
    println!("cargo::rerun-if-changed={MODULE}");
    let path = Path::new(MODULE);
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            println!("cargo::error={MODULE} cannot be read: {error}");
            return;
        }
    };
    match geppio_platform::engine::is_pinned(&bytes) {
        Ok(true) => {}
        Ok(false) => println!(
            "cargo::error={MODULE} is not the pinned engine module (geppio_platform::engine::MODULE_SHA256); rebuild it with scripts/engine.sh"
        ),
        Err(error) => println!("cargo::error={MODULE}: {error}"),
    }
}
