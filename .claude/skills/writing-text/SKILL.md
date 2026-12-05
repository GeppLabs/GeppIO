---
name: writing-text
description: Covers user-facing text in GeppIO, in English and pt-BR - the message ids, the two catalogs of geppio-i18n and the product glossary. Use when adding, changing or removing any text the user can read (labels, messages, tooltips, notices, errors, accessibility names), when naming a message id or a concept in code, or when a sentence is built by concatenation.
---

# Writing user-facing text

Read first: `docs/development/text.md` (how text works and the rules) and `docs/product/glossary.md` (the terms).

## Rules

- **Both languages in the same change.** A new id goes into `src/geppio-i18n/locales/en.json` and `pt-BR.json` together, with the same placeholders.
- **Ids name the purpose,** not the wording: `area.words_in_snake_case`, such as `bars.archive_bar`; words several areas share go under `common`. An id is stable.
- **Use `Msg`** (`tr.t(Msg::…)`, `tr.f(Msg::…, &[…])`). The transitional lookup (`tr.legacy`) is only for pt-BR sentences still held as data; new code never adds a caller.
- **Use the glossary.** One term per concept in code, one English and one pt-BR term in the interface. If a concept is missing, propose the row; do not invent a synonym.
- **No concatenated sentences.** Use placeholders; word order differs between languages. Plurals need their own forms.
- **Stored data holds ids, never display text.**
- **Libraries take labels from the caller.** No fixed user-facing text in `geppui-*`.
- **Model code returns a message id with parameters or a typed error;** the view turns it into a sentence.
- pt-BR text is plain and direct; English text is sentence case. No product names of others, no internal jargon.

## Changing existing text

Text the user reads is visible behaviour: changing a sentence needs the owner's decision in the Issue first. Adding the missing translation of an existing sentence does not.

## Steps

1. Find how the surface resolves text today: `Msg`, the transitional lookup, or a literal not translated yet (`docs/development/text.md`).
2. Add or change the id in both catalogs, keeping them canonical, and use it.
3. Run `cargo run --locked -p xtask -- check i18n`; the build itself refuses catalogs that disagree.
4. Check both languages in the running application, or in a test, including a long value in each placeholder.
5. Ask the `text-reviewer` agent to check terms, both languages and tone.
