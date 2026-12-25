// The prelude: the `geppio` global and the frames it speaks with the host (the plugin API's
// design, sections 6 and 8). It is part of the engine module, compiled by the engine's
// compile-only instance and run in each plugin's context before the plugin's code. The host
// never relies on it: every frame it sends is read strictly by the host, so what plugin code
// does to it can only harm that plugin.
//
// Everything it uses is captured before plugin code runs and called through the captured
// `Reflect.apply`; the objects it reads or writes itself have no prototype; its state lives
// in the closures `setup` makes, which only the engine calls, once.

const ObjectCtor = Object;
const create = ObjectCtor.create;
const freeze = ObjectCtor.freeze;
const defineProperty = ObjectCtor.defineProperty;
const getOwnPropertyNames = ObjectCtor.getOwnPropertyNames;
const hasOwn = ObjectCtor.hasOwn;
const apply = Reflect.apply;
const isArray = Array.isArray;
const parse = JSON.parse;
const stringify = JSON.stringify;
const PromiseCtor = Promise;
const promiseResolve = Promise.resolve;
const promiseThen = Promise.prototype.then;
const MapCtor = Map;
const mapGet = Map.prototype.get;
const mapSet = Map.prototype.set;
const mapHas = Map.prototype.has;
const mapDelete = Map.prototype.delete;
const ErrorCtor = Error;
const TypeErrorCtor = TypeError;
const StringCtor = String;
const sliceString = String.prototype.slice;
const isWellFormed = String.prototype.isWellFormed;
const toWellFormed = String.prototype.toWellFormed;
const isInteger = Number.isInteger;
const globalObject = globalThis;

// The most log lines one delivery sends; later ones are dropped here (the host drops them too).
const TURN_LOG_LINES = 100;
const LOG_UNITS = 2000;
const START_FAILED_UNITS = 2000;
const FAILED_UNITS = 1000;
// The frames of an error's stack text, fixed.
const STACK_TRACE_LIMIT = 10;

// What a value may hold so that the host can read any frame it goes out in (`VALUE_DEPTH` and
// `VALUE_PARTS` of the contract): its levels of lists and objects, and its parts, each list,
// object, text, number, true, false and null being one. A frame the host cannot read ends the
// instance, so a value past either is refused here.
const LEVELS = 32;
const PARTS = 65520;

// The pace of the requests (`pacer`): while this many await their answer the others wait here,
// but each thing under way may have one beside them. Those are the start; the calls taken and
// not answered, 64 at most; a handler of each timer, 16; and the handlers of events, 33: the host
// hands an event over only when no answer is left to take, so the earlier ones wait for nothing
// but calls, of which 32 at most are in flight. So with LEFT at most 498 await an answer, unless
// the plugin's own code heaps up more: handlers of a repeating timer that outlast its interval or
// never end, and work it leaves running after it answered a call, as often as others call it.
// OWED bounds those.
const UNANSWERED = 256;
// What waits as the handler of a call ends goes out with its answer, when no more than this many
// await theirs then. So a caller seldom waits for what the plugin has to do besides, and the
// plugin's other work is seldom done in the name of a caller whose call only waits to be answered.
const LEFT = 384;
// The most that may await an answer: with so many waiting for it, the host ends an instance that
// asks once more (`OWED_ANSWERS`). One more is refused here instead,
// `budgetExceeded`/`pendingRequests`.
const OWED = 1024;
// The UTF-16 units of the requests one delivery sends before the others wait: 3 MiB at most, and
// a frame more. With an answer to each of 64 calls and the log lines, that stays within what the
// host takes of one delivery (`MAX_TURN_FRAMES`, `TURN_BYTES`).
const TURN_UNITS = 1048576;

let used = false;

const get = (map, key) => apply(mapGet, map, [key]);
const put = (map, key, value) => apply(mapSet, map, [key, value]);
const has = (map, key) => apply(mapHas, map, [key]);
const remove = (map, key) => apply(mapDelete, map, [key]);
const then = (promise, fulfilled, rejected) => apply(promiseThen, promise, [fulfilled, rejected]);
const settled = (value) => apply(promiseResolve, PromiseCtor, [value]);
const own = (object, name) => (hasOwn(object, name) ? object[name] : undefined);

// An object without a prototype, from name and value pairs.
function fields() {
  const made = create(null);
  for (let i = 0; i < arguments.length; i += 2) made[arguments[i]] = arguments[i + 1];
  return made;
}

