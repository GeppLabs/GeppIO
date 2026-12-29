// The shelf: it writes in its log the projects that it sees, as it starts and each time that they
// change. It keeps the key of the first one, also when there is no project or no list, and asks for
// that project again when it starts again.
const { projects, storage, log } = geppio;

const line = ({ name, trusted }) => name + (trusted ? ", trusted" : ", restricted");

async function show() {
  let seen;
  try {
    seen = await projects.list();
  } catch (error) {
    if (error.code !== "unavailable") throw error;
    // `changed` comes once there is a list.
    log.info("no list");
    return;
  }
  log.info(seen.length === 0 ? "nothing" : seen.map(line).join("; "));
  if (seen.length > 0) await storage.set("first", seen[0].key);
}

projects.on("changed", show);

const first = await storage.get("first");
if (first !== null) {
  try {
    log.info("again: " + line(await projects.get(first)));
  } catch (error) {
    log.info("again: " + error.code + " " + error.reason);
  }
}
await show();
