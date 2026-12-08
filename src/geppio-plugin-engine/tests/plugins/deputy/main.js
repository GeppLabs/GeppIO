// The deputy: its `relay` reads the vault for its caller, in the way the input asks:
// - "await": it calls the vault and answers with what it got;
// - "answer then call": it answers at once, then calls the vault in the same turn;
// - "hold": it answers a second later, from its timer, calling the vault there first;
// - "leak": it answers with the handles it holds (the call's details and a pending request).
// It logs what the vault answered each time.

const read = { provider: { publisher: "local", id: "acme.vault" }, kind: "service", name: "vault.read", version: 1 };

async function readVault(label) {
  try {
    const value = await geppio.endpoints.call(read, null);
    geppio.log.info(`${label}: ${value}`);
    return value;
  } catch (error) {
    geppio.log.info(`${label}: ${error.code} ${error.reason}`);
    return `${error.code} ${error.reason}`;
  }
}

let held = null;
geppio.timer.on("held", async () => {
  const outcome = await readVault("held");
  if (held !== null) held(outcome);
});

geppio.endpoints.handle({ kind: "service", name: "relay", version: 1 }, (mode, info) => {
  if (mode === "await") return readVault("await");
  if (mode === "answer then call") {
    // A few microtasks later, after the prelude sent the answer, in the same turn.
    let later = Promise.resolve();
    for (let i = 0; i < 4; i++) later = later.then(() => {});
    later.then(() => readVault("after answering"));
    return "answered";
  }
  if (mode === "hold") {
    geppio.timer.set("held", { afterMs: 1000 });
    return new Promise((resolve) => {
      held = resolve;
    });
  }
  const pending = geppio.endpoints.call(read, null);
  pending.catch(() => {});
  return { info, pending };
});
