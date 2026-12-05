# User-facing text

The interface is offered in pt-BR and English. "System language" follows the Windows display language; user content (names the user typed) is never translated.

## How it works

- Texts live in two catalogs of the `geppio-i18n` crate: `src/geppio-i18n/locales/en.json` (the reference) and `src/geppio-i18n/locales/pt-BR.json`. Each is a flat JSON object from a message id to its text.
- A message id names what the text is for, not its wording, and does not change: dotted lowercase words, `area.words_in_snake_case`, such as `bars.archive_bar` or `common.close`. The area is the part of the product (`title_bar`, `rail`, `bars`, `catalog`, `edit`, `compositions`, `presentations`, `settings`, `notifications`, `project`, `widgets`, `demo`, `crash` and so on); `common` holds words several areas share, such as `common.ok` and `common.cancel`.
- The build script of `geppio-i18n` generates `Msg`, one variant per id (`bars.archive_bar` → `Msg::BarsArchiveBar`), and one static text table per language. A missing or mistyped id does not compile, and a lookup returns the static text without allocating.
- The application reads texts through `src/geppio/src/i18n.rs`: `tr.t(Msg::…)` for a text, `tr.f(Msg::…, &[…])` for one with placeholders, and `i18n::t(Msg::…)` in render helpers that have no translator at hand.
- Placeholders are positional, `{0}`, `{1}`…, filled in one pass: a value that itself contains `{1}` stays as written.

## Adding or changing a text

1. Choose the id: the area, then what the text is for.
2. Add the id to both catalogs, in their canonical form: UTF-8, LF, a one-space indent, ids sorted, a final newline. Both texts hold the same placeholders.
3. Use `Msg::…` where the text is shown.
4. Run `cargo run --locked -p xtask -- check i18n`.

The build fails, naming the file and the id, when the catalogs differ in their ids or in the placeholders of an id, when an id breaks the grammar, a text is empty, or a catalog is not in canonical form. `xtask check i18n` also refuses an id defined twice and an id nothing uses.

## Texts still held as data

Some texts are still pt-BR sentences carried as data: messages of the model (`geppio-core`), default names of bars and compositions, notices kept for a moment. The application shows them through a transitional lookup, `tr.legacy(…)`, `tr.legacy_f(…)` and `i18n::legacy(…)`, which finds the message whose pt-BR text is that sentence and shows it in the current language, or shows the sentence itself when no message has it. For `check i18n`, such a message counts as used while its pt-BR text is a string literal in non-test source. Some screens, most of GeppIO Code among them, still hold their pt-BR text as literals and are not translated yet. Both go away as the text Issue completes.

## Rules for new and changed text

- Use the terms of the [glossary](../product/glossary.md).
- Add both languages in the same change. Do not build sentences by concatenation; use placeholders.
- New code uses `Msg`, never the transitional lookup.
- Stored data holds ids, never display text.
- Libraries (`geppui-*`) take their labels from the caller.
- Changing a sentence the user sees is a visible change: it needs the owner's decision in the Issue.
