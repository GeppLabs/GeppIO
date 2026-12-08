// The trivial test plugin: it starts with the host, counts its starts in its own data, logs
// the count it read back, and counts again each time its timer fires.

const count = (await geppio.storage.get("count")) ?? 0;
await geppio.storage.set("count", count + 1);
geppio.log.info("started with count " + (await geppio.storage.get("count")));

geppio.timer.on("tick", async () => {
  const next = (await geppio.storage.get("count")) + 1;
  await geppio.storage.set("count", next);
  geppio.log.info("tick " + next);
});
await geppio.timer.set("tick", { afterMs: 1000, everyMs: 1000 });
