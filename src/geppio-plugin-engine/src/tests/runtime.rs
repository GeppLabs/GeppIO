//! Loading, compiling, starting, breaches and disposal.

use std::time::Duration;

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::ToHost;
use geppio_plugin_host::{Breach, Launch, PluginRuntime, TurnEnd};
use wasmtime::ExternType;

use super::*;
use crate::instance::{Failure, Instance, Mode};
use crate::{CompileError, Limits, stack_for};

fn limits() -> Limits {
    Limits {
        memory_bytes: 32 * 1_048_576,
        time_ms: 2_000,
    }
}

#[test]
fn the_embedded_module_is_the_pinned_one_and_loads() {
    let bytes = include_bytes!("../../module/engine.cwasm");
    assert_eq!(geppio_platform::engine::is_pinned(bytes), Ok(true));
    let _ = engine();
}

#[test]
fn the_module_imports_only_the_host_and_exports_its_abi() {
    let engine = engine();
    let module = engine.pre().module();
    let mut imports: Vec<(String, String, bool)> = module
        .imports()
        .map(|import| {
            let func = matches!(import.ty(), ExternType::Func(_));
            (import.module().to_owned(), import.name().to_owned(), func)
        })
        .collect();
    imports.sort();
    assert_eq!(
        imports,
        [
            ("env".to_owned(), "__rquickjs_host_now_us".to_owned(), true),
            ("env".to_owned(), "geppio_send".to_owned(), true),
        ]
    );
    let mut exports: Vec<String> = module.exports().map(|e| e.name().to_owned()).collect();
    exports.sort();
    assert_eq!(
        exports,
        [
            "geppio_compile",
            "geppio_compile_prelude",
            "geppio_deliver",
            "geppio_go_on",
            "geppio_init",
            "geppio_input",
            "geppio_output_len",
            "geppio_output_ptr",
            "geppio_prelude",
            "geppio_start",
            "memory"
        ]
    );
}

/// Compiling only parses: code that throws or loops at the top level compiles, the bytecode
/// holds no source text, and a syntax error is a rejected source.
#[test]
fn the_compile_only_instance_parses_and_runs_nothing() {
    let engine = engine();
    assert!(engine.compile(b"throw new Error('ran');", limits()).is_ok());
    assert!(engine.compile(b"for (;;) {}", limits()).is_ok());
    let bytecode = engine
        .compile(b"export const distinctive = 1;", limits())
        .expect("bytecode");
    assert!(!bytecode.is_empty());
    assert!(
        !bytecode
            .bytes()
            .windows(b"const distinctive".len())
            .any(|w| w == b"const distinctive"),
        "no source in the bytecode"
    );
    assert_eq!(
        bytecode.source_sha256(),
        geppio_platform::digest::sha256(b"export const distinctive = 1;").expect("digest")
    );
    assert_eq!(
        engine.compile(b"export const = ;", limits()),
        Err(CompileError::Rejected)
    );
}

/// A source that does not compile is a failed start, and one source is compiled once.
#[test]
fn a_rejected_source_fails_the_start_and_sources_are_compiled_once() {
    let manifest = test_manifest();
    let mut runtime = runtime();
    let bad = Launch {
        manifest: &manifest,
        code: b"export const = ;",
        budgets: DEFAULTS,
    };
    assert!(matches!(runtime.start(bad, wall()), Err(Breach::Trap)));
    let good = Launch {
        manifest: &manifest,
        code: b"export {};",
        budgets: DEFAULTS,
    };
    let first = runtime.start(good, wall()).expect("starts");
    let second = runtime.start(good, wall()).expect("starts");
    assert_eq!(runtime.cached(), 1);
    runtime.stop(first);
    runtime.stop(second);
}

/// A growth past the cap is a memory breach, decided by the host's limiter: the instance traps
/// at once, so the code never catches an out-of-memory error; it is disposed and runs nothing
/// more.
#[test]
fn a_growth_past_the_cap_is_a_memory_breach_even_if_caught() {
    let mut started = start(
        "const kept = [];\n\
         try { for (;;) kept.push(new Array(100000).fill(1)); }\n\
         catch (error) { geppio.log.info('caught'); }",
    );
    assert_eq!(started.end, TurnEnd::Breach(Breach::Memory));
    assert!(logs(&started.frames).is_empty(), "never caught");
    assert!(started.instance.memory_bytes().is_none(), "disposed");
    let turn = started
        .runtime
        .deliver(&mut started.instance, &init(DEFAULTS), wall());
    assert_eq!(turn.end(), TurnEnd::Breach(Breach::Trap));
    assert!(turn.frames().is_empty());
}

