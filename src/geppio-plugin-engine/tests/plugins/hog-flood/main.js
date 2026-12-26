// The flood hog: every second, by its timer, it asks for more in one delivery than a turn may
// hold, and logs how many of its requests were answered.

geppio.timer.on("hog", async () => {
  const asked = [];
  for (let i = 0; i < 1100; i++) asked.push(geppio.storage.keys());
  const settled = await Promise.allSettled(asked);
  geppio.log.info(`answered: ${settled.filter((one) => one.status === "fulfilled").length}`);
});
await geppio.timer.set("hog", { afterMs: 1000, everyMs: 1000 });
