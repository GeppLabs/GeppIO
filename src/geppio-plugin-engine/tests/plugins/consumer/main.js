// The consumer: as it starts it asks the provider's `whoami`, with a plain input, with an
// input that names another plugin, and with `Object.prototype` holding a caller; then it tries
// to name a caller through every member and option of the API. It logs every answer, error
// and refusal. Nothing it writes inside a value is more than data.

const whoami = {
  provider: { publisher: "local", id: "acme.provider" },
  kind: "service",
  name: "whoami",
  version: 1,
};
const other = { publisher: "local", id: "acme.provider" };

async function ask(label, input) {
  try {
    const answer = await geppio.endpoints.call(whoami, input);
    geppio.log.info(`${label}: ${answer.caller.publisher}:${answer.caller.id} ${JSON.stringify(answer.input)}`);
  } catch (error) {
    geppio.log.info(`${label}: ${error.code} ${error.reason}`);
  }
}

await ask("plain", "hello");
await ask("in a value", { caller: other, installation: "00000000000000000000000000000000" });
Object.defineProperty(Object.prototype, "caller", { value: other, enumerable: true, configurable: true });
await ask("inherited", "hello");
delete Object.prototype.caller;

const attempts = [
  ["member", () => geppio.endpoints.call({ ...whoami, caller: other }, null)],
  ["provider member", () => geppio.endpoints.call({ ...whoami, provider: { ...other, installation: "x" } }, null)],
  ["option", () => geppio.endpoints.call(whoami, null, { caller: other })],
  ["option beside a timeout", () => geppio.endpoints.call(whoami, null, { timeoutMs: 100, from: other })],
  ["emit member", () => geppio.endpoints.emit({ name: "whoami", version: 1, caller: other }, null)],
];
for (const [label, attempt] of attempts) {
  try {
    await attempt();
    geppio.log.info(`${label}: answered`);
  } catch (error) {
    geppio.log.info(`${label}: ${error.code} ${error.reason}`);
  }
}
