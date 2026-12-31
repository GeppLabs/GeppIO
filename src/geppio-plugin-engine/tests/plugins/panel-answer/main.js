// A question and its answer, a formatted text that grows: half of it is there at once, up to the
// middle of a code, and the rest comes piece by piece once the button is pressed. Each piece sets the
// whole text again. Below it stands a code by itself, which is part of the tree.
const { ui } = geppio;

const ANSWER = `# Three steps

The plan has **three** steps, and the first is \`names\`:

1. Read the names.
2. Leave out what is *hidden*:
   - a name that begins with a point.
3. Sort them.

> Names are compared as they are written.

\`\`\`rust
fn names(folder: &Path) -> Vec<String> {
    let mut all = read(folder);
    all.retain(|name| !name.starts_with('.'));
    all.sort(); // As they are written.
    all
}
\`\`\`

| Step | Takes |
| ---- | ----- |
| Read | 3 ms  |

More of it is in [the guide](https://example.com/guide).
`;
const HALF = ANSWER.indexOf("    all.sort");
const PIECE = 40;

const TREE = {
  kind: "column",
  gap: 12,
  padding: 12,
  children: [
    {
      kind: "row",
      gap: 8,
      children: [
        { kind: "text", text: { data: "How are the names read?" }, variant: "heading" },
        { kind: "button", key: "rest", label: { text: "answer.rest" } },
      ],
    },
    {
      kind: "richText",
      key: "answer",
      text: { bind: "talk.answer" },
      growing: { bind: "talk.growing" },
    },
    {
      kind: "codeBlock",
      key: "made",
      language: "json",
      text: { data: '{\n  "names": ["a.txt", "b.txt"],\n  "hidden": 1\n}' },
    },
  ],
};

// How much of the answer there is.
let there = HALF;

// Where a piece that begins at `from` ends. It is never between the two halves of a character, as some
// have: a text that is cut there is refused.
const end = (from) => {
  const at = Math.min(from + PIECE, ANSWER.length);
  const next = ANSWER.charCodeAt(at);
  return next >= 0xdc00 && next <= 0xdfff ? at + 1 : at;
};

const tells = () =>
  ui.values("talk", { answer: ANSWER.slice(0, there), growing: there < ANSWER.length });

ui.on("answer", async (event) => {
  if (event.event === "visible" && event.shown) {
    await tells();
    await ui.render("answer", TREE);
  }
  if (event.event === "activate" && event.key === "rest") {
    while (there < ANSWER.length) {
      there = end(there);
      await tells();
    }
  }
});
