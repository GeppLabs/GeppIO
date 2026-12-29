# User-facing text

The interface is offered in pt-BR and English. "System language" follows the Windows display language; user content (names the user typed, file names, a plugin's own texts) is never translated.

## How it works

- Texts live in two catalogs of the `geppio-i18n` crate: `src/geppio-i18n/locales/en.json` (the reference) and `src/geppio-i18n/locales/pt-BR.json`. Each is a flat JSON object from a message id to its text.
- A message id names what the text is for, not its wording, and does not change: dotted lowercase words, `area.words_in_snake_case`, such as `bars.archive_bar` or `common.close`. The area is the part of the product (`title_bar`, `rail`, `bars`, `catalog`, `edit`, `compositions`, `presentations`, `settings`, `notifications`, `project`, `reports`, `apps`, `code`, `explorer`, `documents`, `drafts`, `search`, `quick_open`, `git`, `terminal`, `widgets`, `editor`, `rich_text`, `crash` and so on); `common` holds words several areas share, such as `common.ok` and `common.cancel`.
- The build script of `geppio-i18n` generates `Msg`, one variant per id (`bars.archive_bar` → `Msg::BarsArchiveBar`), and one static text table per language. A missing or mistyped id does not compile, and a lookup returns the static text without allocating.
- Placeholders are positional, `{0}`, `{1}`…, filled in one pass: a value that itself contains `{1}` stays as written.

## Text from the model

Model code (`geppio-core`) never formats a sentence and does not know the language. It returns:

- a `Msg` for a fixed text, such as `GitError::message()`;
- a `Text` for a text with values: `Text::new(Msg::GitDetachedHead).arg(object)`. An argument is a plain value (a name, a number, a path) or another `Text` or `Msg`, rendered in the same language. A plain value is shown as written, but for the characters that nobody sees and that move, cover or hide what is beside them, each shown as U+FFFD (`geppui::editor::words::unseen`): the nine that turn the direction of what follows; four letters (U+200E, U+200F, U+061C, U+070F), after which numbers and signs change places; the old controls U+206A to U+206F, and U+FFF9 to U+FFFB, which set a note between the lines; the control characters but the tab, since what follows some of them is drawn over the beginning of the text; and the separators of lines and of paragraphs (U+2028, U+2029). Six blank letters (`blank` there) are such characters only in a line with a right-to-left letter, so the values of a message are looked at together. A value has one line, so a line break in it is such a character too. A name or a text from outside that is drawn without a message goes through `geppui::own_order`, which does the same, or through `geppui::own_lines` when it is a text of more than one line. A value with a right-to-left letter has U+200E right after it in a message, which nobody sees: both languages go from the left to the right, and without it such a name would take the numbers and the signs after it along. Each part of a path is such a name, or the parts would trade places; every value of a message is parted at `/` and `\` for this. Two names that one line shows without a message go through `i18n::joined`, and a path or a branch that stands alone through `i18n::own_path` or `tr.path`; both do the same. A message that becomes a value of another one is given as a `Text`: through `tr.f` that U+200E would be shown as U+FFFD. The mark can take more bytes than what it stands for, so the bytes of a part that has a look of its own are counted in what is shown. The plugin contract refuses or escapes more in a plugin's text (`INVISIBLE` in `src/geppio-plugin-api/src/text.rs`): characters that are blank, join letters or have no meaning of their own. What a name keeps of those covers nothing, and moves nothing where it stands but for two blanks that honest texts need (U+00A0, U+202F) and the controls of Egyptian hieroglyphs, which are rare; a true name can need it; two names can then look the same. Where such a text can go to a second line it is drawn with `geppui::wrapped_text`: the framework cuts the line that it drew, so the first line of a right-to-left sentence would be its end. Several texts that one place of the code makes in an element without an id of its own have names (`WrappedText::id`);
- or a typed value the view maps to a `Msg`.

`TextArg` is "a plain value or a message", or a whole number written with the language's digit grouping (`TextArg::Number`, see [Numbers](#numbers)); a field that holds either of the first two (a widget title: a message for a product widget, plain text for a test widget) uses it too.

When the model compares or sorts, it compares data (enums, ids), never display text.

## Showing text

The application renders at the edge, with the current language, through `src/geppio-app-core/src/text.rs` (`crate::i18n` in the application):

| Call | Gives |
| --- | --- |
| `tr.t(Msg::…)` | the static text |
| `tr.f(Msg::…, &[…])` | the text with its placeholders filled |
| `tr.path(&arg)` | a `TextArg` whose plain value is a path |
| `i18n::own_path(path)` | a path or a branch from outside, alone |
| `i18n::joined(&[…], " · ")` | two or more names or values in one line, where no message holds them |
| `tr.text(&text)` | a `Text` from the model |
| `tr.arg(&arg)` | a `TextArg` |
| `tr.date_time(at)` | a local date and time |

`let tr = crate::i18n::tr(cx);` gives the translator; render helpers without `cx` use `i18n::t`, `i18n::text` and `i18n::current()`. Labels, buttons, tooltips, placeholders, accessibility names, dialog titles, empty states, status lines, notices and toasts all go through the catalogs. Text written into the automation state follows the current language too.

## Plurals

Both languages split a count into one form for exactly 1 and another for every other count (0 included). A counted text has two ids ending in `_one` and `_other`; `Text::count(n, Msg::…One, Msg::…Other)` picks one and puts the count in `{0}`, and `geppio_i18n::plural(n, one, other)` picks the id alone.

## Numbers

`geppio_i18n::number(locale, n)` writes a whole number with its digits in groups of three: `100,000` in English and `100.000` in pt-BR; below 1,000 there is no separator. A message argument written so is a `TextArg::Number` (`TextArg::grouped(n)`), and `Text::count_grouped(n, Msg::…One, Msg::…Other)` is `Text::count` with the count grouped. The Explorer's counts, the numbers its limits name and the counts of a Git status use it; other counts are still plain digits.

## Dates and times

`geppio_i18n::date_time(locale, at)` writes a local date and time: `29/11/2026, 21:15:21` in pt-BR and `2026-11-29 21:15:21` in English. `geppio_i18n::clock(hour, minute)` writes a time of day, `21:15`, the same in both. `geppio-platform` converts an instant to local time, which the application passes on as a `DateTime`; the view formats it.

## Libraries

Libraries (`geppui-*`, GeppUI's, built from `../GeppUI`) hold no fixed user-facing text. Their texts come from the caller, with English defaults:

- `geppui::Labels` holds every text GeppUI shows on its own: a dialog's close button, the message of a required field left empty, a spacing guide's measure, the code editor's texts (`EditorLabels`: its find widget's labels, tooltips, toggle glyphs and match count, and the read-only notice) and those beside a formatted text (`RichTextLabels`: the controls of a code and what is said of its parts). The application installs them in its language with `i18n::install` whenever the language changes; primitives read them when they draw;
- a text passed to one element wins: `Dialog::close_label` names one dialog's close button, and the validation bubble shows the message the caller passes.

`check i18n` refuses a pt-BR text of the catalogs anywhere in a library's Rust files (comments and tests included), a non-ASCII literal in their code and an allowlist entry for a library file; `check policy` refuses the product's names there (taken from the root manifest's `repository` URL). Both read GeppUI's files at the recorded commit (`../GeppUI/src/`).

## Stored data

Stored data holds ids, never display text: the remembered project stores a document's language as `plain-text`, `json`… ([stored data](../architecture/data.md)); a bar the user did not name stores the id of its default name.

## Adding or changing a text

1. Choose the id: the area, then what the text is for. Reuse an existing id when the same text serves the same purpose; never add two ids with the same texts and purpose.
2. Add the id to both catalogs, in their canonical form: UTF-8, LF, a one-space indent, ids sorted, a final newline. Both texts hold the same placeholders.
3. Use `Msg::…` where the text is produced.
4. Run `cargo run --locked -p xtask -- check i18n`.

The build fails, naming the file and the id, when the catalogs differ in their ids or in the placeholders of an id, when an id breaks the grammar, a text is empty, or a catalog is not in canonical form. `xtask check i18n` also refuses an id defined twice, an id no non-test source names as `Msg::…` (the plugin contract, which links no text crate, names its owner-visible texts by id in `geppio_plugin_api::messages`: those count as used, and each must be in both catalogs), any lookup of a text by its pt-BR sentence, and a string literal holding a non-ASCII letter in non-test code under `src/` unless `xtask/i18n-allowlist.txt` lists it (path, the literal as a JSON string and the reason, separated by tabs): such a literal is not interface text, such as a test hook's sample or a protocol word.

## Rules for new and changed text

- Use the terms of the [glossary](../product/glossary.md).
- Add both languages in the same change. Do not build sentences by concatenation; use placeholders, and plural forms where a count appears.
- Changing a sentence the user sees is a visible change: it needs the owner's decision in the Issue.
