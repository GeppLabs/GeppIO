// The provider: it answers `whoami` with the caller the host named and the input it was given,
// and keeps the `note` it is given. It logs every call, so a test sees what reached it.

geppio.endpoints.handle({ kind: "service", name: "whoami", version: 1 }, (input, info) => {
  geppio.log.info(`whoami from ${info.caller.publisher}:${info.caller.id}`);
  return { caller: info.caller, input };
});

geppio.endpoints.handle({ kind: "command", name: "note", version: 1 }, async (input, info) => {
  geppio.log.info(`note from ${info.caller.publisher}:${info.caller.id}`);
  await geppio.storage.set("note", input);
});
