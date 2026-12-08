// The flood hog: every second, by its timer, it sends more requests in one delivery than a
// turn may hold.

geppio.timer.on("hog", () => {
  for (let i = 0; i < 1100; i++) geppio.storage.keys().catch(() => {});
});
await geppio.timer.set("hog", { afterMs: 1000, everyMs: 1000 });
