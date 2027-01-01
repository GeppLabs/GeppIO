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
const isError = Error.isError;
const TypeErrorCtor = TypeError;
const StringCtor = String;
const sliceString = String.prototype.slice;
const charCodeAt = String.prototype.charCodeAt;
const isWellFormed = String.prototype.isWellFormed;
const toWellFormed = String.prototype.toWellFormed;
const isInteger = Number.isInteger;
const globalObject = globalThis;

// The level of the API without `ui` and `projects`, as `init` has it.
const FIRST_LEVEL = "1.0";

// The most log lines one delivery sends; later ones are dropped here (the host drops them too).
const TURN_LOG_LINES = 100;
const LOG_UNITS = 2000;
const START_FAILED_UNITS = 2000;
const FAILED_UNITS = 1000;
const NAME_UNITS = 64;
// The frames of an error's stack text, fixed.
const STACK_TRACE_LIMIT = 10;

// What the module's `write` gives in place of a text: the host could not read the value, or would
// refuse it as too large.
const NO_VALUE = 1;
const TOO_LARGE = 2;

// The pace of the requests (`pacer`): so many await their answer at once, calls to other plugins
// apart, since they may take as long as their deadline; the others wait here. A host answers what
// is no call at once, so few are enough to keep it busy, and the answers that stand before that of
// one asked later are few too.
const ASKED = 16;
const CALLED = 32;
// While fewer numbers than this are open, each delivery whose requests wait has one of its own.
// Then a thing that has one goes on with it. With 64 open a host lets nothing more begin
// (`HELD_BUSY`), and each of the 48 above may bring another as its answer comes: that is less than
// what may be open (`HELD_OPEN`).
const OWN_NUMBER = 16;
// The UTF-16 units of the requests one delivery sends before the others wait: 3 MiB at most, and
// a frame more. With an answer to each of 64 calls and the log lines, that stays within what the
// host takes of one delivery (`MAX_TURN_FRAMES`, `TURN_BYTES`).
const TURN_UNITS = 1048576;
// How many requests one delivery tells the host to drop. The answer to one more still comes, for
// nobody.
const TURN_CANCELS = 64;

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

// The name of a thrown error, for a line that the plugin does not write itself: `Error` where it
// has none that is a plain word, and for what is no error, whose `name` may be what a person wrote.
// The plugin chooses it, and reading it may run the plugin's code, so it is read once, and what
// that throws is dropped.
function nameOf(thrown) {
  if (!isError(thrown)) return "Error";
  let name;
  try {
    name = thrown.name;
  } catch {
    return "Error";
  }
  if (typeof name !== "string" || name === "") return "Error";
  const word = apply(sliceString, name, [0, NAME_UNITS]);
  for (let i = 0; i < word.length; i++) {
    if (!inWord(apply(charCodeAt, word, [i]))) return "Error";
  }
  return word;
}

// Whether the UTF-16 unit is a letter of a to z, a digit, `_` or `$`.
const inWord = (unit) =>
  (unit >= 97 && unit <= 122) || (unit >= 65 && unit <= 90) || (unit >= 48 && unit <= 57) ||
  unit === 95 || unit === 36;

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

// What the plugin is told of something that happened in a surface.
const HAPPENED = freeze(["event", "surface", "list", "row", "key", "value", "shown", "dropped"]);

function happened(frame) {
  const made = create(null);
  for (let i = 0; i < HAPPENED.length; i++) {
    const member = HAPPENED[i];
    if (hasOwn(frame, member)) made[member] = frame[member];
  }
  return freeze(made);
}

const plainRef = (ref) => freeze(fields("publisher", ref.publisher, "id", ref.id));

