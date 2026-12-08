// The waiter: as it starts it asks the slowpoke and logs the outcome.

const slow = { provider: { publisher: "local", id: "acme.slowpoke" }, kind: "service", name: "slow", version: 1 };
try {
  geppio.log.info(`answer: ${await geppio.endpoints.call(slow, null)}`);
} catch (error) {
  geppio.log.info(`error: ${error.code} ${error.reason}`);
}
