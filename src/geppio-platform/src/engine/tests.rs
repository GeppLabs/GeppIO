use super::*;

#[test]
fn the_pin_is_a_sha256_in_lowercase_hexadecimal() {
    assert_eq!(MODULE_SHA256.len(), 64);
    assert!(
        MODULE_SHA256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    assert_eq!(hex(&[0x00, 0x9f, 0xa0, 0xff]), "009fa0ff");
}

#[cfg(windows)]
#[test]
fn bytes_other_than_the_pinned_module_are_not_pinned() {
    assert_eq!(is_pinned(b""), Ok(false));
    assert_eq!(is_pinned(b"\0asm\x01\0\0\0"), Ok(false));
}

/// Anything but the pinned module is refused before the runtime reads it: a valid WebAssembly
/// module, a precompiled one's header, and nothing at all.
#[cfg(all(windows, feature = "engine"))]
#[test]
fn only_the_pinned_module_is_loaded() {
    for bytes in [&b""[..], b"\0asm\x01\0\0\0", b"\x7fELF\x02\x01\x01\0"] {
        assert_eq!(load(bytes).map(|_| ()), Err(LoadError::NotPinned));
    }
}

/// The configuration is valid for an engine of this build, and keeps the choices the pinned
/// module was built with: none flips without this test saying so.
#[cfg(all(windows, feature = "engine"))]
#[test]
fn the_shared_configuration_makes_an_engine() {
    let config = config().expect("configuration");
    let shown = format!("{config:?}");
    for setting in [
        "generate_address_map: false",
        "epoch_interruption: true",
        "signals_based_traps: true",
        "parse_wasm_debuginfo: false",
    ] {
        assert!(shown.contains(setting), "{setting} in {shown}");
    }
    assert!(wasmtime::Engine::new(&config).is_ok());
}
