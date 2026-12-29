// A form in a widget: a field, a button that writes back what the field holds, and a list of many
// rows. It draws all of it whenever the widget comes into view, and afterwards only the value that
// changed.
const { ui } = geppio;

const ROWS = 500;

const rows = Array.from({ length: ROWS }, (_, n) => ({
  kind: "listItem",
  key: "row-" + n,
  name: { text: "form.row", args: [String(n + 1)] },
  children: [{ kind: "text", text: { text: "form.row", args: [String(n + 1)] } }],
}));

// What the field holds, as the plugin was told last.
let note = "";

// The root has a padding, so that nothing touches the edge of the area.
const form = () => ({
  kind: "column",
  gap: 8,
  padding: 12,
  children: [
    {
      kind: "row",
      gap: 8,
      children: [
        {
          kind: "textField",
          key: "note",
          label: { text: "form.note" },
          placeholder: { text: "form.write" },
          value: note,
        },
        { kind: "button", key: "say", label: { text: "form.say" } },
      ],
    },
    { kind: "text", key: "said", text: { bind: "form.said", text: "form.empty" } },
    { kind: "list", key: "rows", label: { text: "form.rows" }, children: rows },
  ],
});

const says = (said) => ui.values("form", { said });

ui.on("form", async (event) => {
  switch (event.event) {
    case "visible":
      if (event.shown) await ui.render("form", form());
      return;
    case "change":
      note = event.value;
      return;
    case "submit":
      note = event.value;
      await says(note);
      return;
    case "select":
      await says(event.value);
      return;
    case "activate":
      if (event.key === "say") {
        await says(note);
        await ui.focus("form", { key: "note" });
      } else if (event.row !== undefined) {
        await says(event.row);
      }
  }
});
