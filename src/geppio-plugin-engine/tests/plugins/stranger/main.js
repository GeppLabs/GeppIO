// The stranger: it calls the provider's `whoami`, which it never declared it consumes, and the
// provider's `secret`, which it declares but the provider never exposed. It logs both answers.

async function ask(name) {
  const target = { provider: { publisher: "local", id: "acme.provider" }, kind: "service", name, version: 1 };
  try {
    await geppio.endpoints.call(target, null);
    geppio.log.info(`${name}: answered`);
  } catch (error) {
    geppio.log.info(`${name}: ${error.code} ${error.reason}`);
  }
}

await ask("whoami");
await ask("secret");
