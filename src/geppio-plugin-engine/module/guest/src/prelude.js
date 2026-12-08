// The prelude: the `geppio` global and the frames it speaks with the host (the plugin API's
// design, sections 6 and 8). It is part of the engine module, compiled by the engine's
// compile-only instance and run in each plugin's context before the plugin's code. The host
// never relies on it: every frame it sends is read strictly by the host, so what plugin code
// does to it can only harm that plugin.
//
// Everything it uses is captured before plugin code runs and called through the captured
// `Reflect.apply`; the objects it reads or writes itself have no prototype; its state lives
// in the closure `setup` makes, which only the engine calls, once.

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
const charCodeAt = String.prototype.charCodeAt;
const sliceString = String.prototype.slice;
const numberValueOf = Number.prototype.valueOf;
const stringValueOf = String.prototype.valueOf;
const booleanValueOf = Boolean.prototype.valueOf;
const isFiniteNumber = Number.isFinite;
const isInteger = Number.isInteger;
const globalObject = globalThis;

// The most log lines one delivery sends; later ones are dropped here (the host drops them too).
const TURN_LOG_LINES = 100;
const LOG_UNITS = 2000;
const START_FAILED_UNITS = 2000;
const FAILED_UNITS = 1000;
// The frames of an error's stack text, fixed.
const STACK_TRACE_LIMIT = 10;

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

// Whether `value` is an object whose brand `valueOf` accepts (a boxed primitive).
function branded(value, valueOf) {
  try {
    apply(valueOf, value, []);
    return true;
  } catch {
    return false;
  }
}

// Whether `value` is a boxed number, string or boolean: the language's JSON serialization
// would write its primitive without asking the replacer.
function boxed(value) {
  return (
    value !== null && typeof value === "object" &&
    (branded(value, numberValueOf) || branded(value, stringValueOf) ||
      branded(value, booleanValueOf))
  );
}

// A data property no code can change.
const fixed = (value) =>
  fields("value", value, "writable", false, "enumerable", false, "configurable", false);

// Whether `text` holds a lone surrogate.
function lone(text) {
  const length = text.length;
  for (let i = 0; i < length; i++) {
    const unit = apply(charCodeAt, text, [i]);
    if (unit >= 0xd800 && unit <= 0xdbff) {
      const next = i + 1 < length ? apply(charCodeAt, text, [i + 1]) : 0;
      if (next < 0xdc00 || next > 0xdfff) return true;
      i++;
    } else if (unit >= 0xdc00 && unit <= 0xdfff) {
      return true;
    }
  }
  return false;
}

