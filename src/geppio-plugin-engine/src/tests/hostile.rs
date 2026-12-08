//! Hostile code at the edges: recursion at the stack limit on a thread with just the stack the
//! engine requires, sources that break their memory or time while they compile, a turn past
//! its frames, a host frame too large, and limits past any budget. Each ends in an error the
//! plugin sees or in a breach that ends its instance; never in an overflow of the native
//! stack, and the engine goes on.

use std::sync::mpsc;
use std::time::Duration;

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::limits;
use geppio_plugin_host::{Breach, PluginRuntime, TurnEnd};

use super::*;
use crate::instance::{Failure, Instance, Mode};
use crate::{CompileError, Limits, stack_for};

fn limits() -> Limits {
    Limits {
        memory_bytes: 32 * 1_048_576,
        time_ms: 2_000,
    }
}

/// Runs `source` on a thread made with the stack the engine requires and `spare` more for the
/// test's own frames; how its first turn ended and what it logged.
fn on_a_tight_thread(source: &'static str, spare: usize) -> (TurnEnd, Vec<String>) {
    let (sent, received) = mpsc::channel();
    std::thread::Builder::new()
        .stack_size(stack_for(spare))
        .spawn(move || {
            let started = start(source);
            let _ = sent.send((started.end, logs(&started.frames)));
        })
        .expect("thread");
    received
        .recv_timeout(Duration::from_secs(120))
        .expect("the code ended")
}

/// Recursion as deep as it goes, in plugin code and inside the engine's own code (deeply
/// nested JSON, a deeply nested pattern, a chain of `toString`), and a call to the host at
/// the deepest point: an error the code sees, or a trap; the thread survives.
#[test]
fn recursion_at_the_stack_limit_never_overflows_the_thread() {
    let sources: [&'static str; 5] = [
        "function deeper(n) { return deeper(n + 1) + 1; }\n\
         try { deeper(0); } catch (error) { geppio.log.info(error.name); }",
        "try { JSON.parse('['.repeat(200000) + ']'.repeat(200000)); }\n\
         catch (error) { geppio.log.info(error.name); }",
        "try { new RegExp('('.repeat(50000) + 'a' + ')'.repeat(50000)); }\n\
         catch (error) { geppio.log.info(error.name); }",
        "let chain = { toString() { return 'end'; } };\n\
         for (let i = 0; i < 50000; i++) { const inner = chain; chain = { toString() { return String(inner); } }; }\n\
         try { String(chain); } catch (error) { geppio.log.info(error.name); }",
        "function deeper(n) {\n\
           try { return deeper(n + 1); }\n\
           catch (error) { geppio.log.info('deepest ' + (n > 100)); return 0; }\n\
         }\n\
         deeper(0);",
    ];
    for source in sources {
        let (end, lines) = on_a_tight_thread(source, 128 * 1_024);
        match end {
            TurnEnd::Settled { .. } => assert!(!lines.is_empty(), "{source}: seen"),
            // The engine's own trap, or its memory: either ends the instance.
            TurnEnd::Breach(breach) => {
                assert!(
                    matches!(breach, Breach::Trap | Breach::Memory),
                    "{source}: {breach:?}"
                )
            }
        }
    }
}

/// A source whose compilation breaks its memory, or its time, is that breach; the engine
/// compiles the next source.
#[test]
fn a_compilation_that_breaks_its_budget_is_a_breach_and_the_next_one_compiles() {
    let engine = engine();
    let large = format!(
        "let total = 0{};\nexport default total;",
        "+1".repeat(1_000_000)
    );
    let tight = Limits {
        memory_bytes: 3 * 1_048_576,
        time_ms: 2_000,
    };
    assert_eq!(
        engine.compile(large.as_bytes(), tight),
        Err(CompileError::Breach(Breach::Memory))
    );
    assert!(engine.compile(b"export const x = 1;", limits()).is_ok());

    let mut compiler = Instance::start(
        engine.pre(),
        engine.ticker(),
        Mode::Compile,
        64 * 1_048_576,
        2_000,
    )
    .expect("compile-only instance");
    let result = compiler.run(engine.ticker(), 5, |c| c.compile(large.as_bytes()));
    assert_eq!(result, Err(Failure::Breach(Breach::Time)));
    assert!(engine.compile(b"export const x = 1;", limits()).is_ok());
}

/// Limits past any budget are clamped: the engine neither overflows nor reserves them.
#[test]
fn limits_past_any_budget_are_clamped() {
    let huge = Limits {
        memory_bytes: usize::MAX,
        time_ms: u64::MAX,
    };
    assert!(engine().compile(b"export const x = 1;", huge).is_ok());
}

/// More requests in one turn than a turn may hold end it as a flood: the instance is
/// disposed, and the host reads none of the turn's frames.
#[test]
fn a_turn_past_its_frames_is_a_flood() {
    let mut started = start("for (let i = 0; i < 1100; i++) geppio.storage.keys();");
    assert_eq!(started.end, TurnEnd::Breach(Breach::Trap));
    assert!(started.instance.memory_bytes().is_none(), "disposed");
    let turn = started
        .runtime
        .deliver(&mut started.instance, &init(DEFAULTS), wall());
    assert_eq!(turn.end(), TurnEnd::Breach(Breach::Trap));
}

/// The frames of a flooded turn say so, for the host.
#[test]
fn a_flooded_turn_says_so() {
    let manifest = test_manifest();
    let mut runtime = runtime();
    let launch = geppio_plugin_host::Launch {
        manifest: &manifest,
        code: b"for (let i = 0; i < 1100; i++) geppio.storage.keys();",
        budgets: DEFAULTS,
    };
    let mut instance = runtime.start(launch, wall()).expect("starts");
    let turn = runtime.deliver(&mut instance, &init(DEFAULTS), wall());
    assert!(turn.frames().flooded());
}

/// A host frame larger than any frame may be disposes the instance.
#[test]
fn a_host_frame_too_large_disposes_the_instance() {
    let mut started = start("geppio.log.info('ready');");
    let frame = vec![b' '; limits::FRAME_BYTES + 1];
    let turn = started
        .runtime
        .deliver(&mut started.instance, &frame, wall());
    assert_eq!(turn.end(), TurnEnd::Breach(Breach::Trap));
    assert!(started.instance.memory_bytes().is_none(), "disposed");
}
