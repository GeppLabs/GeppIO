// The asker: as it starts it logs the budgets and background mode its instance was given, then
// asks for what it may not have: an event it never exposed, a command it never declared it
// consumes, and a service it declared but was not granted. It logs every outcome.

const { budgets, persistent } = geppio.instance;
geppio.log.info(`memory ${budgets.memoryMiB} MiB, persistent ${persistent}`);

async function attempt(label, request) {
  try {
    await request();
    geppio.log.info(`${label}: done`);
  } catch (error) {
    geppio.log.info(`${label}: ${error.code} ${error.reason}`);
  }
}

const provider = { publisher: "local", id: "acme.provider" };
await attempt("emit news", () => geppio.endpoints.emit({ name: "news", version: 1 }, "hello"));
await attempt("note", () =>
  geppio.endpoints.call({ provider, kind: "command", name: "note", version: 1 }, "hello"));
await attempt("whoami", () =>
  geppio.endpoints.call({ provider, kind: "service", name: "whoami", version: 1 }, null));