// A frozen record of name and value pairs, each function in it frozen too; one that is undefined is
// left out.
function frozen() {
  const made = create(null);
  for (let i = 0; i < arguments.length; i += 2) {
    const value = arguments[i + 1];
    if (value === undefined) continue;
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

// The requests of plugin code, sent at a pace: however much it asks for at once, few await their
// answer and one delivery sends no more than the host takes of it. The others wait here, and go out
// as answers come, in any delivery. None is refused for coming too soon.
//
// Each request belongs to a thing: the start, or the call, the event or the timer's event whose
// delivery it was made in; an answer goes on with the thing its request was made for. What waits of
// each thing stands in a line of its own, and the lines take turns, so what the plugin asks for one
// caller, however much, holds nobody else's up for longer than one request of each line; but for
// calls, of which the next waits, with all behind it in its line, until one of CALLED is answered.
//
// The host decides what a request may do by the delivery it was made in: who called, whose event it
// is. It knows that of one that comes at once. Of one that has to wait it is told: the delivery
// that makes it says `held` with a number, the request names that number as it goes out, and
// `freed` says that none of that number is left. So the answer to a call waits for nothing, and
// what is sent later for its caller still carries it.
//
// Something is always awaited while anything waits, so another delivery always comes.
function pacer(send) {
  let nextRequest = 0;
  // How many await their answer: calls to other plugins, and other requests.
  let calls = 0;
  let asks = 0;
  // What this delivery sent: the units of its requests, and its cancels.
  let units = 0;
  let cancels = 0;
  // The thing this delivery is about, once there is a request of it: the requests that wait of it,
  // and the last number of its deliveries, while it is open.
  let current = null;
  // The things that have requests waiting, in the order of their turns.
  const lines = fields("first", null, "last", null);
  // The last number, how many are open, and that of this delivery: its id, and how many wait of it.
  let lastNumber = 0;
  let open = 0;
  let number = null;
  // Request id -> the request, until its answer comes or the host was told to drop it.
  const sent = new MapCtor();
  // Promise -> the request, until it settles.
  const byPromise = new MapCtor();

  // A delivery begins, about a thing of its own unless it is an answer.
  function begin() {
    const before = number;
    number = null;
    if (before !== null && before.waits === 0) free(before);
    units = 0;
    cancels = 0;
    current = null;
  }

  function free(one) {
    open--;
    if (one.thing.number === one) one.thing.number = null;
    send('{"type":"freed","id":' + one.id + "}");
  }

  function settle(request, settler, value) {
    remove(byPromise, request.promise);
    settler(value);
  }

  // `request` no longer awaits its answer.
  function forget(request) {
    remove(sent, request.id);
    if (request.call) calls--;
    else asks--;
  }

  // `request` waits, and this delivery is over before it goes out: it takes the number of this
  // delivery, which the host is told of once.
  function hold(request) {
    if (number === null) {
      number = open < OWN_NUMBER ? null : current.number;
      if (number === null) {
        open++;
        number = fields("id", ++lastNumber, "waits", 0, "thing", current);
        current.number = number;
      }
      send('{"type":"held","id":' + number.id + "}");
    }
    request.number = number;
    number.waits++;
  }

  // `request` leaves its line: it goes out or was given up.
  function left(request) {
    const thing = request.thing;
    leave(thing, request);
    if (thing.first === null) leave(lines, thing);
  }

  // None of its number is left, unless this delivery still makes some.
  function gone(request) {
    const of = request.number;
    if (of !== null && --of.waits === 0 && of !== number) free(of);
  }

  // Whether `request` may go out now. The first one may whatever it is.
  function mayGo(request) {
    const some = calls + asks > 0;
    return (request.call ? calls < CALLED : asks < ASKED) && !(some && units >= TURN_UNITS);
  }

  function go(request) {
    const made = request.number === null ? "" : ',"held":' + request.number.id;
    const text = '{"type":"request","id":' + (nextRequest + 1) + made + request.text;
    request.text = "";
    if (send(text) === 0) {
      request.id = ++nextRequest;
      put(sent, request.id, request);
      if (request.call) calls++;
      else asks++;
      units += text.length;
    } else {
      settle(request, request.reject, local("budgetExceeded", "messageSize"));
    }
    gone(request);
  }

  // Sends what waits, one of each line by turns, as far as the pace lets it.
  function release() {
    if (calls >= CALLED && asks >= ASKED) return;
    let thing = lines.first;
    while (thing !== null) {
      let next = thing.after;
      const request = thing.first;
      if (mayGo(request)) {
        left(request);
        go(request);
        if (thing.first !== null) {
          leave(lines, thing);
          join(lines, thing);
          if (next === null) next = thing;
        }
      }
      thing = next;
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
      if (current === null) {
        current = fields("first", null, "last", null, "number", null,
          "before", null, "after", null);
      }
      const request = fields("id", 0, "text", text, "call", method === "endpoints.call",
        "thing", current, "number", null, "before", null, "after", null,
        "promise", promise, "resolve", resolve, "reject", reject, "voided", voided);
      put(byPromise, promise, request);
      if (lines.first === null && mayGo(request)) {
        go(request);
      } else {
        if (current.first === null) join(lines, current);
        join(current, request);
        release();
        if (has(byPromise, promise) && request.id === 0) hold(request);
      }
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
    release();
  }

  // `geppio.cancel`: the promise rejects now. A request that waits here just leaves. For one that
  // went out the host is told, and its answer never comes; except when this delivery sent as much
  // as it may: then the answer still comes, for nobody, and lets go what waits.
  function cancel(promise) {
    const request = get(byPromise, promise);
    if (request === undefined) return false;
    if (request.id === 0) {
      left(request);
      gone(request);
    } else if (units < TURN_UNITS && cancels < TURN_CANCELS) {
      forget(request);
      cancels++;
      send(stringify(fields("type", "cancel", "id", request.id)));
    }
    settle(request, request.reject, local("cancelled"));
    release();
    return true;
  }

  return fields("begin", begin, "ask", ask, "answered", answered, "cancel", cancel);
}

// The module's own code gives `send(text)`, which hands the host one frame (0: admitted), and
// `write(value, another, answer, tree)`, the JSON text of a value, `undefined` where there is none,
// or `NO_VALUE` or `TOO_LARGE`; `another`: the value goes to another plugin, so it may weigh less;
// `answer`: it answers a call, and counts for how much of answers one turn writes before the jobs
// left wait for the next; `tree`: it is one for a surface, which may have more levels. Neither
// throws.
export function setup(send, write) {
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
  // The name of a surface -> what hears of it.
  const surfaces = new MapCtor();
  // What hears that the projects the plugin sees changed.
  let projectsHeard;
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
  // and too many levels; and so is a value of too many parts, or too heavy for `another` plugin
  // (`budgetExceeded`/`messageSize`).
  const encode = (value, another) => encoded(write(value, another, false, false));

  // The tree of a surface: the same, with as many levels as a request has room for. A tree within
  // the limits of one has fewer.
  const encodeTree = (value) => encoded(write(value, false, false, true));

  function encoded(text) {
    if (text === NO_VALUE) throw local("invalid", "params");
    if (text === TOO_LARGE) throw local("budgetExceeded", "messageSize");
    return text === undefined ? "null" : text;
  }

  const text = (value) => {
    if (typeof value !== "string" || lone(value)) throw local("invalid", "params");
    return stringify(value);
  };
  const textIfAny = (value) => (value === undefined ? undefined : text(value));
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
  const logError = log("error");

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
    const info = create(null);
    defineProperty(info, "caller", fields("value", plainRef(frame.caller), "enumerable", true));
    defineProperty(info, "cancelled", fields("get", () => state.cancelled, "enumerable", true));
    freeze(info);
    // It goes out as the handler ends, whatever the plugin still asks for.
    runHandler(handler, [frame.input, info], (ok, value) => {
      remove(calls, id);
      const reply = ok ? given(id, service ? value : null) : failed(id, value);
      if (send(reply) !== 0) send(tooLarge(id));
    });
  }

  // The answer to the call `id` whose handler gave `value`.
  function given(id, value) {
    const text = write(value, true, true, false);
    if (text === NO_VALUE) return failed(id, local("invalid", "params"));
    if (text === TOO_LARGE) return tooLarge(id);
    return '{"type":"reply","id":' + id + ',"result":' + (text === undefined ? "null" : text) + "}";
  }

  // The answer in place of one the host would refuse as too large: its caller is told so.
  const tooLarge = (id) => '{"type":"reply","id":' + id + ',"error":{"code":"tooLarge"}}';

  // The answer to the call `id` whose handler threw `thrown`.
  function failed(id, thrown) {
    const error = fields("code", "failed");
    const message = describe(thrown);
    if (message !== "") error.message = bounded(message, FAILED_UNITS);
    return stringify(fields("type", "reply", "id", id, "error", error));
  }

  // An event's handler, if there is one, runs with `args`; what it gives is nobody's, and what it
  // throws goes to `failed`, if there is that.
  const heard = (handler, args, failed) => {
    if (handler === undefined) return;
    runHandler(handler, args, (ok, value) => {
      if (!ok && failed !== undefined) failed(value);
    });
  };

  // What an event does, by its source: the one place that knows the sources.
  const events = fields(
    "timer", (frame) => heard(get(timers, frame.name), []),
    "endpoint", (frame) =>
      heard(get(listeners, sourceOf(frame.provider, frame.name, frame.version)), [
        frame.payload,
        freeze(fields("provider", plainRef(frame.provider), "dropped", frame.dropped)),
      ]),
    // The line says where a handler failed and the name of the error, never the error's message:
    // that may quote what the person wrote there, which goes into no log by itself.
    "ui", (frame) =>
      heard(get(surfaces, frame.surface), [happened(frame)], (thrown) =>
        logError("The handler of " + frame.event + " in " + frame.surface + " failed: " +
          nameOf(thrown))),
    "projects", () => heard(projectsHeard, []),
  );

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
      request("storage.set",
        () => params("key", storageKey(key), "value", encode(value, false)), true),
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
          "input", encode(input, true),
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
          "payload", encode(payload, true),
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

  // What the plugin draws and sets, and what it hears of its surfaces: from level 1.1 on.
  const ui = frozen(
    "render", (surface, tree) =>
      request("ui.render",
        () => params("surface", text(surface), "tree", encodeTree(tree)), true),
    "values", (source, values) =>
      request("ui.values",
        () => params("source", text(source), "values", encode(values, false)), true),
    "append", (source, field, at, piece) =>
      request("ui.append",
        () => params("source", text(source), "field", text(field), "at", number(at),
          "text", text(piece)), true),
    // An event may be given as the target: only what names a node is sent.
    "focus", (surface, target) =>
      request("ui.focus", () => {
        if (target === null || typeof target !== "object") throw local("invalid", "params");
        return params(
          "surface", text(surface), "list", textIfAny(target.list), "row", textIfAny(target.row),
          "key", textIfAny(target.key),
        );
      }, true),
    "show", (surface) => request("ui.show", () => params("surface", text(surface)), true),
    "on", (surface, handler) => {
      if (typeof surface !== "string" || typeof handler !== "function") {
        throw local("invalid", "params");
      }
      put(surfaces, surface, handler);
    },
  );

  // The projects that the person shares with the plugin: from level 1.1 on.
  const projects = frozen(
    "list", () => request("projects.list", () => "{}", false),
    "get", (project) => request("projects.get", () => params("project", text(project)), false),
    "on", (event, handler) => {
      if (event !== "changed" || typeof handler !== "function") throw local("invalid", "params");
      projectsHeard = handler;
    },
  );

  // The `geppio` global, frozen, from the `init` frame.
  function install(init) {
    declared = init;
    const first = init.api === FIRST_LEVEL;
    const instance = freeze(fields(
      "plugin", plainRef(init.plugin),
      "reason", init.reason,
      "locale", init.locale,
      "persistent", init.persistent,
      "budgets", freeze(init.budgets),
    ));
    const api = frozen(
      "instance", instance, "storage", storage, "log", logApi, "timer", timer,
      "endpoints", endpoints, "ui", first ? undefined : ui,
      "projects", first ? undefined : projects, "cancel", pace.cancel,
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
        if (events[frame.source] === undefined) break;
        events[frame.source](frame);
        return;
      case "cancel": {
        const state = get(calls, frame.id);
        if (state !== undefined) state.cancelled = true;
        return;
      }
    }
    throw new TypeErrorCtor("not a host frame");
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
