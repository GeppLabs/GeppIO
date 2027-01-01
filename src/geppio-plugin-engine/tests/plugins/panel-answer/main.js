// A question and its answer, a formatted text that grows: half of it is there at once, up to the
// middle of a code, and the rest comes piece by piece once the button is pressed, each put at the end of
// what is there. Beside the question is the control that copies the answer whole, off until nothing more
// is to come. Below the answer stands a code by itself, which is part of the tree.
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
        { kind: "copyButton", key: "copy", of: "answer" },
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
// have: a piece that is cut there is refused.
const end = (from) => {
  const at = Math.min(from + PIECE, ANSWER.length);
  const next = ANSWER.charCodeAt(at);
  return next >= 0xdc00 && next <= 0xdfff ? at + 1 : at;
};

ui.on("answer", async (event) => {
  if (event.event === "visible" && event.shown) {
    // Once pieces come to the text it is not set here: that could take away what one of them brought.
    if (there === HALF) await ui.values("talk", { answer: ANSWER.slice(0, HALF), growing: true });
    await ui.render("answer", TREE);
  }
  if (event.event === "activate" && event.key === "rest") {
    try {
      while (there < ANSWER.length) {
        const next = end(there);
        await ui.append("talk", "answer", there, ANSWER.slice(there, next));
        there = next;
      }
      await ui.values("talk", { growing: false });
    } catch {
      // The text does not end where the piece begins, for another event set it: all of it, once.
      there = ANSWER.length;
      await ui.values("talk", { answer: ANSWER, growing: false });
    }
  }
});