/// Code that never returns is interrupted at its deadline in real time (a time breach); the
/// bound asserted is generous, the property is the interruption. The code runs on a thread of
/// its own, so the test fails instead of hanging if interruption breaks.
#[test]
fn a_loop_is_interrupted_at_its_deadline() {
    let (sent, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let engine = engine();
        let mut instance = Instance::start(
            engine.pre(),
            engine.ticker(),
            Mode::Plugin,
            32 * 1_048_576,
            2_000,
        )
        .expect("instance");
        let prelude = engine.prelude().bytes();
        instance
            .run(engine.ticker(), 2_000, |i| i.load_prelude(prelude))
            .expect("prelude");
        let bytecode = engine.compile(b"for (;;) {}", limits()).expect("bytecode");
        let result = instance.run(engine.ticker(), 100, |i| {
            i.deliver(&init(DEFAULTS))?;
            i.start_module(bytecode.bytes())
        });
        let _ = sent.send((result, instance.dead()));
    });
    let (result, dead) = received
        .recv_timeout(Duration::from_secs(60))
        .expect("the loop was interrupted");
    assert_eq!(result, Err(Failure::Breach(Breach::Time)));
    assert!(dead);
}

/// The engine runs code only on a thread with the stack it needs; on another it refuses.
#[test]
fn a_thread_with_too_little_stack_runs_no_code() {
    let engine = engine();
    let refused = std::thread::Builder::new()
        .stack_size(256 * 1_024)
        .spawn(move || engine.compile(b"export {};", limits()))
        .expect("thread")
        .join()
        .expect("joined");
    assert_eq!(refused, Err(CompileError::Breach(Breach::Trap)));
}

/// One engine per process, so one ticker: a second load while one lives is refused. The
/// plugins' thread has the stack an instance needs.
#[test]
fn one_engine_per_process_on_a_thread_with_its_stack() {
    let _held = engine();
    assert_eq!(Engine::load().err(), Some(crate::EngineError::Loaded));
    let ran = crate::host_thread()
        .spawn(|| {
            start("geppio.log.info('on the plugins thread');")
                .frames
                .len()
        })
        .expect("the plugins' thread")
        .join()
        .expect("joined");
    assert_eq!(ran, 2, "its log line and `started`");
    assert_eq!(crate::HOST_THREAD_STACK, stack_for(512 * 1_024));
}

/// The first turn runs the plugin's module after `init`; `started` comes when its evaluation
/// settles.
#[test]
fn a_plugin_starts_from_its_bytecode() {
    let started = start("geppio.log.info('hello');");
    assert!(matches!(started.end, TurnEnd::Settled { .. }));
    assert_eq!(logs(&started.frames), ["hello"]);
    assert_eq!(started.frames.last(), Some(&ToHost::Started));
}

/// An exception at start is a failed start with the plugin's text, thrown at once or after
/// awaiting.
#[test]
fn a_thrown_error_at_start_is_a_failed_start_with_its_text() {
    for (source, text) in [
        ("throw new TypeError('not this');", "TypeError: not this"),
        (
            "await Promise.reject(new RangeError('later'));",
            "RangeError: later",
        ),
        ("throw 'plain';", "plain"),
    ] {
        let started = start(source);
        match started.frames.as_slice() {
            [ToHost::StartFailed(message)] => assert_eq!(message.raw(), text, "{source}"),
            other => panic!("{source}: {other:?}"),
        }
    }
}

/// A plugin's context compiles no source: `eval` and every constructor of the `Function`
/// family throw, so the only code that runs is the bytecode the host compiled.
#[test]
fn a_plugin_context_compiles_no_source() {
    let started = start(
        "const attempts = [\n\
           () => eval('1'),\n\
           () => (0, eval)('1'),\n\
           () => new Function('return 1')(),\n\
           () => Function('return 1')(),\n\
           () => (async function () {}).constructor('return 1'),\n\
           () => (function* () {}).constructor('yield 1'),\n\
           () => (async function* () {}).constructor('yield 1'),\n\
         ];\n\
         for (const attempt of attempts) {\n\
           try { attempt(); geppio.log.info('ran'); }\n\
           catch (error) { geppio.log.info(String(error)); }\n\
         }",
    );
    let lines = logs(&started.frames);
    assert_eq!(lines.len(), 7);
    assert!(
        lines
            .iter()
            .all(|line| line == "TypeError: eval is not supported"),
        "{lines:?}"
    );
}

/// A plugin's module imports nothing: a static import (the prelude's module included) does
/// not even compile, so the start fails; a dynamic one rejects, and the module with it.
#[test]
fn a_plugin_module_imports_nothing() {
    let manifest = test_manifest();
    let mut runtime = runtime();
    for source in [
        "import 'other';",
        "import { setup } from 'prelude'; setup(() => 0);",
    ] {
        let launch = Launch {
            manifest: &manifest,
            code: source.as_bytes(),
            budgets: DEFAULTS,
        };
        assert!(
            matches!(runtime.start(launch, wall()), Err(Breach::Trap)),
            "{source}"
        );
    }
    let started = start("await import('other');");
    match started.frames.as_slice() {
        [ToHost::StartFailed(message)] => assert_eq!(
            message.raw(),
            "ReferenceError: could not load module 'other'"
        ),
        other => panic!("{other:?}"),
    }
    // The prelude's module is refused by its name like any other.
    let started = start(
        "let outcome;\n\
         try { const prelude = await import('prelude'); prelude.setup(() => 0); outcome = 'set up'; }\n\
         catch (error) { outcome = String(error); }\n\
         geppio.log.info(outcome);",
    );
    assert_eq!(
        logs(&started.frames),
        ["ReferenceError: could not load module 'prelude'"]
    );
}
