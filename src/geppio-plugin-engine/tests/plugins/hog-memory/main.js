// The memory hog: every second, by its timer, it keeps everything it allocates, and tries to
// carry on when it runs out.

geppio.timer.on("hog", () => {
  const kept = [];
  try {
    for (;;) kept.push(new Array(100000).fill(kept.length));
  } catch (error) {
    geppio.log.info(`carried on after ${kept.length}`);
  }
});
await geppio.timer.set("hog", { afterMs: 1000, everyMs: 1000 });
