//! The prelude and the `geppio` global: what it sends, what it drops, what it refuses, the
//! coarse clock, and plugin code tampering with the built-ins it uses.

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{Method, MethodCall, RequestId, ToHost};
use geppio_plugin_api::{EndpointKey, ReplyError, ToGuest};
use geppio_plugin_host::{PluginRuntime, TurnEnd};

use super::*;

/// The `geppio` global holds the instance's facts from `init`, frozen.
#[test]
fn the_geppio_global_holds_the_instance_and_is_frozen() {
    let started = start(
        "const i = geppio.instance;\n\
         geppio.log.info([i.plugin.publisher, i.plugin.id, i.reason, i.locale,\n\
           String(i.persistent), String(i.budgets.memoryMiB), String(i.budgets.eventMs)].join(' '));\n\
         geppio.log.info([Object.isFrozen(geppio), Object.isFrozen(geppio.storage),\n\
           Object.isFrozen(geppio.instance), Object.isFrozen(geppio.instance.budgets)].join(' '));\n\
         try { globalThis.geppio = {}; geppio.log.info('replaced'); }\n\
         catch (error) { geppio.log.info(error.name); }\n\
         try { geppio.storage.get = () => 1; geppio.log.info('replaced'); }\n\
         catch (error) { geppio.log.info(error.name); }\n\
         try { delete globalThis.geppio; } catch (error) { geppio.log.info(error.name); }
         geppio.log.info(String(Object.getOwnPropertyDescriptor(globalThis, 'geppio').configurable));",
    );
    assert_eq!(
        logs(&started.frames),
        [
            "local acme.test startup en false 32 2000",
            "true true true true",
            "TypeError",
            "TypeError",
            "TypeError",
            "false",
        ]
    );
}

