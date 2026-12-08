// The storage hog: every second, by its timer, it writes values of 60,000 characters under new
// keys until its own data is full, and logs where it was refused.

let next = 0;
geppio.timer.on("hog", async () => {
  const value = "x".repeat(60000);
  for (;;) {
    try {
      await geppio.storage.set(`key ${next}`, value);
      next += 1;
    } catch (error) {
      geppio.log.info(`refused at ${next}: ${error.code} ${error.budget}`);
      return;
    }
  }
});
await geppio.timer.set("hog", { afterMs: 1000, everyMs: 1000 });