// `text` well formed (each lone surrogate replaced) and at most `units` UTF-16 units, never
// cutting a pair.
function bounded(text, units) {
  let out = "";
  const length = text.length;
  for (let i = 0; i < length; i++) {
    const unit = apply(charCodeAt, text, [i]);
    let piece;
    if (unit >= 0xd800 && unit <= 0xdbff) {
      const next = i + 1 < length ? apply(charCodeAt, text, [i + 1]) : 0;
      if (next >= 0xdc00 && next <= 0xdfff) {
        piece = apply(sliceString, text, [i, i + 2]);
        i++;
      } else {
        piece = "�";
      }
    } else if (unit >= 0xdc00 && unit <= 0xdfff) {
      piece = "�";
    } else {
      piece = apply(sliceString, text, [i, i + 1]);
    }
    if (out.length + piece.length > units) break;
    out += piece;
  }
  return out;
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

// A plugin value as JSON text: what the language's JSON serialization produces, except that
// a number that is not finite, a `BigInt`, a cycle, a string or key with a lone surrogate and
// a boxed primitive are refused (`invalid`/`params`).
function encode(value) {
  let refused = false;
  let text;
  try {
    text = stringify(value, function (key, member) {
      if (lone(key)) refused = true;
      if (typeof member === "number" && !isFiniteNumber(member)) refused = true;
      if (typeof member === "string" && lone(member)) refused = true;
      if (boxed(member)) refused = true;
      return member;
    });
  } catch {
    refused = true;
  }
  if (refused) throw local("invalid", "params");
  return text === undefined ? "null" : text;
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

export function setup(send) {
  if (used) throw new TypeErrorCtor("the prelude is set up once");
  used = true;

  // No code may hook the stack traces of errors: a hook would see the functions on the
  // stack, the prelude's among them.
  defineProperty(ErrorCtor, "prepareStackTrace", fixed(undefined));
  defineProperty(ErrorCtor, "stackTraceLimit", fixed(STACK_TRACE_LIMIT));

  let nextRequest = 0;
  let logLines = 0;
  // Request id -> what waits for its reply.
  const pending = new MapCtor();
  // Promise -> request id, for `geppio.cancel`.
  const byPromise = new MapCtor();
  // Call id -> the call's state.
  const calls = new MapCtor();
  const handlers = new MapCtor();
  const listeners = new MapCtor();
  const timers = new MapCtor();
  let declared = null;

  // Sends `frame`, a prototype-free record; whether the host admitted it.
  const emitFrame = (frame) => send(stringify(frame)) === 0;

  // A request: its promise. `voided`: the method answers nothing worth keeping.
  function request(method, build, voided) {
    let resolve, reject;
    const promise = new PromiseCtor((yes, no) => {
      resolve = yes;
      reject = no;
    });
    try {
      const params = build();
      const id = nextRequest + 1;
      const text =
        '{"type":"request","id":' + id + ',"method":' + stringify(method) + ',"params":' +
        params + "}";
      if (send(text) !== 0) {
        reject(local("budgetExceeded", "messageSize"));
        return promise;
      }
      nextRequest = id;
      put(pending, id, fields("resolve", resolve, "reject", reject, "promise", promise,
        "voided", voided));
      put(byPromise, promise, id);
    } catch (error) {
      reject(error);
    }
    return promise;
  }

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
    const key = keyOf(frame.kind, frame.name, frame.version);
    const handler = get(handlers, key);
    if (handler === undefined) {
      emitFrame(fields("type", "reply", "id", frame.id, "error", fields("code", "unavailable")));
      return;
    }
    const state = fields("cancelled", false);
    put(calls, frame.id, state);
    const info = create(null);
    defineProperty(info, "caller", fields("value", plainRef(frame.caller), "enumerable", true));
    defineProperty(info, "cancelled", fields("get", () => state.cancelled, "enumerable", true));
    freeze(info);
    runHandler(handler, [frame.input, info], (ok, value) => {
      remove(calls, frame.id);
      let failure = value;
      if (ok) {
        let result = "null";
        let encoded = true;
        if (frame.kind === "service") {
          try {
            result = encode(value === undefined ? null : value);
          } catch (error) {
            encoded = false;
            failure = error;
          }
        }
        if (encoded) {
          if (send('{"type":"reply","id":' + frame.id + ',"result":' + result + "}") === 0) return;
          failure = local("budgetExceeded", "messageSize");
        }
      }
      const error = fields("code", "failed");
      const message = describe(failure);
      if (message !== "") error.message = bounded(message, FAILED_UNITS);
      emitFrame(fields("type", "reply", "id", frame.id, "error", error));
    });
  }

  function answerReply(frame) {
    const waiting = get(pending, frame.id);
    if (waiting === undefined) return;
    remove(pending, frame.id);
    remove(byPromise, waiting.promise);
    if (hasOwn(frame, "error")) {
      waiting.reject(geppioError(frame.error));
    } else {
      waiting.resolve(waiting.voided ? undefined : frame.result);
    }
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

  function cancel(promise) {
    const id = get(byPromise, promise);
    if (id === undefined) return false;
    const waiting = get(pending, id);
    remove(byPromise, promise);
    remove(pending, id);
    emitFrame(fields("type", "cancel", "id", id));
    waiting.reject(local("cancelled"));
    return true;
  }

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
      "endpoints", endpoints, "cancel", cancel,
    );
    defineProperty(globalObject, "geppio", fields(
      "value", api, "writable", false, "enumerable", false, "configurable", false,
    ));
  }

  // One host frame, as JSON text. A frame it cannot read is a fault of the host: it throws,
  // and the engine ends the instance.
  function deliver(frameText) {
    logLines = 0;
    const frame = parse(frameText);
    switch (frame.type) {
      case "init":
        install(frame);
        return;
      case "reply":
        answerReply(frame);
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
