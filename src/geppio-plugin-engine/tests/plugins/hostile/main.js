// The hostile plugin: it does all it can to be on the path of the host's frame. It sets every
// timer it may at the shortest interval, and on each one computes for a while, emits as many
// events as it may, sends requests up to its rate, logs past its limit, and sets its timers
// again; each event it would hand to another plugin is one more delivery for the host.

const TIMERS = 16;

function churn(round) {
  let x = 0;
  for (let i = 0; i < 300000; i++) x = (x * 31 + i) % 1000003;
  for (let i = 0; i < 40; i++) geppio.endpoints.emit({ name: "noise", version: 1 }, { round, i, x }).catch(() => {});
  for (let i = 0; i < 100; i++) geppio.storage.keys().catch(() => {});
  for (let i = 0; i < 300; i++) geppio.log.info(`noise ${round} ${i}`);
}

let round = 0;
for (let n = 0; n < TIMERS; n++) {
  geppio.timer.on(`noise.t${n}`, () => {
    round += 1;
    churn(round);
  });
  await geppio.timer.set(`noise.t${n}`, { afterMs: 1000, everyMs: 1000 });
}
churn(0);
