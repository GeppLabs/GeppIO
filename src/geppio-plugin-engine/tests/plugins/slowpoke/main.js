// The slowpoke: its `slow` answers a second later, from its timer, and logs whether its caller
// was still waiting by then.

let pending = [];
geppio.timer.on("late", () => {
  for (const [resolve, info] of pending) {
    geppio.log.info(`answering late, cancelled: ${info.cancelled}`);
    resolve("late");
  }
  pending = [];
});

geppio.endpoints.handle({ kind: "service", name: "slow", version: 1 }, (input, info) => {
  geppio.log.info(`asked by ${info.caller.id}`);
  geppio.timer.set("late", { afterMs: 1000 });
  return new Promise((resolve) => pending.push([resolve, info]));
});
