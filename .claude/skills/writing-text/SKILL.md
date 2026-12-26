---
name: writing-text
description: Covers user-facing text in GeppIO, in English and pt-BR - the message ids, the two catalogs of geppio-i18n and the product glossary. Use when adding, changing or removing any text the user can read (labels, messages, tooltips, notices, errors, accessibility names), when naming a message id or a concept in code, or when a sentence is built by concatenation.
---

# Writing user-facing text

Read first: `docs/development/text.md` (how text works and the rules) and `docs/product/glossary.md` (the terms).

## Rules

- **Both languages in the same change.** A new id goes into `src/geppio-i18n/locales/en.json` and `pt-BR.json` together, with the same placeholders.
- **Ids name the purpose,** not the wording: `area.words_in_snake_case`, such as `bars.archive_bar`; words several areas share go under `common`. An id is stable.
- **Use `Msg`** (`tr.t(Msg::…)`, `tr.f(Msg::…, &[…])`, `tr.text(&text)`). Every id is named as `Msg::…` in non-test source; there is no lookup by pt-BR sentence.
- **Use the glossary.** One term per concept in code, one English and one pt-BR term in the interface. If a concept is missing, propose the row; do not invent a synonym.
- **No concatenated sentences.** Use placeholders; word order differs between languages. A count needs `_one` and `_other` ids and `Text::count`.
- **Stored data holds ids, never display text.**
- **A name or a path from outside that no message holds** goes through `i18n::joined` or `i18n::own_path`, so that what stands after it keeps its place ([text](../../../docs/development/text.md)).
- **Libraries take labels from the caller.** No fixed user-facing text in `geppui-*`: `geppui::Labels` with English defaults (the application fills it from its catalogs in `i18n::labels`), or an argument.
- **Model code returns a `Msg`, a `Text` (a message with arguments) or a typed value;** the view renders it in the current language. Dates go through `geppio_i18n::date_time`.
- **No sentence literals in Rust source.** `xtask check i18n` refuses a literal with a non-ASCII letter in non-test code unless `xtask/i18n-allowlist.txt` gives its reason.
- pt-BR text is plain and direct; English text is sentence case. No product names of others, no internal jargon.

## Changing existing text

Text the user reads is visible behaviour: changing a sentence needs the owner's decision in the Issue first. Adding the missing translation of an existing sentence does not.

## Steps

1. Find how the surface resolves text today: `Msg`, the transitional lookup, or a literal not translated yet (`docs/development/text.md`).
2. Add or change the id in both catalogs, keeping them canonical, and use it.
3. Run `cargo run --locked -p xtask -- check i18n`; the build itself refuses catalogs that disagree.
4. Check both languages in the running application, or in a test, including a long value in each placeholder.
5. Ask the `text-reviewer` agent to check terms, both languages and tone.
