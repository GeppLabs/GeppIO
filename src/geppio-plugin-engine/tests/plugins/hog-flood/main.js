// The flood hog: every second, by its timer, it asks for more in one delivery than a turn may
// hold, and logs how many of its requests settled.

geppio.timer.on("hog", async () => {
  const asked = [];
  for (let i = 0; i < 1100; i++) asked.push(geppio.storage.keys());
  geppio.log.info(`settled: ${(await Promise.allSettled(asked)).length}`);
});
await geppio.timer.set("hog", { afterMs: 1000, everyMs: 1000 });