// A data property no code can change.
const fixed = (value) =>
  fields("value", value, "writable", false, "enumerable", false, "configurable", false);

// Whether `text` holds a lone surrogate.
const lone = (text) => !apply(isWellFormed, text, []);

// `text` well formed (each lone surrogate replaced) and at most `units` UTF-16 units, never
// cutting a pair: the first half of one is lone by itself, and no more with the second.
function bounded(text, units) {
  const part = (from, to) => apply(sliceString, text, [from, to]);
  const cuts = lone(part(units - 1, units)) && !lone(part(units - 1, units + 1));
  return apply(toWellFormed, part(0, cuts ? units - 1 : units), []);
}

// The text of a thrown value, for a person: `name: message` of an error, otherwise the value
// as a string; never throws.
function describe(thrown) {
  try {
    if (thrown !== null && (typeof thrown === "object" || typeof thrown === "function")) {
      const message = thrown.message;
      if (typeof message === "string") {
        const name = typeof thrown.name === "string" ? thrown.name : "Error";
        return name + ": " + message;
      }
    }
    return StringCtor(thrown);
  } catch {
    return "exception";
  }
}

const DETAILS = freeze(["reason", "budget", "field", "failure"]);

// A `GeppioError` for the error object `error` of a host frame (or made here).
function geppioError(error) {
  const code = own(error, "code");
  const detail = own(error, "reason") ?? own(error, "budget") ?? own(error, "failure");
  const message = own(error, "message");
  const text = typeof message === "string" ? message : detail ? code + ": " + detail : code;
  const made = new ErrorCtor(text);
  defineProperty(made, "name", fields("value", "GeppioError"));
  defineProperty(made, "code", fields("value", code, "enumerable", true));
  for (let i = 0; i < DETAILS.length; i++) {
    const member = DETAILS[i];
    if (hasOwn(error, member)) {
      defineProperty(made, member, fields("value", error[member], "enumerable", true));
    }
  }
  return freeze(made);
}

function local(code, detail) {
  if (code === "invalid") return geppioError(fields("code", code, "reason", detail));
  if (code === "budgetExceeded") return geppioError(fields("code", code, "budget", detail));
  return geppioError(fields("code", code));
}

// Whether `object` is a plain object with no own member but those `allowed` names.
function onlyMembers(object, allowed) {
  if (object === null || typeof object !== "object" || isArray(object)) return false;
  const names = getOwnPropertyNames(object);
  for (let i = 0; i < names.length; i++) {
    let known = false;
    for (let j = 0; j < allowed.length; j++) if (names[i] === allowed[j]) known = true;
    if (!known) return false;
  }
  return true;
}

const plainRef = (ref) => freeze(fields("publisher", ref.publisher, "id", ref.id));

// A frozen record of name and value pairs, each function in it frozen too.
function frozen() {
  const made = create(null);
  for (let i = 0; i < arguments.length; i += 2) {
    const value = arguments[i + 1];
    made[arguments[i]] = typeof value === "function" ? freeze(value) : value;
  }
  return freeze(made);
}

// `item` joins the end of `line`, or leaves the place it has there. One that left holds none of
// those that were beside it.
function join(line, item) {
  item.before = line.last;
  if (line.last === null) line.first = item;
  else line.last.after = item;
  line.last = item;
}
function leave(line, item) {
  if (item.before === null) line.first = item.after;
  else item.before.after = item.after;
  if (item.after === null) line.last = item.before;
  else item.after.before = item.before;
  item.before = null;
  item.after = null;
}