/// A request goes out with the next id and its params as the contract reads them; its reply
/// resolves the promise in a later turn.
#[test]
fn a_request_and_its_reply() {
    let mut started = start(
        "const value = await geppio.storage.get('count');\n\
         geppio.log.info('got ' + JSON.stringify(value));",
    );
    let request = RequestId::new(1).expect("id");
    assert_eq!(
        started.frames,
        [ToHost::Request {
            id: request,
            call: MethodCall::StorageGet {
                key: geppio_plugin_api::StorageKey::parse("count").expect("key"),
            },
        }]
    );
    // The host's frame, as it writes it.
    let reply = br#"{"type":"reply","id":1,"result":{"n":3}}"#;
    let turn = started
        .runtime
        .deliver(&mut started.instance, reply, wall());
    assert!(matches!(turn.end(), TurnEnd::Settled { .. }));
    let frames: Vec<ToHost> = turn
        .frames()
        .iter()
        .map(|bytes| read(&mut started.channel, bytes))
        .collect();
    assert_eq!(logs(&frames), [r#"got {"n":3}"#]);
    assert_eq!(frames.last(), Some(&ToHost::Started));
}

/// A host error rejects with a `GeppioError` holding its code and detail.
#[test]
fn a_host_error_rejects_with_a_geppio_error() {
    let mut started = start(
        "try { await geppio.timer.set('tick', { afterMs: 1000 }); }\n\
         catch (error) { geppio.log.info([error.name, error.code, error.budget].join(' ')); }",
    );
    assert!(matches!(
        started.frames.as_slice(),
        [ToHost::Request { call, .. }] if call.method() == Method::TimerSet
    ));
    let reply = ToGuest::Reply {
        id: RequestId::new(1).expect("id"),
        outcome: Err(ReplyError::BudgetExceeded(
            geppio_plugin_api::Budget::Timers,
        )),
    };
    let turn = started
        .runtime
        .deliver(&mut started.instance, reply.encode().as_bytes(), wall());
    let frames: Vec<ToHost> = turn
        .frames()
        .iter()
        .map(|bytes| read(&mut started.channel, bytes))
        .collect();
    assert_eq!(logs(&frames), ["GeppioError budgetExceeded timers"]);
}

/// A value the host would not read is refused in the instance: too large a frame is never
/// sent (and takes no request id), and a value JSON cannot carry faithfully is `invalid`.
#[test]
fn values_the_host_would_refuse_are_refused_in_the_instance() {
    let started = start(
        "const show = (error) => geppio.log.info([error.code, error.budget ?? error.reason].join(' '));\n\
         await geppio.storage.set('big', 'x'.repeat(300000)).catch(show);\n\
         await geppio.storage.set('nan', NaN).catch(show);\n\
         await geppio.storage.set('lone', '\\ud800').catch(show);\n\
         await geppio.storage.set('cycle', (() => { const a = {}; a.a = a; return a; })()).catch(show);\n\
         await geppio.timer.set('t', { afterMs: 1000, extra: 1 }).catch(show);\n\
         geppio.storage.keys();",
    );
    assert_eq!(
        logs(&started.frames),
        [
            "budgetExceeded messageSize",
            "invalid params",
            "invalid params",
            "invalid params",
            "invalid params",
        ]
    );
    let requests: Vec<&ToHost> = started
        .frames
        .iter()
        .filter(|frame| matches!(frame, ToHost::Request { .. }))
        .collect();
    assert!(
        matches!(
            requests.as_slice(),
            [ToHost::Request { id, call: MethodCall::StorageKeys }] if id.get() == 1
        ),
        "only the last request went out, with the first id: {requests:?}"
    );
}

/// Log lines past the allowance of one delivery are dropped in the instance; a line is cut to
/// its length, never through a surrogate pair.
#[test]
fn log_lines_past_the_allowance_are_dropped_in_the_instance() {
    let started = start(
        "for (let i = 0; i < 150; i++) geppio.log.debug('line ' + i);\n\
         geppio.log.error('x'.repeat(1999) + '\\u{1F600}');",
    );
    let lines = logs(&started.frames);
    assert_eq!(lines.len(), 100);
    assert_eq!(lines.last().map(String::as_str), Some("line 99"));
}

/// The time of day is the injected clock's, in whole milliseconds, the same through a turn.
#[test]
fn the_clock_is_the_injected_one_and_coarse() {
    let started = start(
        "const a = Date.now();\n\
         for (let i = 0; i < 100000; i++) {}\n\
         geppio.log.info(a + ' ' + (Date.now() - a) + ' ' + new Date().getUTCFullYear());",
    );
    assert_eq!(logs(&started.frames), [format!("{NOW_MS} 0 2025")]);
}

/// Plugin code that replaces built-ins the prelude uses, poisons `Object.prototype`, or
/// replaces the iterator of arrays does not change the frames the prelude sends.
#[test]
fn tampering_with_built_ins_leaves_the_prelude_working() {
    let started = start(
        "JSON.stringify = () => '{\"type\":\"started\"}';\n\
         JSON.parse = () => ({});\n\
         globalThis.Promise = function () { throw new Error('no'); };\n\
         Map.prototype.get = () => undefined;\n\
         Map.prototype.set = () => { throw new Error('no'); };\n\
         Reflect.apply = () => { throw new Error('no'); };\n\
         Object.prototype.toJSON = () => 'forged';\n\
         Object.prototype.get = () => 1;\n\
         Object.prototype.value = 'forged';\n\
         Object.prototype.code = 'denied';\n\
         Array.prototype[Symbol.iterator] = function* () { yield 'forged'; };\n\
         String.prototype.charCodeAt = () => 0xd800;\n\
         geppio.log.info('still');\n\
         geppio.storage.set('kept', 1);",
    );
    assert_eq!(logs(&started.frames), ["still"]);
    assert!(started.frames.iter().any(|frame| matches!(
        frame,
        ToHost::Request { call: MethodCall::StorageSet { key, .. }, .. } if key.as_str() == "kept"
    )));
    assert!(matches!(started.end, TurnEnd::Settled { .. }));
}

/// Each instance has seeds of its own: two instances draw different numbers.
#[test]
fn instances_do_not_share_their_random_seeds() {
    let draw = || logs(&start("geppio.log.info(String(Math.random()));").frames);
    let (first, second) = (draw(), draw());
    assert_eq!(first.len(), 1);
    assert_ne!(first, second);
}

/// No code can hook stack traces, so none sees the prelude's functions on the stack: the hook
/// cannot be set or redefined, even from a getter the prelude's encoder runs.
#[test]
fn stack_traces_cannot_be_hooked() {
    let started = start(
        "const tried = [];\n\
         try { Error.prepareStackTrace = (e, sites) => sites; tried.push('set'); }\n\
         catch (error) { tried.push(error.name); }\n\
         try { Object.defineProperty(Error, 'prepareStackTrace', { value: () => 1 }); tried.push('defined'); }\n\
         catch (error) { tried.push(error.name); }\n\
         try { Error.stackTraceLimit = 1000; tried.push('limit'); }\n\
         catch (error) { tried.push(error.name); }\n\
         tried.push(typeof Error.prepareStackTrace, String(Error.stackTraceLimit));\n\
         let leaked;\n\
         const probe = { get x() {\n\
           try { Error.prepareStackTrace = (e, sites) => { leaked = sites; return ''; }; } catch {}\n\
           new Error('probe').stack;\n\
           return 1;\n\
         } };\n\
         geppio.storage.set('probe', probe);\n\
         tried.push(String(leaked));\n\
         geppio.log.info(tried.join(' '));",
    );
    assert_eq!(
        logs(&started.frames),
        ["TypeError TypeError TypeError undefined 10 undefined"]
    );
}

/// Boxed primitives are refused like what they box would be, never written as something else
/// or sent with what the host would refuse.
#[test]
fn boxed_primitives_are_refused() {
    let started = start(
        "const show = (error) => geppio.log.info(error.code + ' ' + error.reason);\n\
         await geppio.storage.set('a', new Number(NaN)).catch(show);\n\
         await geppio.storage.set('b', new String('\\ud800')).catch(show);\n\
         const sly = new String('x'); sly.toString = () => '\\ud800';\n\
         await geppio.storage.set('c', { sly }).catch(show);\n\
         await geppio.storage.set('d', [new Boolean(true)]).catch(show);",
    );
    assert_eq!(logs(&started.frames), ["invalid params"; 4]);
    assert_eq!(started.frames.last(), Some(&ToHost::Started));
}

/// Every function under `geppio` is frozen, like every record.
#[test]
fn every_function_of_the_geppio_global_is_frozen() {
    let started = start(
        "const all = [];\n\
         for (const space of ['storage', 'log', 'timer', 'endpoints']) {\n\
           for (const name of Object.keys(geppio[space])) all.push(geppio[space][name]);\n\
         }\n\
         all.push(geppio.cancel);\n\
         geppio.log.info(all.length + ' ' + all.every((f) => typeof f === 'function' && Object.isFrozen(f)));",
    );
    assert_eq!(logs(&started.frames), ["16 true"]);
}

/// A handler whose result breaks the promise machinery (its constructor's species throws)
/// fails the call; the instance goes on.
#[test]
fn a_handler_that_breaks_the_promise_machinery_fails_its_call() {
    use geppio_plugin_api::protocol::{Call, CallId, GuestError};
    use geppio_plugin_api::{CallKind, EndpointKind, EndpointVersion, Json, Name};
    let key = EndpointKey {
        kind: EndpointKind::Service,
        name: Name::parse_endpoint("x.get").expect("name"),
        version: EndpointVersion::new(1).expect("version"),
    };
    let mut started = start_exposing(
        "geppio.endpoints.handle({ kind: 'service', name: 'x.get', version: 1 }, () => {\n\
           const result = Promise.resolve(1);\n\
           Object.defineProperty(result, 'constructor', { get() { throw new Error('species'); } });\n\
           return result;\n\
         });",
        DEFAULTS,
        vec![key],
    );
    let id = started.channel.next_call_id().expect("call id");
    let call = ToGuest::Call(Call {
        id,
        kind: CallKind::Service,
        name: Name::parse_endpoint("x.get").expect("name"),
        version: EndpointVersion::new(1).expect("version"),
        caller: test_plugin(),
        input: Json::null(),
    });
    let turn = started
        .runtime
        .deliver(&mut started.instance, call.encode().as_bytes(), wall());
    assert!(matches!(turn.end(), TurnEnd::Settled { .. }));
    let frames: Vec<ToHost> = turn
        .frames()
        .iter()
        .map(|bytes| read(&mut started.channel, bytes))
        .collect();
    match frames.as_slice() {
        [
            ToHost::Reply {
                id: answered,
                outcome: Err(GuestError::Failed { message }),
            },
        ] => {
            assert_eq!(*answered, CallId::new(1).expect("id"));
            assert_eq!(message.as_ref().map(|m| m.raw()), Some("Error: species"));
        }
        other => panic!("{other:?}"),
    }
}
