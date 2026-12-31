// A widget whose button makes its plugin take more memory than it may, which ends it: after the third
// time GeppIO does not start it by itself any more, and its place says so. It says how many times it
// started, since what it drew stays on screen until its next start, and 0 when GeppIO cannot read its
// data.
const { storage, ui } = geppio;

let starts = 0;
try {
  starts = ((await storage.get("starts")) ?? 0) + 1;
  await storage.set("starts", starts);
} catch {
  // GeppIO tells the person.
}

ui.on("stops", async (event) => {
  if (event.event === "visible" && event.shown) {
    await ui.render("stops", {
      kind: "column",
      gap: 8,
      padding: 12,
      children: [
        { kind: "text", key: "works", text: { text: "stops.works", args: [String(starts)] } },
        { kind: "button", key: "stop", label: { text: "stops.stop" } },
      ],
    });
  }
  if (event.event === "activate") {
    const kept = [];
    for (;;) kept.push(new Array(100000).fill(kept.length));
  }
});
