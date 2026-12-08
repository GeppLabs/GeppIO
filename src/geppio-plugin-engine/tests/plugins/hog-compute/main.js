// The computation hog: every second, by its timer, it computes for ever.

geppio.timer.on("hog", () => {
  for (;;) {}
});
await geppio.timer.set("hog", { afterMs: 1000, everyMs: 1000 });
