//! The embedded module loads through the platform crate's pinned loader and runs a plugin's
//! module from bytecode in a context that compiles no source.

use std::sync::OnceLock;

use wasmtime::ExternType;

use crate::{Engine, Limits, RunError};

/// The engine, loaded once for the tests of this crate.
fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| Engine::load().expect("the embedded module loads"))
}

fn limits() -> Limits {
    Limits::new(32 * 1_048_576)
}

/// Compiles `source` and runs it in a new plugin instance.
fn run(source: &str) -> Result<(), RunError> {
    let bytecode = engine().compile(source.as_bytes(), limits())?;
    let mut instance = engine().start(limits())?;
    instance.run_module(&bytecode)
}

fn exception(result: Result<(), RunError>) -> String {
    match result {
        Err(RunError::Exception(text)) => text,
        other => panic!("expected an exception, got {other:?}"),
    }
}

#[test]
fn the_embedded_module_is_the_pinned_one_and_loads() {
    let bytes = include_bytes!("../module/engine.cwasm");
    assert_eq!(geppio_platform::engine::is_pinned(bytes), Ok(true));
    let _ = engine();
}

#[test]
fn the_module_imports_only_the_clock_and_exports_its_abi() {
    let module = engine().pre().module();
    let imports: Vec<(String, String, bool)> = module
        .imports()
        .map(|import| {
            let func = matches!(import.ty(), ExternType::Func(_));
            (import.module().to_owned(), import.name().to_owned(), func)
        })
        .collect();
    assert_eq!(
        imports,
        [("env".to_owned(), "__rquickjs_host_now_us".to_owned(), true)]
    );
    let mut exports: Vec<String> = module.exports().map(|e| e.name().to_owned()).collect();
    exports.sort();
    assert_eq!(
        exports,
        [
            "geppio_compile",
            "geppio_init",
            "geppio_input",
            "geppio_load",
            "geppio_output_len",
            "geppio_output_ptr",
            "memory"
        ]
    );
}

#[test]
fn a_plugin_module_compiles_to_bytecode_and_runs_from_it() {
    assert_eq!(
        run("const answer = [6, 7].reduce((a, b) => a * b);\n\
             if (answer !== 42) throw new Error('arithmetic');\n\
             await Promise.resolve();\n\
             export default answer;"),
        Ok(())
    );
    let bytecode = engine()
        .compile(b"export const x = 1;", limits())
        .expect("bytecode");
    assert!(!bytecode.is_empty());
    assert!(
        !bytecode.windows(b"const x".len()).any(|w| w == b"const x"),
        "the bytecode holds no source"
    );
}

#[test]
fn an_exception_is_reported_with_its_text() {
    assert_eq!(
        exception(run("throw new TypeError('not this');")),
        "TypeError: not this"
    );
    assert_eq!(
        exception(run("await Promise.reject(new RangeError('later'));")),
        "RangeError: later"
    );
}

/// A plugin's context compiles no source: `eval`, indirect `eval` and every constructor of the
/// `Function` family throw, so the only code that runs is the bytecode the host compiled.
#[test]
fn a_plugin_context_compiles_no_source() {
    for source in [
        "eval('1');",
        "(0, eval)('1');",
        "new Function('return 1')();",
        "Function('return 1')();",
        "(async function () {}).constructor('return 1');",
        "(function* () {}).constructor('yield 1');",
        "(async function* () {}).constructor('yield 1');",
    ] {
        assert_eq!(
            exception(run(source)),
            "TypeError: eval is not supported",
            "{source}"
        );
    }
}

/// A plugin's module imports nothing: a static import fails to link and a dynamic one
/// rejects.
#[test]
fn a_plugin_module_imports_nothing() {
    for source in ["import 'other';", "await import('other');"] {
        assert_eq!(
            exception(run(source)),
            "ReferenceError: could not load module 'other'",
            "{source}"
        );
    }
}

/// Compiling only parses: code that throws or loops at the top level compiles; a syntax
/// error is reported.
#[test]
fn the_compile_only_context_runs_nothing() {
    assert!(
        engine()
            .compile(b"throw new Error('ran');", limits())
            .is_ok()
    );
    assert!(engine().compile(b"for (;;) {}", limits()).is_ok());
    assert!(matches!(
        engine().compile(b"export const = ;", limits()),
        Err(RunError::Exception(text)) if text.starts_with("SyntaxError")
    ));
}

/// Each context does its own operation only.
#[test]
fn a_plugin_instance_compiles_nothing_and_a_compiler_runs_nothing() {
    let mut plugin = engine().start(limits()).expect("plugin instance");
    assert!(matches!(
        plugin.compile(b"export const x = 1;"),
        Err(RunError::Failed(_))
    ));
    let bytecode = engine()
        .compile(b"export const x = 1;", limits())
        .expect("bytecode");
    let mut compiler =
        crate::Instance::start(engine().pre(), limits(), crate::instance::Mode::Compile)
            .expect("compile-only instance");
    assert!(matches!(
        compiler.run_module(&bytecode),
        Err(RunError::Failed(_))
    ));
}

/// The memory cap holds: code that keeps allocating ends with the engine's out-of-memory
/// error or a trap, never with more memory than its cap.
#[test]
fn an_instance_cannot_grow_past_its_memory_cap() {
    let bytecode = engine()
        .compile(
            b"const kept = []; for (;;) kept.push(new Array(100000).fill(1));",
            limits(),
        )
        .expect("bytecode");
    let cap = 8 * 1_048_576;
    let mut instance = engine().start(Limits::new(cap)).expect("instance");
    let result = instance.run_module(&bytecode);
    assert!(
        matches!(&result, Err(RunError::Exception(text)) if text == "InternalError: out of memory")
            || result == Err(RunError::Trap),
        "{result:?}"
    );
    assert!(instance.memory_bytes() <= cap);
}
