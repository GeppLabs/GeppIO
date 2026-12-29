// A widget whose title and whose plugin's name are long in both languages: neither has the room to be
// read whole in the catalog or over a narrow widget.
const { ui } = geppio;

ui.on("notes", async (event) => {
  if (event.event !== "visible" || !event.shown) return;
  await ui.render("notes", {
    kind: "column",
    padding: 12,
    children: [{ kind: "text", text: { text: "notes.none" }, color: "muted", wrap: true }],
  });
});
