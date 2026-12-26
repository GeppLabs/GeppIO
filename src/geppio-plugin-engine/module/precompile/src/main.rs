//! Precompiles the plugin engine's module for the application, at build time only:
//!
//! ```text
//! geppio-plugin-engine-precompile <module.wasm> <artefact.cwasm>
//! ```
//!
//! It reads the WebAssembly module, checks that it imports and exports exactly what the
//! engine's module does (no system interface, nothing else from the host), compiles it with
//! the application's own engine configuration (`geppio_platform::engine::config`) for the
//! portable target (`geppio_platform::engine::TARGET`: no feature of the build machine's
//! processor), writes the artefact and prints the size and SHA-256 of both files. The same
//! module and the same configuration give the same artefact, byte for byte.

use std::path::PathBuf;
use std::process::ExitCode;

use geppio_platform::{digest, engine};
use wasmtime::{Engine, ExternType, Module};

/// What the module imports: the one way to send the host a frame, and the clock of the
/// engine's C library; nothing else.
const IMPORTS: [(&str, &str, Kind); 2] = [
    ("env", "geppio_send", Kind::Func),
    ("env", "__rquickjs_host_now_us", Kind::Func),
];

/// What the module exports.
const EXPORTS: [(&str, Kind); 11] = [
    ("memory", Kind::Memory),
    ("geppio_input", Kind::Func),
    ("geppio_output_ptr", Kind::Func),
    ("geppio_output_len", Kind::Func),
    ("geppio_init", Kind::Func),
    ("geppio_compile", Kind::Func),
    ("geppio_compile_prelude", Kind::Func),
    ("geppio_prelude", Kind::Func),
    ("geppio_deliver", Kind::Func),
    ("geppio_start", Kind::Func),
    ("geppio_go_on", Kind::Func),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Func,
    Memory,
    Other,
}

fn kind(ty: &ExternType) -> Kind {
    match ty {
        ExternType::Func(_) => Kind::Func,
        ExternType::Memory(_) => Kind::Memory,
        _ => Kind::Other,
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn describe(label: &str, bytes: &[u8]) -> Result<String, String> {
    let sha = digest::sha256(bytes).ok_or("the system could not compute a SHA-256")?;
    Ok(format!(
        "{label} {} bytes, sha256 {}",
        bytes.len(),
        hex(&sha)
    ))
}

/// The module's imports and exports are exactly the engine's.
fn check_interface(module: &Module) -> Result<(), String> {
    let mut imports: Vec<(String, String, Kind)> = module
        .imports()
        .map(|import| {
            let kind = kind(&import.ty());
            (import.module().to_owned(), import.name().to_owned(), kind)
        })
        .collect();
    imports.sort();
    let mut expected: Vec<(String, String, Kind)> = IMPORTS
        .iter()
        .map(|(module, name, kind)| ((*module).to_owned(), (*name).to_owned(), *kind))
        .collect();
    expected.sort();
    if imports != expected {
        return Err(format!(
            "the module imports {imports:?}; the engine's module imports exactly {expected:?}"
        ));
    }
    let mut exports: Vec<(String, Kind)> = module
        .exports()
        .map(|export| (export.name().to_owned(), kind(&export.ty())))
        .collect();
    exports.sort_by(|a, b| a.0.cmp(&b.0));
    let mut expected: Vec<(String, Kind)> = EXPORTS
        .iter()
        .map(|(name, kind)| ((*name).to_owned(), *kind))
        .collect();
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    if exports != expected {
        return Err(format!(
            "the module exports {exports:?}; the engine's module exports exactly {expected:?}"
        ));
    }
    Ok(())
}

fn run(input: PathBuf, output: PathBuf) -> Result<(), String> {
    let wasm = std::fs::read(&input).map_err(|e| format!("{}: {e}", input.display()))?;
    // The shared configuration sets the target, so no feature of this machine's processor
    // reaches the artefact.
    let config = engine::config().map_err(|e| format!("configuration: {e}"))?;
    let compiler = Engine::new(&config).map_err(|e| format!("engine: {e}"))?;
    let module = Module::new(&compiler, &wasm).map_err(|e| format!("module: {e:?}"))?;
    check_interface(&module)?;
    let artefact = compiler
        .precompile_module(&wasm)
        .map_err(|e| format!("precompile: {e:?}"))?;
    std::fs::write(&output, &artefact).map_err(|e| format!("{}: {e}", output.display()))?;
    println!("{}", describe("module  ", &wasm)?);
    println!("{}", describe("artefact", &artefact)?);
    Ok(())
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(input), Some(output), None) = (args.next(), args.next(), args.next()) else {
        eprintln!("usage: geppio-plugin-engine-precompile <module.wasm> <artefact.cwasm>");
        return ExitCode::from(2);
    };
    match run(input.into(), output.into()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("geppio-plugin-engine-precompile: {message}");
            ExitCode::FAILURE
        }
    }
}