// The requests of plugin code, sent at a pace: however much it asks for at once, one delivery
// sends no more than the host takes of it, and no more answers wait for the instance than may.
// What is past the pace waits here, in order, and goes out as answers come.
//
// Each request keeps to its thing: the start, or the call, the event or the timer's event whose
// delivery it was made in; an answer goes on with the thing its request was made for. The host
// decides what a request may do by the delivery it comes in: who called, whose event it is. Sent
// in another thing's delivery, a request would leave behind the plugin it is made for, or be
// refused for one it has nothing to do with. So each thing has a line of its own, which only its
// own deliveries let out, and the first of a line goes out whatever the pace when none of its
// thing awaits an answer: no other delivery would come to let it go.
//
// A call is a thing that ends: once it is answered, what the plugin sends is no longer for its
// caller. So the answer waits as well, until no request waits that may have been made for the
// call: one made since it came and before its handler ended, in whatever thing's delivery, as the
// handler may have waited there for something it shares with others. When all of them fit in LEFT,
// those of this delivery's line go out for it past UNANSWERED, but never past TURN_UNITS. Any
// delivery may carry an answer. The wait ends, since a line goes on with each of its answers, and
// those come at once or within the time of a call: that time also ends the wait of two plugins for
// each other's answers. But the caller may stop waiting first: where a handler, of its call or of
// another, asked for thousands of things, or passed on more than one delivery sends to plugins
// that are slow.
//
// What is made after the handler ended holds no answer back, and one case of it escapes the host:
// made in the delivery of an answer that still carries the caller, past what that delivery sends,
// a request may go out with another answer of its line, which carries nobody. The host is to
// judge a request by the delivery it was made in.
function pacer(send) {
  let nextRequest = 0;
  // How many requests await their answer, in all.
  let unanswered = 0;
  // How many requests were made, in all: the number of the last. How many wait here, in any line.
  let made = 0;
  let waiting = 0;
  // The calls the plugin has not answered, in the order they came.
  const calls = fields("first", null, "last", null);
  // What this delivery sent: the units of its requests, and its cancels.
  let units = 0;
  let cancels = 0;
  // The thing this delivery is about: how many of its requests await their answer, and the first
  // and the last of those that wait here.
  let current = null;
  // Request id -> the request, until its answer comes or the host was told to drop it.
  const sent = new MapCtor();
  // Promise -> the request, until it settles.
  const byPromise = new MapCtor();

  // A delivery begins, about a thing of its own unless it is an answer.
  function begin() {
    units = 0;
    cancels = 0;
    current = fields("unanswered", 0, "first", null, "last", null);
  }

  function settle(request, settler, value) {
    remove(byPromise, request.promise);
    settler(value);
  }

  // `request` no longer awaits its answer.
  function forget(request) {
    remove(sent, request.id);
    request.thing.unanswered--;
    unanswered--;
  }

  // A call came. `earlier`: how many of those that wait here were made before it.
  function called() {
    const call = fields("since", made, "earlier", waiting, "until", 0, "waits", 0, "reply", null,
      "before", null, "after", null);
    join(calls, call);
    return call;
  }

  // The handler of `call` ended: `reply` sends its answer, now or once none waits that may have
  // been made for it. It runs no plugin code.
  function ended(call, reply) {
    call.until = made;
    call.waits = waiting - call.earlier;
    call.reply = reply;
    if (call.waits === 0) answer(call);
    else if (unanswered + call.waits <= LEFT) release(LEFT);
  }

  function answer(call) {
    leave(calls, call);
    call.reply();
  }

  // `request` waits here no more: it went out, was refused here or was given up.
  function gone(request) {
    waiting--;
    let call = calls.first;
    while (call !== null) {
      const next = call.after;
      if (request.number <= call.since) call.earlier--;
      else if (request.number <= call.until && --call.waits === 0) answer(call);
      call = next;
    }
  }

  // Sends what waits of this delivery's thing, in order, as far as the pace lets it: while fewer
  // than `most` await their answer.
  function release(most) {
    while (current.first !== null) {
      const paced = unanswered >= most || units >= TURN_UNITS;
      if (paced && current.unanswered > 0) return;
      const request = current.first;
      leave(current, request);
      const text = '{"type":"request","id":' + (nextRequest + 1) + request.text;
      request.text = "";
      const refused =
        unanswered >= OWED ? "pendingRequests" : send(text) !== 0 ? "messageSize" : null;
      if (refused === null) {
        request.id = ++nextRequest;
        put(sent, request.id, request);
        current.unanswered++;
        unanswered++;
        units += text.length;
      } else {
        settle(request, request.reject, local("budgetExceeded", refused));
      }
      gone(request);
    }
  }

  // A request: its promise. `voided`: the method answers nothing worth keeping.
  function ask(method, build, voided) {
    let resolve, reject;
    const promise = new PromiseCtor((yes, no) => {
      resolve = yes;
      reject = no;
    });
    try {
      const text = ',"method":' + stringify(method) + ',"params":' + build() + "}";
      const request = fields("id", 0, "number", ++made, "text", text, "thing", current,
        "before", null, "after", null, "promise", promise, "resolve", resolve,
        "reject", reject, "voided", voided);
      put(byPromise, promise, request);
      join(current, request);
      waiting++;
      release(UNANSWERED);
    } catch (error) {
      reject(error);
    }
    return promise;
  }

  // An answer: this delivery goes on with the thing its request was made for. It is counted
  // before the promise settles, which can run plugin code (a `then` it gave every object). A
  // promise that rejected already, given up, stays as it is.
  function answered(frame) {
    const request = get(sent, frame.id);
    if (request === undefined) return;
    current = request.thing;
    forget(request);
    if (hasOwn(frame, "error")) settle(request, request.reject, geppioError(frame.error));
    else settle(request, request.resolve, request.voided ? undefined : frame.result);
    release(UNANSWERED);
  }

  // `geppio.cancel`: the promise rejects now. A request that waits here just leaves. For one that
  // went out the host is told, and its answer never comes; except when requests of another thing
  // wait for that answer to go out, or when this delivery sent as much as it may: then the
  // answer still comes, for nobody.
  function cancel(promise) {
    const request = get(byPromise, promise);
    if (request === undefined) return false;
    const thing = request.thing;
    const awaited = thing !== current && thing.unanswered === 1 && thing.first !== null;
    if (request.id === 0) {
      leave(thing, request);
      gone(request);
    } else if (!awaited && units < TURN_UNITS && cancels < UNANSWERED) {
      forget(request);
      cancels++;
      send(stringify(fields("type", "cancel", "id", request.id)));
    }
    settle(request, request.reject, local("cancelled"));
    release(UNANSWERED);
    return true;
  }

  return fields("begin", begin, "ask", ask, "answered", answered, "cancel", cancel,
    "called", called, "ended", ended);
}

