// The messages hog: every second, by its timer, it sends 200 requests and 10,000 log lines in
// one delivery, and logs how many requests were answered.

geppio.timer.on("hog", async () => {
  for (let i = 0; i < 10000; i++) geppio.log.info(`line ${i}`);
  const asked = [];
  for (let i = 0; i < 200; i++) asked.push(geppio.storage.keys());
  const settled = await Promise.allSettled(asked);
  geppio.log.info(`answered: ${settled.filter((one) => one.status === "fulfilled").length}`);
});
await geppio.timer.set("hog", { afterMs: 1000, everyMs: 1000 });
