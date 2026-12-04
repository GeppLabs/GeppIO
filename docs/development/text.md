# User-facing text

The interface is offered in pt-BR and English. "System language" follows the Windows display language; user content (names the user typed) is never translated.

## Today

- The pt-BR sentence is the key. `src/geppio/src/i18n.rs` resolves it: pt-BR returns the key, English looks it up in `src/geppio/assets/i18n/en.json` (a flat, sorted JSON object) or in the small table inside `i18n.rs`.
- Placeholders are positional: `{0}`, `{1}`.
- A key with no English entry shows the pt-BR text, so every new sentence needs its English entry in the same change.
- Some surfaces of GeppIO Code and some model messages do not go through the translator yet.

## Rules for new and changed text

- Use the terms of the [glossary](../product/glossary.md).
- Add both languages in the same change. Do not build sentences by concatenation; use placeholders.
- Stored data holds ids, never display text.
- Libraries (`geppui-*`) take their labels from the caller.
- Changing a sentence the user sees is a visible change: it needs the owner's decision in the Issue.

## Direction

Text moves to English message ids with one catalog per language and a check for missing and unused ids. Until that lands, follow "Today".
