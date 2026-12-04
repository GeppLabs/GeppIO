---
name: writing-text
description: Covers user-facing text in GeppIO, in English and pt-BR, and the product glossary. Use when adding, changing or removing any text the user can read (labels, messages, tooltips, notices, errors, accessibility names), when naming a concept in code, or when a sentence is built by concatenation.
---

# Writing user-facing text

Read first: `docs/development/text.md` (how text works today and the rules) and `docs/product/glossary.md` (the terms).

## Rules

- **Both languages in the same change.** A sentence without its English entry shows Portuguese to English users.
- **Use the glossary.** One term per concept in code, one English and one pt-BR term in the interface. If a concept is missing, propose the row; do not invent a synonym.
- **No concatenated sentences.** Use placeholders; word order differs between languages. Plurals need their own forms.
- **Stored data holds ids, never display text.**
- **Libraries take labels from the caller.** No fixed user-facing text in `geppui-*`.
- **Model code returns a message id with parameters or a typed error;** the view turns it into a sentence.
- pt-BR text is plain and direct; English text is sentence case. No product names of others, no internal jargon.

## Changing existing text

Text the user reads is visible behaviour: changing a sentence needs the owner's decision in the Issue first. Adding the missing translation of an existing sentence does not.

## Steps

1. Find how the surface resolves text today (`docs/development/text.md`).
2. Add or change the sentence and its translation together.
3. Check both languages in the running application, or in a test, including a long value in each placeholder.
4. Ask the `text-reviewer` agent to check terms, both languages and tone.
