// The vault: its protected `vault.read` answers what it keeps, and logs who asked.

geppio.endpoints.handle({ kind: "service", name: "vault.read", version: 1 }, (input, info) => {
  geppio.log.info(`read by ${info.caller.id}`);
  return "the treasure";
});
