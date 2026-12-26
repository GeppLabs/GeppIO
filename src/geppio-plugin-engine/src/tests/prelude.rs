//! The prelude and the `geppio` global: what it sends, what it drops, what it refuses, the
//! coarse clock, and plugin code tampering with the built-ins it uses.

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{Method, MethodCall, RequestId, ToHost};
use geppio_plugin_api::{EndpointKey, ReplyError, ToGuest};
use geppio_plugin_host::{PluginRuntime, TurnEnd};

use super::desk::Desk;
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
            held: None,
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
            [ToHost::Request { id, held: None, call: MethodCall::StorageKeys }] if id.get() == 1
        ),
        "only the last request went out, with the first id: {requests:?}"
    );
}

/// Wherever in a value: the member that JSON cannot carry faithfully, or could only by leaving
/// out what it was, refuses the whole; a value that holds none goes out as it is.
#[test]
fn a_value_is_refused_for_any_member_json_cannot_carry() {
    let started = start(
        r"const own = new Number(1);
        Object.setPrototypeOf(own, null);
        const refused = {
          'a lone surrogate': ['a', '\ud83d'],
          'the second half alone': { a: { b: 'x\ude00' } },
          'a lone surrogate in a key': { '\ud83d': 1 },
          'no number': [NaN],
          'an infinity': { a: -Infinity },
          'a number of its own': [new Number(1)],
          'a string of its own': { a: new String('x') },
          'a boolean of its own': [[new Boolean(false)]],
          'one of no prototype': [own],
          'a big integer': [1n],
          'a text to be written as it stands': [JSON.rawJSON('1')],
        };
        for (const [what, value] of Object.entries(refused)) {
          let outcome = 'sent';
          geppio.storage.set('k', value).catch((error) => { outcome = error.code + ' ' + error.reason; })
            .then(() => { if (outcome !== 'invalid params') geppio.log.info(what + ': ' + outcome); });
        }
        geppio.storage.set('k', { '\u{1F600}': '\u{1F600}', a: [undefined, () => 1, 0.5, -0, 7, true],
          b: Object.create(Number.prototype), c: undefined, d: new Date(0) });",
    );
    let mut sent = started.frames.iter().filter_map(|frame| match frame {
        ToHost::Request {
            call: MethodCall::StorageSet { value, .. },
            ..
        } => Some(value.encode()),
        _ => None,
    });
    assert_eq!(logs(&started.frames), [] as [String; 0]);
    assert_eq!(
        sent.next().as_deref(),
        Some(
            "{\"a\":[null,null,0.5,0,7,true],\"b\":{},\"d\":\"1970-01-01T00:00:00.000Z\",\
             \"\u{1F600}\":\"\u{1F600}\"}"
        )
    );
    assert_eq!(sent.next(), None);
}

/// A name is no value: its text is looked at by itself, and refused as well.
#[test]
fn a_name_with_a_lone_surrogate_is_refused() {
    let started = start(
        r"const show = (error) => geppio.log.info(error.code + ' ' + error.reason);
        await geppio.storage.get('\ud83d').catch(show);
        await geppio.timer.clear('a\ude00').catch(show);
        geppio.storage.get('\u{1F600}');",
    );
    assert_eq!(logs(&started.frames), ["invalid params"; 2]);
    assert!(matches!(started.frames.last(), Some(ToHost::Started)));
}

/// Log lines past the allowance of one delivery are dropped in the instance.
#[test]
fn log_lines_past_the_allowance_are_dropped_in_the_instance() {
    let started = start("for (let i = 0; i < 150; i++) geppio.log.debug('line ' + i);");
    let lines = logs(&started.frames);
    assert_eq!(lines.len(), 100);
    assert_eq!(lines.last().map(String::as_str), Some("line 99"));
}

/// A line is cut to its length, 2,000 units, and never within a pair; what is half of one by
/// itself is replaced, at the cut as anywhere else.
#[test]
fn a_log_line_is_cut_to_its_length_and_never_within_a_pair() {
    let x = |times: usize| "x".repeat(times);
    let cases = [
        // The whole of it, and one more.
        ("'x'.repeat(2000)", x(2_000)),
        ("'x'.repeat(2001)", x(2_000)),
        // A pair over the cut, just before it and just after it.
        (r"'x'.repeat(1999) + '\u{1F600}'", x(1_999)),
        (
            r"'x'.repeat(1998) + '\u{1F600}' + 'x'",
            x(1_998) + "\u{1F600}",
        ),
        (r"'x'.repeat(2000) + '\u{1F600}'", x(2_000)),
        // Halves: the first of one at the cut, the second there, and both far from it.
        (r"'x'.repeat(1999) + '\ud83d' + 'x'", x(1_999) + "\u{FFFD}"),
        (r"'x'.repeat(1999) + '\ude00' + 'x'", x(1_999) + "\u{FFFD}"),
        (r"'\ude00x\ud83d'", "\u{FFFD}x\u{FFFD}".to_owned()),
        ("''", String::new()),
    ];
    let lines: Vec<&str> = cases.iter().map(|(line, _)| *line).collect();
    let started = start(&format!(
        "for (const line of [{}]) geppio.log.info(line);",
        lines.join(", ")
    ));
    let logged = logs(&started.frames);
    assert_eq!(logged.len(), cases.len());
    for ((line, wanted), logged) in cases.iter().zip(&logged) {
        assert_eq!(logged, wanted, "{line}");
    }
}

/// A name may hold millions of characters until its frame is found too large, and each is looked
/// at. The engine's own code looks, so a request takes a few times as long as writing its name
/// alone; the prelude's own would take many times as long as that.
#[test]
fn a_long_name_takes_only_a_few_times_as_long_as_its_text_alone() {
    let mut desk = Desk::patient(
        r"const long = '\u20ac'.repeat(500000);
        geppio.timer.on('ask', () => {
          for (let i = 0; i < 4; i++) geppio.storage.get(long).catch(() => {});
        });
        geppio.timer.on('write', () => { for (let i = 0; i < 4; i++) JSON.stringify(long); });",
    );
    let ratio = desk.ratio("ask", "write", |_| {});
    assert!(ratio < 8.0, "{ratio:.2} times as long as writing it");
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
         String.prototype.slice = () => { throw new Error('no'); };\n\
         String.prototype.isWellFormed = () => false;\n\
         String.prototype.toWellFormed = () => 'forged';\n\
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
