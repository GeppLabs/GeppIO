// The grower, in each of its versions: as it starts it asks the provider's `whoami` and leaves
// it a `note`, and logs both outcomes.

const provider = { publisher: "local", id: "acme.provider" };

async function attempt(label, request) {
  try {
    await request();
    geppio.log.info(`${label}: done`);
  } catch (error) {
    geppio.log.info(`${label}: ${error.code} ${error.reason}`);
  }
}

await attempt("whoami", () =>
  geppio.endpoints.call({ provider, kind: "service", name: "whoami", version: 1 }, null));
await attempt("note", () =>
  geppio.endpoints.call({ provider, kind: "command", name: "note", version: 1 }, "hello"));
