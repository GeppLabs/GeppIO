// The audience: it takes every `noise` event of the hostile plugin, and counts them.

let heard = 0;
geppio.endpoints.on(
  { provider: { publisher: "local", id: "acme.hostile" }, name: "noise", version: 1 },
  () => {
    heard += 1;
  },
);