// The module's own code gives `send(text)`, which hands the host one frame (0: admitted) and
// never throws; `plain(key, member)`, which gives `member` back, or throws where `encode` refuses
// it; and `scan(text, levels, parts)`, which looks at the JSON text of a value: 0 when the host can
// read it, 1 when it holds a lone surrogate or too many levels, 2 when it holds too many parts.
export function setup(send, plain, scan) {
  if (used) throw new TypeErrorCtor("the prelude is set up once");
  used = true;

  // No code may hook the stack traces of errors: a hook would see the functions on the
  // stack, the prelude's among them.
  defineProperty(ErrorCtor, "prepareStackTrace", fixed(undefined));
  defineProperty(ErrorCtor, "stackTraceLimit", fixed(STACK_TRACE_LIMIT));

  const pace = pacer(send);
  const request = pace.ask;
  let logLines = 0;
  // Call id -> the call's state.
  const calls = new MapCtor();
  const handlers = new MapCtor();
  const listeners = new MapCtor();
  const timers = new MapCtor();
  let declared = null;

  // Sends `frame`, a prototype-free record; whether the host admitted it.
  const emitFrame = (frame) => send(stringify(frame)) === 0;

  // Params as JSON text from name and encoded value pairs; an undefined value is left out.
  function params() {
    let text = "{";
    let first = true;
    for (let i = 0; i < arguments.length; i += 2) {
      if (arguments[i + 1] === undefined) continue;
      text += (first ? "" : ",") + stringify(arguments[i]) + ":" + arguments[i + 1];
      first = false;
    }
    return text + "}";
  }

  // A plugin value as JSON text: what the language's JSON serialization produces, except that
  // these are refused (`invalid`/`params`): a number that is not finite, a `BigInt`, a cycle, a
  // string or key with a lone surrogate, a number, string or boolean in an object of its own (it
  // would be written as if it had none), a JSON text to be written as it stands (`JSON.rawJSON`)
  // and more than LEVELS levels; and so is a value of more than PARTS parts
  // (`budgetExceeded`/`messageSize`). A value may hold very many members, so `plain` looks at each
  // and `scan` at the text, and nothing here does.
  function encode(value) {
    let text;
    try {
      text = stringify(value, plain);
    } catch {
      throw local("invalid", "params");
    }
    if (text === undefined) return "null";
    const found = scan(text, LEVELS, PARTS);
    if (found === 1) throw local("invalid", "params");
    if (found === 2) throw local("budgetExceeded", "messageSize");
    return text;
  }

  const text = (value) => {
    if (typeof value !== "string" || lone(value)) throw local("invalid", "params");
    return stringify(value);
  };
  const number = (value) => {
    if (typeof value !== "number" || !isInteger(value)) throw local("invalid", "params");
    return stringify(value);
  };

  const log = (level) =>
    freeze((message) => {
      if (logLines >= TURN_LOG_LINES) return;
      logLines++;
      emitFrame(fields("type", "log", "level", level,
        "message", bounded(StringCtor(message), LOG_UNITS)));
    });

  const keyOf = (kind, name, version) => kind + ":" + name + ":" + version;
  const sourceOf = (provider, name, version) =>
    provider.publisher + "/" + provider.id + ":" + name + ":" + version;

  // Runs a plugin's handler; `finish(ok, value)` once, when it settles. A result whose
  // promise machinery throws (its `then`, its constructor's species) is a failure too.
  function runHandler(handler, args, finish) {
    let finished = false;
    const done = (ok, value) => {
      if (finished) return;
      finished = true;
      finish(ok, value);
    };
    try {
      const result = apply(handler, undefined, args);
      then(settled(result), (value) => done(true, value), (error) => done(false, error));
    } catch (error) {
      done(false, error);
    }
  }

  function answerCall(frame) {
    const id = frame.id;
    const service = frame.kind === "service";
    const key = keyOf(frame.kind, frame.name, frame.version);
    const handler = get(handlers, key);
    if (handler === undefined) {
      emitFrame(fields("type", "reply", "id", id, "error", fields("code", "unavailable")));
      return;
    }
    const state = fields("cancelled", false);
    put(calls, id, state);
    const call = pace.called();
    const info = create(null);
    defineProperty(info, "caller", fields("value", plainRef(frame.caller), "enumerable", true));
    defineProperty(info, "cancelled", fields("get", () => state.cancelled, "enumerable", true));
    freeze(info);
    // Written as the handler ends, though it may go out later: the plugin may change its value
    // meanwhile. An answer that waits keeps nothing of the frame, whose input may be large.
    runHandler(handler, [frame.input, info], (ok, value) => {
      remove(calls, id);
      let reply;
      try {
        if (!ok) throw value;
        const result = service ? encode(value === undefined ? null : value) : "null";
        reply = '{"type":"reply","id":' + id + ',"result":' + result + "}";
      } catch (error) {
        reply = failed(id, error);
      }
      pace.ended(call, () => {
        if (send(reply) !== 0) send(failed(id, local("budgetExceeded", "messageSize")));
      });
    });
  }

  // The answer to the call `id` whose handler threw `thrown`.
  function failed(id, thrown) {
    const error = fields("code", "failed");
    const message = describe(thrown);
    if (message !== "") error.message = bounded(message, FAILED_UNITS);
    return stringify(fields("type", "reply", "id", id, "error", error));
  }

  function answerEvent(frame) {
    let handler;
    let args;
    if (frame.source === "timer") {
      handler = get(timers, frame.name);
      args = [];
    } else {
      handler = get(listeners, sourceOf(frame.provider, frame.name, frame.version));
      args = [
        frame.payload,
        freeze(fields("provider", plainRef(frame.provider), "dropped", frame.dropped)),
      ];
    }
    if (handler !== undefined) runHandler(handler, args, () => {});
  }

  function declaresExposure(kind, name, version) {
    for (let i = 0; i < declared.exposes.length; i++) {
      const item = declared.exposes[i];
      if (item.kind === kind && item.name === name && item.version === version) return true;
    }
    return false;
  }

  function consumesEvent(provider, name, version) {
    for (let i = 0; i < declared.consumes.length; i++) {
      const item = declared.consumes[i];
      if (
        item.kind === "event" && item.name === name && item.version === version &&
        item.provider.publisher === provider.publisher && item.provider.id === provider.id
      ) {
        return true;
      }
    }
    return false;
  }

  const storageKey = (key) => {
    if (typeof key !== "string" || key === "" || lone(key)) throw local("invalid", "params");
    return stringify(key);
  };

  const storage = frozen(
    "get", (key) => request("storage.get", () => params("key", storageKey(key)), false),
    "set", (key, value) =>
      request("storage.set", () => params("key", storageKey(key), "value", encode(value)), true),
    "delete", (key) => request("storage.delete", () => params("key", storageKey(key)), true),
    "keys", () => request("storage.keys", () => "{}", false),
  );

  const logApi = frozen(
    "debug", log("debug"), "info", log("info"), "warn", log("warn"), "error", log("error"),
  );

  const timer = frozen(
    "set", (name, when) =>
      request("timer.set", () => {
        if (!onlyMembers(when, ["afterMs", "everyMs"])) throw local("invalid", "params");
        return params(
          "name", text(name),
          "afterMs", number(when.afterMs),
          "everyMs", when.everyMs === undefined ? undefined : number(when.everyMs),
        );
      }, true),
    "clear", (name) => request("timer.clear", () => params("name", text(name)), true),
    "on", (name, handler) => {
      if (typeof name !== "string" || typeof handler !== "function") {
        throw local("invalid", "params");
      }
      put(timers, name, handler);
    },
  );

  const endpoints = frozen(
    "call", (target, input, options) =>
      request("endpoints.call", () => {
        if (!onlyMembers(target, ["provider", "kind", "name", "version"])) {
          throw local("invalid", "params");
        }
        if (options !== undefined && !onlyMembers(options, ["timeoutMs"])) {
          throw local("invalid", "params");
        }
        const provider = target.provider;
        if (!onlyMembers(provider, ["publisher", "id"])) throw local("invalid", "params");
        return params(
          "provider", params("publisher", text(provider.publisher), "id", text(provider.id)),
          "kind", text(target.kind),
          "name", text(target.name),
          "version", number(target.version),
          "input", encode(input === undefined ? null : input),
          "timeoutMs",
          options === undefined || options.timeoutMs === undefined
            ? undefined
            : number(options.timeoutMs),
        );
      }, false),
    "emit", (endpoint, payload) =>
      request("endpoints.emit", () => {
        if (!onlyMembers(endpoint, ["name", "version"])) throw local("invalid", "params");
        return params(
          "name", text(endpoint.name), "version", number(endpoint.version),
          "payload", encode(payload),
        );
      }, true),
    "handle", (endpoint, handler) => {
      if (
        !onlyMembers(endpoint, ["kind", "name", "version"]) || typeof handler !== "function" ||
        (endpoint.kind !== "command" && endpoint.kind !== "service") ||
        !declaresExposure(endpoint.kind, endpoint.name, endpoint.version)
      ) {
        throw local("invalid", "params");
      }
      const key = keyOf(endpoint.kind, endpoint.name, endpoint.version);
      if (has(handlers, key)) throw local("invalid", "params");
      put(handlers, key, handler);
    },
    "on", (source, handler) => {
      if (
        !onlyMembers(source, ["provider", "name", "version"]) || typeof handler !== "function" ||
        !onlyMembers(source.provider, ["publisher", "id"]) ||
        !consumesEvent(source.provider, source.name, source.version)
      ) {
        throw local("invalid", "params");
      }
      const key = sourceOf(source.provider, source.name, source.version);
      if (has(listeners, key)) throw local("invalid", "params");
      put(listeners, key, handler);
    },
  );

  // The `geppio` global, frozen, from the `init` frame.
  function install(init) {
    declared = init;
    const instance = freeze(fields(
      "plugin", plainRef(init.plugin),
      "reason", init.reason,
      "locale", init.locale,
      "persistent", init.persistent,
      "budgets", freeze(init.budgets),
    ));
    const api = frozen(
      "instance", instance, "storage", storage, "log", logApi, "timer", timer,
      "endpoints", endpoints, "cancel", pace.cancel,
    );
    defineProperty(globalObject, "geppio", fields(
      "value", api, "writable", false, "enumerable", false, "configurable", false,
    ));
  }

  // One host frame, as JSON text. A frame it cannot read is a fault of the host: it throws,
  // and the engine ends the instance.
  function deliver(frameText) {
    logLines = 0;
    pace.begin();
    const frame = parse(frameText);
    switch (frame.type) {
      case "init":
        install(frame);
        return;
      case "reply":
        pace.answered(frame);
        return;
      case "call":
        answerCall(frame);
        return;
      case "event":
        answerEvent(frame);
        return;
      case "cancel": {
        const state = get(calls, frame.id);
        if (state !== undefined) state.cancelled = true;
        return;
      }
      default:
        throw new TypeErrorCtor("not a host frame");
    }
  }

  return freeze(fields(
    "deliver", deliver,
    "started", () => {
      emitFrame(fields("type", "started"));
    },
    "startFailed", (thrown) => {
      emitFrame(fields("type", "startFailed",
        "message", bounded(describe(thrown), START_FAILED_UNITS)));
    },
  ));
}
