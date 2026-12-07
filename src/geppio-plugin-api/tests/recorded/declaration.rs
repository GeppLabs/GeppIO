//! The declaration file for authors: the tracked `sdk/geppio-plugin.d.ts` is what the crate
//! renders; with `GEPPIO_BLESS=1` it is written from the crate.

use std::path::PathBuf;

use geppio_plugin_api::dts;

use crate::common::blessing;

fn tracked() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(dts::PATH)
}

#[test]
fn declaration_file_is_current() {
    let rendered = dts::render();
    let path = tracked();
    if blessing() {
        std::fs::write(&path, &rendered).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        return;
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e}; run `cargo run --locked -p xtask -- bless`",
            path.display()
        )
    });
    assert!(
        text == rendered,
        "{} is not what the crate renders; run `cargo run --locked -p xtask -- bless`",
        dts::PATH
    );
}
