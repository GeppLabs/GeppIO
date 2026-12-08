// The messages hog: every second, by its timer, it sends 200 requests and 10,000 log lines in
// one delivery, and logs how many requests were refused for their rate.

geppio.timer.on("hog", async () => {
  for (let i = 0; i < 10000; i++) geppio.log.info(`line ${i}`);
  const outcomes = [];
  for (let i = 0; i < 200; i++) {
    outcomes.push(geppio.storage.keys().then(() => "ok", (error) => `${error.code} ${error.budget}`));
  }
  const refused = (await Promise.all(outcomes)).filter((o) => o === "budgetExceeded rate").length;
  geppio.log.info(`refused for their rate: ${refused}`);
});
await geppio.timer.set("hog", { afterMs: 1000, everyMs: 1000 });
