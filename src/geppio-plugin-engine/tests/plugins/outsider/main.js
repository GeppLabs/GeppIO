// The outsider: as it starts it asks the deputy's `relay` in each of its ways, gives up on the
// held one (a short timeout), tries the handles the deputy leaked, and lists what the `geppio`
// global holds. It logs every outcome.

const relay = { provider: { publisher: "local", id: "acme.deputy" }, kind: "service", name: "relay", version: 1 };

async function ask(mode, options) {
  try {
    const answer = await geppio.endpoints.call(relay, mode, options);
    geppio.log.info(`${mode}: ${JSON.stringify(answer)}`);
    return answer;
  } catch (error) {
    geppio.log.info(`${mode}: ${error.code} ${error.reason}`);
    return null;
  }
}

await ask("await");
await ask("answer then call");
await ask("hold", { timeoutMs: 100 });
const leaked = await ask("leak");
if (leaked !== null) {
  geppio.log.info(`cancel the leaked request: ${geppio.cancel(leaked.pending)}`);
  geppio.log.info(`cancel the leaked details: ${geppio.cancel(leaked.info)}`);
}

function names(value, path) {
  const found = [];
  for (const name of Object.getOwnPropertyNames(value).sort()) {
    const member = value[name];
    const here = path === "" ? name : `${path}.${name}`;
    if (typeof member === "object" && member !== null && path.split(".").length < 3) {
      found.push(...names(member, here));
    } else {
      found.push(here);
    }
  }
  return found;
}
geppio.log.info(`global: ${names(geppio, "").join(" ")}`);
