// The background ticker: it starts with the host, counts its starts and its ticks in its own
// data, and ticks every second by its timer. Each tick logs the time of day it saw before and
// how far that moved while it awaited its data (in one pump, never).

const starts = ((await geppio.storage.get("starts")) ?? 0) + 1;
await geppio.storage.set("starts", starts);
geppio.log.info(`start ${starts} ${geppio.instance.reason}`);

geppio.timer.on("tick", async () => {
  const before = Date.now();
  const ticks = ((await geppio.storage.get("ticks")) ?? 0) + 1;
  await geppio.storage.set("ticks", ticks);
  geppio.log.info(`tick ${ticks} at ${before} moved ${Date.now() - before}`);
});
await geppio.timer.set("tick", { afterMs: 1000, everyMs: 1000 });
