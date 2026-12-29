# Plugin API

The contract between a plugin and GeppIO, version 1 of the manifest at API level `1.1`, defined by the crate `geppio-plugin-api` ([crates](crates.md)). The security model it serves is in [plugins](plugins.md). This crate is the contract only: it runs no plugin, stores no grant and shows nothing.

## Stability

What an author relies on becomes a public contract from the first release the owner marks as stable (until then, through the whole beta, it may still change without migration): the manifest with its text tables and view files, the trees, the capability vocabulary and its scopes, the methods with their params, results and error codes, the budgets as minimum guarantees, and the `geppio` global with its declaration file. The frames between a plugin instance and the host are not: the host ships the prelude that speaks them, so they change with the host build (`init.protocol`).

| Change | Within the major | Needs a new major |
| --- | --- | --- |
| A new capability, method, optional param, optional manifest field, locale, error code or deny reason, a new kind of node, optional field of one or word of a closed set, a new event or member of one, or a reserved name implemented | yes, tagged with the minor that adds it (`since`) | |
| A higher limit of a text table, a view file or a tree, or of a manifest but for its size and depth | yes, from the level of the minor that raises it on: below it the one before still holds | |
| A new member of a result; a higher default budget | yes | |
| Removing or renaming anything; a new meaning, type, default or error for an existing case; a field made required; a lower limit or budget | | yes: manifest `version: 2`, `api: "2.m"`, a kept reader of version 1, and the same for the files a manifest names |

A plugin declares its level (`api: "1.m"`); a host that implements `1.H` reads it when `m ≤ H`, and the plugin then sees exactly the items of its minor and the earlier ones: the host is not to send it an event or a member newer than its level. **A name once reserved gets one answer from every host that reads the manifest:** below the minor that defined it, it is still refused as reserved, as an earlier host refuses it. An item that never was reserved is "not in this level" for a host that knows it, and unknown to an earlier one. `1.1` adds what a plugin contributes to the interface, the trees its areas show and the messages between the two; it stays open while the interface contract is built ([what does not exist yet](plugins.md)). A change that closes a hole may narrow behaviour at any level; nothing ever widens authority without a new capability name.

## Identifiers

ASCII, compared byte for byte: nothing is case-folded, trimmed, normalised or decoded first, and a spelling that is not canonical is refused, never rewritten.

| Identifier | Grammar | Reserved |
| --- | --- | --- |
| Segment | `[a-z][a-z0-9-]*`, not ending in `-`, no `--`, 1 to 32 bytes | |
| Plugin id | 2 to 4 segments joined by `.`, 3 to 64 bytes | first segment `geppio` (the host) and `gepplabs` (official plugins; none yet) |
| Publisher | `local`, or `key:` and 64 lowercase hexadecimal digits; set by the host, never in a manifest | `official` (official plugins, established by the host; refused until there are any) |
| Endpoint or timer name | 1 to 4 segments joined by `.`, 1 to 64 bytes | an endpoint's first segment `geppio` |
| Capability name | 1 to 3 segments of `[a-z][a-z0-9]*`, at most 32 bytes | the closed vocabulary below |
| Storage key | 1 to 128 bytes of UTF-8, no C0, DEL or C1 control, no `"` and no `\` | |
| Plugin version | `MAJOR.MINOR.PATCH`, each `0` or up to nine digits without a leading zero | |
| API level | `<major>.<minor>`, each `0` or up to three digits without a leading zero | |
| Entry path | 1 to 4 segments joined by `/`, each `[a-z0-9][a-z0-9_.-]*` without `..` and not ending in `.`, no device name before the first dot, the last ending in `.js`, at most 128 bytes | |
| Data path | the entry path's grammar, the last segment ending in `.json`; lowercase only, so letter case makes no difference between two paths | starts with `geppio` or `gepplabs` |
| Name of a contribution | one segment; it is the plugin's own: a host is to hold it beside the plugin's identity and never join the two into one text, except in the `type` of a view or bar member that the layout stores ([data](data.md#widgets-of-somebody-who-is-away)) | starts with `geppio` or `gepplabs` |
| Key of a node, an option or a row | the storage key's grammar: data of the plugin, never shown in a log | |
| Text key | parts of `[a-z0-9_]+` joined by `.`, a letter first, at most 64 bytes | first part `geppio` |
| Binding | `<source>.<field>`, split at the last dot: the source as an endpoint name, the field one segment | a source's first segment `geppio` |

## Manifest

`geppio-plugin.json`, at most 64 KiB, read by the strict rules of `geppio-format` ([data](data.md)) in a fixed order: size, one byte-order mark skipped, UTF-8; syntax (unique keys after escapes, 64 levels); `kind` `geppio-plugin` and `version` 1; `api`; the never and reserved fields, then the reserved members inside `contributes`; the typed record; each field in order, then the checks across items. The first problem found is reported with its JSON pointer; a refusal never quotes the manifest. The size and depth limits are checked before `api` is read, so they belong to the major: no minor changes them. What a plugin adds to the interface is what makes a manifest grow: with every list of `1.1` full and every name at its longest, one takes about 50 KiB.

| Field | Holds |
| --- | --- |
| `kind`, `version`, `api` | `geppio-plugin`, 1, `1.<minor>` |
| `id`, `pluginVersion`, `entry` | the identifiers above |
| `name` | `{"en", "pt-BR"?}`, each 1 to 40 UTF-16 units under the display rules |
| `activation` | `onDemand` or `startup` |
| `capabilities` | at most 32 `{name, scope?, purpose}`, one per capability, never a built-in one |
| `exposes` | at most 32 `{kind, name, version, protected, purpose}`; one kind per name |
| `consumes` | at most 32 `{provider: {publisher, id}, kind, name, version, purpose}`; never its own id |
| `texts` (1.1, optional) | `{"en", "pt-BR"?}`, the data paths of its text tables |
| `contributes` (1.1, optional) | `{"widgets"?, "panels"?, "statusItems"?}`: [contributions and texts](#contributions-and-texts) |

Every field of 1.0 is required. A field or member that may be missing has no default and never takes `null`: missing means there is none, and the canonical form leaves out what is missing or empty. Purposes are 1 to 120 units. **Display rules**, checked in this order: the length; no control, separator, direction mark, embedding, override or isolate, no format character (the Arabic, Syriac and Kaithi number signs and marks, the Egyptian hieroglyph format controls), no invisible or private-use character, no noncharacter or replacement character, and none of the quotation marks the host's templates put around plugin text (`“ ” „ ‟ « » ‹ ›`, the corner brackets `「 」 『 』` and their vertical and halfwidth forms, `〝 〞 〟`, the fullwidth `＂`); at most 3 combining marks in a row; no space character at either end. A name also never contains `geppio` or `gepplabs` in any letter case (`Reserved` at the name's language). Look-alike letters of other scripts are not refused: the attribution answers them.

**Binding display rule for hosts:** plugin text is always drawn as its own isolated run with its own direction, clipped to its line, never concatenated into host text beyond the single-pass placeholder. A purpose is shown only after the host's own sentence, quoted and attributed to the plugin by name and provenance. A text of a [contribution](#contributions-and-texts) goes with its plugin's name: beside it in the catalog, before it in the tooltip and the accessible name of a panel's button and of a status item.

**Never top-level fields**, refused as never at every level: `level`, `essential`, `included`, `installable`, `uninstallable`: a distribution level belongs to the assembly, never to a plugin's own manifest. **Reserved top-level fields**, refused as reserved until a minor defines them: `description`, `icon`, `settings`, `apps` (later minors) and `internal` (the internal API class of plugins shipped with the base); at `api: "1.0"` also `contributes` and `texts`. When a manifest holds several, the first in the bytes' order of their names is reported.

A manifest's update is compared item by item (`manifest::diff`): each capability, exposure and consumption is kept, widened, added or removed, and one present in both whose purpose changed (in any language) is also reported as such, by its full key (a capability by name, an exposure by kind, name and version, a consumption by provider and endpoint), with the new purpose read from the new manifest. That is what the broker needs to show the new purpose and ask again for that item alone, with only that permission off until the person confirms and the rest of the plugin working; the contract decides no policy. Contributions are not items of that comparison: they allow nothing beyond the capability of their kind, which is one. A later kind that does more than its capability says needs a capability of its own.

## Contributions and texts

What a plugin adds to the interface is said in its manifest, so a host can list it without running any of the plugin's code. A contribution grants nothing by itself, and a widget or a panel appears only when the person places or opens it, or when the plugin shows it in answer to what the person just did ([`ui.show`](#the-interfaces-messages)). A plugin's surfaces are built from components GeppIO draws, never from HTML or a web page; drawing freely inside its own area comes in a later minor.

```json
"texts": {"en": "texts/en.json", "pt-BR": "texts/pt-br.json"},
"contributes": {
  "widgets": [{
    "name": "conversation", "title": "conversation.title", "description": "conversation.description",
    "category": "development",
    "sizes": {"min": {"width": 320, "height": 240}, "default": {"width": 480, "height": 640}},
    "regions": ["main", "sidebar"], "view": "views/conversation.json"
  }],
  "panels": [{"name": "agents", "title": "agents.title", "icon": "list", "place": "activity",
              "view": "views/agents.json"}],
  "statusItems": [{"name": "status", "title": "status.title", "icon": "bell",
                   "text": "status.idle", "bind": "status.text"}]
}
```

| Contribution | Members (? = optional) | Needs |
| --- | --- | --- |
| `widgets`, at most 32 | `name`, `title`, `description?`, `category` (`indicators`, `organization`, `notes`, `development`, `files`, `terminal`, `plugins`), `sizes` (`min` and `default` in whole logical pixels, 1 to 4,096 a side, `min` within `default` on each axis), `regions` (1 to 3 of `main`, `sidebar`, `bottom`, each once; their order says nothing), `view?` | `ui.widget` |
| `panels`, at most 8 | `name`, `title`, `icon`, `place` (`activity`: beside the editor of GeppIO Code, opened from a button of its activity rail), `view?` | `ui.panel` |
| `statusItems`, at most 1 | `name`, `title`, `icon`, `text?`, `bind?` | `status.item` |

- **Names** are unique across the three lists, and a name is how the host knows what the person placed: a name changed in an update is another contribution. A widget and a panel are *surfaces*: the plugin draws in them.
- **Texts are keys** of the plugin's tables, never a text: `title`, `description` and `text`. A manifest with a contribution names its tables. A title is also the accessible name of a panel's button, and that of a status item and its tooltip.
- **`view`** is a data file, the tree a surface shows until the plugin gives its first one ([trees](#trees)). Two surfaces may name one file.
- **`bind`** names a value the plugin sets while it runs; `text` shows until there is one. The value keeps the rules of that text: the host refuses one that breaks them, at its field, and the last good one stays.
- **Icons** are named by meaning, a closed set (`Icon` in `src/geppio-plugin-api/src/icon.rs`): `add`, `archive`, `bell`, `chart`, `check`, `chevron-down`, `chevron-right`, `clipboard`, `close`, `code`, `copy`, `download`, `edit`, `file`, `folder`, `folder-open`, `git`, `grid`, `info`, `list`, `more`, `move`, `pin`, `refresh`, `search`, `settings`, `terminal`.

**Binding rules for hosts.** A contribution is listed, shown and drawn only while the capability of its kind is allowed, and goes at once when it no longer is; each draw is authorized by that capability, since `ui.surface`, which every plugin holds, would go on drawing in a panel the person refused. A widget may name a smallest size of one pixel, and the host raises it to its own least size: a surface nobody can see would keep its plugin awake.

**Reserved members**, refused as such at their place, before the typed record is read: in `contributes`, `apps`, `commands`, `keys`, `menus`, `notices`, `projects`, `settings`, `viewers`, `windows`; in a widget, `presence`, `presents`, `project`; in a panel, `badge`, `project`; in a status item, `command`, `priority`, `side`. **Reserved values**, refused as such when their member is read: a panel's places `main` and `window`; the icons `attach`, `chat`, `error`, `play`, `send`, `stop`, `warning`.

**A text table** is a file of its own, one per language: `{"kind": "geppio-plugin-texts", "version": 1, "texts": {"agents.title": "Agents"}}`, at most 64 KiB, 1,024 texts and 2,000 UTF-16 units a text, read by the strict rules. `en` is required. The `pt-BR` file may be left out, and the English texts are then shown; when it is there, both hold exactly the same keys, so a forgotten text is refused by its key instead of appearing in English in the middle of a Portuguese screen. The two texts of a key also have the same placeholders, in any order and repeated or not: a value never disappears from a sentence in one language only. A placeholder is written exactly `{0}` to `{7}`, and one text has at most 16, repetitions counted.

A table's texts are drawn inside the plugin's own area, so four things the display rules refuse are allowed: quotation marks, line feeds, spaces at the ends, and the joiners U+200C and U+200D with the variation selectors U+FE00 to U+FE0F, which several scripts and many emoji need. A text of nothing but those spaces, line feeds and joiners is refused as empty: a control labelled with it would have no name. A joiner between combining marks does not end their row. **What GeppIO's own screens show** (`Manifest::shown`) keeps every display rule: a title and a status text within 40 units that never name the host, a description within 120. A refusal of a table names the language and, for a text, its key: a key outside its grammar is never quoted.

The limits are in `src/geppio-plugin-api/src/limits.rs`.

## Trees

A surface shows one tree of nodes that GeppIO draws (`Tree`, in `src/geppio-plugin-api/src/view/`): each node is a `kind`, a `key` and typed fields. **What of this is on screen:** the window draws a plugin's widgets where the layout has them ([The window's areas](plugins.md#the-windows-areas)), and no panel yet; only the test build has a plugin, since nothing installs one. The plugin's code is on the path of no keystroke, no frame and no scrolling. The first tree of a surface may be a file, the `view` its contribution names, which shows until the plugin gives its first one:

```json
{"kind": "geppio-plugin-view", "version": 1, "view": {
  "kind": "column", "gap": 8, "children": [
    {"kind": "text", "text": {"text": "agents.title"}, "variant": "heading"},
    {"kind": "empty", "title": {"text": "agents.none"}, "children": [
      {"kind": "button", "key": "new", "label": {"text": "agents.new"}, "icon": "add"}
    ]}
  ]
}}
```

Every node may hold `visible`, a flag: `false` hides the node with all it holds, which then takes no room, and changes nothing else. Every node may hold a `key`; the kinds marked K require it. In the table, ? marks a field that may be left out, and what it then means is in parentheses. `null` is never a missing field.

| Kind | Fields | What it is |
| --- | --- | --- |
| `column`, `row` | `children`, `gap?` and `padding?` (0), `align?` (`start`, `center`, `end`, `stretch`; a column stretches, a row centres), `justify?` (`start`, `center`, `end`, `between`; `start`), `grow?` (false: takes no free space); `row` also `wrap?` (false) | its children from top to bottom, or from start to end |
| `scroll` K | `children` | its children from top to bottom, scrolled when they do not fit |
| `divider` | | a line between two parts |
| `text` | `text`, `variant?` (`body`, `caption`, `heading`, `code`; `body`), `color?`, `wrap?` (false: a line that does not fit is cut at its end; a line feed always starts another) | a text; a heading is announced as one |
| `icon` | `icon`, `color?`, `label?` | without a label it is decoration and is not announced |
| `badge` | `text`, `color?` | a short text that stands out |
| `empty` | `title`, `body?`, `icon?`, `children?` (only `button`) | what a place shows when it has nothing, and how to go on, its buttons from start to end |
| `button` K | `label`, `icon?`, `iconOnly?` (false), `variant?` (`default`, `primary`, `danger`; `default`), `disabled?` (false) | with `iconOnly`, which needs an `icon`, the label is the accessible name and the tooltip |
| `textField` K | `label`, `value?` (empty), `placeholder?`, `disabled?`, `revision?` (0) | one line to write in |
| `toggle`, `checkbox` K | `label`, `value`, `disabled?`, `revision?` | on or off; chosen or not |
| `select`, `segmented` K | `label`, `options`, `value?` (none chosen), `disabled?`, `revision?`; an option is `{key, label, disabled?}` | one of some options: in a menu, or side by side |
| `list` K | `label`, `children` (only `listItem`), `selected?` (none), `revision?` | rows |
| `listItem` K | `name`, `children` | a row, its children from start to end; `name` is announced, and finds it by typing |
| `tabs` K | `label`, `value` (the open tab), `children` (only `tab`), `revision?` | parts of which one shows at a time |
| `tab` K | `label`, `children?` (none) | a part, its children from top to bottom; a plugin may leave out what a closed one holds until it opens, and what was typed there is then gone |

The `label` of a `textField`, a `select`, a `segmented`, a `list` and a `tabs`, and the `name` of a row, are announced and not drawn; every other `label` is both, but that of an `icon`, which is only announced.

- **A text** is never a bare string: `{"text": "agents.count", "args"?: ["3"]}`, a text of the plugin's tables whose placeholders `{0}` to `{7}` are replaced once, from left to right (one without an argument stays as written); `{"data": "main.rs"}`, what a person or a program wrote; or `{"bind": "status.text", "text"?: "status.idle"}`, a value the plugin sets while it runs, with the text that shows until there is one.
- **Data** (`data`, `args`, a text field's `value`) is at most 4,096 UTF-16 units of any characters: one odd file name never blanks a screen. A text field holds and gives back its `value` as it was written; only what is drawn of it changes, one character for each, so that the caret is where the person sees it: nothing is cut, and a carriage return is a space too.
- **What is drawn or announced** of any text (`drawable`, and `filled` with its arguments) is at most 4,096 UTF-16 units, the arguments included, the characters that keep their direction apart not counted: the rest is cut, never inside a character, and an ellipsis as the last one says so. A line feed starts another line in a `text` and in the `body` of an `empty`, and is a space in every other text. A tab is a space, and a carriage return before a line feed is dropped. What is not visible text, except the joiners (U+200C, U+200D, U+FE00 to U+FE0F), in data as in a table's text, is U+FFFD, and so is a combining mark past the third in a row. An argument keeps its own direction, line by line: one written from right to left reorders nothing around it. For that the host puts each line of one between U+2068 and U+2069, and U+200E after it: not every system heeds the first two, and Windows does not. When the first letter of that line of the table's text is of a script written from right to left there is no U+200E, since it would part the sentence: there, on such a system, the numbers, the signs and the next argument after an argument go the way that the argument does. The parts of a path in an argument are one name here, and can trade places. In a plugin's texts and in its data these three show as U+FFFD, like every character that is not seen.
- **A flag** (`visible`, `disabled`) is `true`, `false` or `{"bind": "status.busy"}`, a value the plugin sets while it runs: until there is one it is `false`.
- **A value of the other type counts as none:** a flag bound to a text is `false`, and a text bound to a boolean shows its own `text`, or nothing.
- **A length** is a number of logical pixels, 0 to 4,096, fractions allowed. Sides are start and end, never left and right.
- **A color** is a token, `text`, `muted`, `accent`, `success`, `warning` or `danger`, or a literal, `#rrggbb` or `#rrggbbaa` in lowercase. A token follows the person's theme; a literal is the same in every theme, so prefer a token. Where a text could not be read, the host may draw a literal otherwise.
- **A choice** (`value` of `select`, `segmented` and `tabs`, `selected` of `list`) is the key of one of the node's own options, tabs or rows.

**The room of each kind**, in logical pixels before the person's zoom (they may change until the contract is stable). A surface whose content is higher than its place scrolls by itself, with the bar in 12 pixels of its own, so that nothing a person has to read is cut without a sign of it. A bar that showed stays while the tree, the values that it shows, the open tabs and the size of the surface do, also when what is beside it got lower for it. One in which a `scroll` or a `list` takes what the rest leaves comes to that only when the rest alone does not fit.

| Kind | Room |
| --- | --- |
| `column`, `row` | its `padding`, and its `gap` between two children that show. An area has no space of its own around its tree: what stands at its edge has the ring of the focus cut there, so a root has a `padding`. A child gets narrower than what it holds when there is no more room, so a long text is cut and pushes nothing out; it gets shorter only when something in it scrolls, down to the least height of that |
| `scroll` | as high as what it holds, up to the room that the rest of the surface leaves it, and never less than 56 of that; past it, it scrolls, with the bar in 12 pixels of its own |
| `divider` | 1, across the stack it is in |
| `text` | lines of 18 with letters of 12; a `caption` of 16 and 11, in the color `muted` when it has no other; a `heading` of 20 and 13, bold; `code` as `body`, in the editor's font. It is drawn inside its own room: marks stacked over a letter cover nothing beside it |
| `icon` | 16 by 16 |
| `badge` | 18 high, as wide as its text up to 160; without a text it is not there |
| `empty` | its icon, title, body and buttons in the middle |
| `button` | 28 high, as wide as its text up to 280; 28 by 28 with `iconOnly` |
| `textField` | 28 high, as wide as its column; in a `row` what the other children leave it, and at least 120 |
| `toggle`, `checkbox` | the control, 30 by 18 or 14 by 14, and 8 after it the label, which is cut when there is no more room. A press on the label turns it too |
| `select` | 28 high and 180 wide, or less when there is no more room. Its menu shows up to 12 options, and scrolls past them |
| `segmented` | 26 high, its options side by side, each as wide as its label. With less room it scrolls sideways, without a bar, to the option that is chosen and to the one that the keyboard comes to: many options are for a `select` |
| `list` | as high as its rows, up to the room that the rest of the surface leaves it, and never less than two rows of 28, or its only one; past it, it scrolls. It keeps 15 at its end for the bar. Inside a `scroll` it is as high as its rows |
| `listItem` | at least 28 high; its children, 8 apart, with 4 above and below them and 8 at each side, inside a line of 1 that shows which row has the keys |
| `tabs` | its titles in a line of 28, each a text of at most 200 with 10 at each side, which scrolls when they do not fit; under it what the open tab holds. An open tab that is hidden stays open and shows nothing |

**How much a surface draws.** A frame of a surface has 28,000 units for what it shows, nodes and texts alike, and a view that takes more is there after some frames, from the top down: some 130 short texts one below the other are there in the first one when the tree has little else, and as many as a view holds in the third. Until its turn a node is an empty place, as large as it is taken to be, also a text that changed; a row of a `list` that was drawn before is as high as it was, and a text that is more than what is left goes on in the next frame. What is there is drawn again in each frame. That may take 24,000 units, and there the view ends: some 200 short texts one below the other, or 340 in rows of six. What is new has what that leaves of the 28,000, 4,000 at the least, and the first new node of a frame may take 28,000 by itself. So a frame takes 52,000 units at the most, and 2 more for each node where it takes another tree or other values. A `text` that is more than what is left of the view is cut as one that is too long is; one ellipsis stands for any other node, and for all that comes after it. In a list each row past the first without room is an empty place. A surface whose frames go on for 400 without a change ends there too. One that comes back on screen fills its view again: only the signs that it drew are known still.

The tree and the values that come while a view fills wait for that, 30 frames at the most, and the latest win: those between are never drawn. For 30 frames after something that the person did in the surface, or until a view is there whole where that is sooner, they do not wait; nor do they when the surface comes back on screen.

**What each thing takes.** A node takes 16 (`divider`) to 200 (`tabs`) by its kind, and besides an option of a `segmented` 150, a title of `tabs` 56, and a row of a `list` 20 when it may be in view and 16 more when it has something in it. Each thing of something long takes 64 besides. A new text takes 70 for each of its lines, and for each letter 1 in the Latin, Greek and Cyrillic scripts, 4 in those written from the right, 28 in those of the south of Asia, and 40 for any other sign; one that the surface did not draw yet in a `text` of that `variant`, or on a control of that kind, takes 600, and an emoji 900. Where it goes on in other lines (`wrap`, and the texts of an `empty`) it takes 40 and half of its units besides, and, when a letter in it is written from the right, twice more its lines and its letters. On one line, one of a control, or one with such a letter, counts once more what the place shows of it, since it may have to be cut. A `text` that was drawn takes 30 again, 20 for each of its lines after the first, and 60 for each hundred of its units, whatever its letters are; of a line that does not go on in others at most 256 units count. It is the same one when its letters, its `variant` and its `wrap` are, whatever its node is called. Any other node takes again what it took, its signs aside. A `text` that is more than a whole frame is cut where that ends.

In a `textField` it is what the plugin writes that counts, never what the person does, and the field that the person is in is free, and always drawn, and whole. In something long, any node that has the focus is always drawn too. What such a node is in is paid for like the rest; past the end of the view there is no more of it than the way to the node, and a `tabs` on that way shows an ellipsis for its titles. The units go to what is in view of lists and of what is long last, as the next paragraph says, from the top down. Nothing is taken by what is hidden, by a tab that is not open, by what is out of view of those or by a name that is only announced, and 1 by each option of a `select`, which pays in full for the one that it shows. A text in a menu, a title or a tooltip is drawn and announced up to 256 units, but a title of `tabs`, which is announced whole; so much of it counts too, but for the options in view of an open menu, which count nothing. That of an option of a `segmented` is drawn and counted up to 64. Another tree takes 2 for each of its nodes, and so do other values. The numbers follow what a frame costs and are no promise of the contract.

**Long content.** A surface or a `scroll` that holds more than 64 nodes is *long*, and so is one with fewer nodes and much text: a node counts as one more for each 128 units of the lines and the letters of all its texts, shown or not, the options of a menu and what the plugin writes in a `textField` included, and as 16 more for a text that the plugin sets while it runs. Of what lies one below the other in it only what is in view is built, and paid for, whatever the number, and a person scrolls through all of it. So it is for what is in its columns and in columns inside them, and for what an open tab holds. The rest is one thing each, a `row` with all that is in it, a list, and a column inside one whose `align` is not `stretch`: when some of it is in view it is built from its beginning, as far as the view goes, and a list for its rows in view alone.

A `scroll` is never long inside a long one, nor where it has no room of its own, only that of what is in it: beside others in a `row`, unless it is in a `column` there that has `grow`; in a column whose `align` is not `stretch`; and in a row of a `list` or in a `row` with `wrap`, which are as high as what they hold. A surface is not long as a whole when it holds a `scroll` or a `list`, or when its root is not a column or a `tabs`, or shares out its free room (`grow` with a `justify` other than `start`, or with something in it that grows and has something after it). A node looks the same in something long as anywhere else.

What a person reads in something long stays where it is when something above it comes, goes or changes its height. Only at its very start they see what comes in there. In a surface or a `scroll` that is not long, what comes in above moves what is below it, as it does on any page.

Tab and `ui.focus` come to what is out of view too, and bring it into view; what has the focus stays when a person scrolls it away. Assistive technology finds what is in view and, once that is there whole and as far as there is room for it, as much again above and below it.

**Keys.** No two siblings have the same key. The keys of the kinds marked K, rows and tabs aside, are unique in the whole tree outside rows, and unique inside each row: a button of every row may have one key, and what happens to it names the list, the row and the button (`Target`). A `list` or `tabs` is never inside a row.

**The same node.** A node is the one the tree drawn before had when its kind is the same and its keys name the same place (`Target`: its key, and in a row the list and the row too), wherever it is now, hidden or not. It keeps what was typed or chosen in it, the focus and how far it was scrolled. Any other node *appears*, with what its tree gives it; one that a tree leaves out is gone with all it kept. A choice of an option, a row or a tab that is gone falls back to the tree's; one that is only hidden or disabled stays chosen. What the fields of a surface hold is at most 1,048,576 units, a field counting 16 more: with each tree, a field past them, in the order of the tree, is emptied, and no event tells the plugin. The focus of a node that is gone, hidden or disabled goes to the surface itself, so that no key acts where nobody sees it.

**Lists and the keyboard.** The arrows, the page keys, Home, End, typing the start of a name and a click choose a row, which gives `select` once for each row that the person comes to; Space is a letter of the name that is being typed. Enter and a double click activate the row that is chosen, which gives `activate`. A row is activated only when it is the chosen one: where another one came to its place, the first Enter chooses it, and a double click counts only with both presses on one row. A press on a control in a row is that control's alone. Tab goes from the list to what is in the row that has its keys, the chosen one, and then on to what follows the list; it passes over a list without rows. `ui.focus` on a row gives the focus to its list, chooses the row and brings it into view, with no `select`; on a node in a row, it brings the row into view and the node takes the focus.

**The other controls and the keyboard.** Enter and Space press a button, turn a `toggle` or a `checkbox` and open a `select`. The arrows, Home and End choose an option of a `select` that is closed, which gives a `select` for each; in its open menu they point at one, Enter chooses it and Escape closes the menu. Each option of a `segmented` is a stop of Tab; the arrows go from one to the next, and Enter or Space chooses it. A `tabs` is one stop, and the arrows, Home and End open a tab at once. A `scroll` is a stop too, and so is a surface while it scrolls by itself: the arrows, the page keys, Home and End scroll it.

**What the person did wins until the tree changes it.** The `value` of a control, the `selected` row and the open tab are applied when their node appears, and when its `revision` (0 to 2^53 − 1) is not the one applied last. Another value with the same `revision` changes nothing on screen: the answer to an older `change` comes after the person typed more, and must not take that back. A plugin that refuses or corrects what the person did gives the value with another `revision`; one that clears a field after sending leaves `value` out, with another `revision`, and what was typed meanwhile goes too. **A plugin that just started** knows nothing of what its surface shows, be it the view file or what an earlier run left: its first tree applies every value, but for a control whose `change` or `select` this run received or still will; to correct that one, it renders again with another `revision`.

**Rules for hosts.** A surface is announced as a group, by a name of the host's that says whose it is. A tree stays inside its surface. What leaves it, the menu of a `select` or a tooltip, has a bounded size, draws each of its texts as one line that is cut at its end, names its plugin and stays below GeppIO's own layers. A control, a row, a tab or a `scroll` whose name has nothing visible is announced by its kind.

**Limits:** 4,096 nodes, an option counting as one, and 16 levels, since a tree has to fit the depth of one frame; 32 options in a `segmented` and 64 tabs in a `tabs`, which show all of theirs at once, while a `select` and a `list` have no limit but the tree's; a view file, 256 KiB. A tree of 4,096 nodes takes 1.3 MB of memory while it is held and 3 ms to read, and one of texts with all their arguments, close to the most a frame can hold, 2.5 MB and 10 ms; a file of 261,871 bytes, nothing but nested members, refused at the first child of its root, takes up to 37 MB while it is read (`measure_the_largest_trees`, on the optimised build). The canonical form leaves out what holds its default.

**Reserved names**, refused as such at their place: the kinds `box`, `canvas`, `image`, `shape` (free drawing), `card`, `codeBlock`, `copyButton`, `link`, `progress`, `richText`, `section`, `textArea`, `transcript`, `comparison`, `editor`, `terminal`, `tree`; the fields of any node `style`, `states`, `transition`, `animate`, `live`, `source`, `template`, `menu`; the member `time` of a text.

**Refusals** (`ApiError::View`, `ViewProblem`) stop at the first problem and name its place by a JSON pointer, `/view/children/2/label` in a file and `/tree/children/2/label` in a request. A node's kind comes first, then its place, its reserved fields, a field it does not have (named by the node, never quoted), its key, `visible`, its fields in the table's order, its children, and last the row or the tab it says is chosen; the depth, the count and the room of a `segmented` or a `tabs` are checked on the way down, so no node past a limit is visited. A text key that the plugin's tables do not have is found once the tree is read (`Tree::unknown_text`), and is refused at its place too.

## Capabilities

| Name | Tier | Scope | Status |
| --- | --- | --- | --- |
| `storage`, `log`, `timer` | 0, built in, never declared | | API 1.0 |
| `background.persistent` | 3 | | API 1.0 |
| `budget.memory` | 3 | `{"memoryMiB": 33..=128}` | API 1.0 |
| `budget.time` | 3 | `{"eventMs": 2001..=10000}` | API 1.0 |
| `ui.surface` | 0, built in, never declared: its own content in the widgets and panels it adds, each of which needs the capability of its kind too | | API 1.1 |
| `ui.widget`, `ui.panel`, `status.item` | 1 | | API 1.1 |
| consuming another plugin's exposure | 2 | the `consumes` entry | API 1.0 |
| `budget.storage` (3), `notifications`, `clipboard.write`, `theme.read`, `ui.command`, `ui.template`, `ui.app`, `files.pick`, `project.read`, `project.write`, `project.open`, `project.list`, `net.fetch`, `net.fetch.unlisted`, `secrets.own`, `folders.read`, `folders.write` | as designed | `files.pick`: `{"access"}`; `project.*`: `{"paths"}`; `net.fetch`: `{"origins"}` | reserved |
| `documents.view`, `documents.read`, `documents.write`, `git.read`, `git.write`, `terminal.session`, `search.project`, `search.replace`, `reports.read`, `viewer.open` | the engines offered to plugins later | | reserved |

**Never**, at any level and in any mode: `clipboard.read`, `process.run`, `shell.run`, `files.raw`, `net.socket`, `native.load`, `input.synthesize`, `ui.overlay`, `plugins.list`, `plugins.data`, `grants.change`, `mode.change`, `profile.read`, `self.update`. Any other name is unknown; a name is never mapped to a near one.

Scopes are strict JSON objects, the same in a manifest, a grant and the activity log. `within` is pure and fails closed: a budget within a larger or equal one; origins within when each is byte-equal to one of the wider list (lowercase `https`, at least two labels, no trailing dot, no port 443, no IP literal, no special-use name, internationalized names in their `xn--` form, no wildcard); project prefixes within when each lies under one of the wider list, compared byte for byte (`.` is the whole project; `Src/a` is not under `src`, nor `src2` under `src`); read within write. A prefix's names hold no character the display rules refuse. Two scopes that list the same items in another order are not equal (`==`); grants are compared with `within`, in both directions when the question is whether two scopes allow the same.

## Sharing between plugins

An edge from a consumer to a provider's endpoint exists only when the provider exposes it, the consumer consumes it naming the provider's publisher and id, and the person granted that directed pair. Endpoint kinds are `command` (no data flows back, in either direction: its caller gets `null`, or `failed` without the provider's message), `service` and `event`; `slot` is reserved. Versions go from 1 to 255 and match exactly. A protected exposure is reached through an intermediary only when every plugin of the call's chain holds its own grant, for the session or until revoked; the chain is the host's, never sent by a plugin. One case it does not catch is stated in [plugins](plugins.md#the-broker).

## Protocol

JSON frames, read strictly by one `Channel` per instance; only the channel builds the frame the broker acts on. A frame from an instance is at most 262,144 bytes, 40 levels and 65,536 values, with exactly the members of its type: an identity, chain or handle member ends the instance. Requests carry ids that follow one another from 1; a reply names a call the host issued; `started` or `startFailed` comes once, before any reply. A provider answers only a value, `failed` or `unavailable`, or `tooLarge` in place of a value that is too large for its caller. A frame that ends the instance leaves the channel dead: it reads nothing more. A request the plugin's level does not allow is refused with a reply: an unknown method (`invalid`/`method`), params other than the method's record (`invalid`/`params`, naming only a member the method or a tree defines, a position, or a field of `ui.values` within its grammar), a value deeper than 32 levels (`invalid`/`params`), a value larger than 253,952 bytes as the host encodes it, or one for another plugin that [weighs](#what-a-value-weighs) more than 524,288 (`budgetExceeded`/`messageSize`). Every request counts toward the pace below, a refused one included, and none is refused for it. A request that had to wait inside the plugin names the delivery it was made in, and the broker judges it by that one: in that delivery the instance says `held` with a number, which follow one another from 1, the request has the number as its member `held`, and `freed` says that none of that number is left. At most 128 are open at once, and any other use of a number ends the instance. An answer waits until the instance takes it, one in each delivery; the answer to a request that was cancelled does not wait. In one delivery an instance may send at most 1,024 frames other than log lines, and 24 MiB in all, and at most 1,024 answers may wait for it: past any of them it ends, a failure ([how](plugins.md#the-broker)). The `geppio` global keeps a plugin within all three.

**For authors:**

- **Many requests at once.** 16 requests of a plugin are unanswered at a time, and 32 calls to other plugins beside them; the next ones wait inside it, in its own memory, and go out as answers come, so code need not count them, and none is refused for how many there are. They go in the order they were made within one thing the plugin handles (its start, a call, an event, one timer's event), so what is asked after a call that waits for a place waits too. Between two of these there is no order, so a write that another must follow is to be awaited.
- **The pace** is 120 requests at once, then 60 a second. None is refused for coming sooner: each is done as it comes, and then the plugin is given nothing, no answer, call or event, until it made up for what came past the pace; so is its next instance. A loop that awaits each request counts nothing: a thousand of them take about 15 seconds. Code that asks for more than 60 a second for long and does not wait falls ever further behind and fills its memory until it ends: await one request before the next, and put into that one all that changed since, up to 64 fields in one `ui.values`. Meanwhile whoever calls the plugin waits too, so a long job does better with fewer than 60 in each event of a one-second timer, and keeps in `storage` how far it went. Once such requests made the plugin wait for more than a second in all, its log says so, once a minute at most, with how many came since it last did. That line takes nothing from what the plugin itself may log.
- **Giving up.** `geppio.cancel` takes back a request that still waits inside the plugin; one that went out may have been done, and only its answer is given up. The `timeoutMs` of a call counts from when it goes out.
- **A call refused with `chain`.** While a plugin serves a call, all that it asks carries that caller, its own background work too, such as the job of a timer. So a call of that work to a protected endpoint that the caller may not use, or to the caller itself, can be refused, `denied`/`chain`, now and then. It goes through from an event that begins after that caller has its answer, a timer's for example. To ask again at once is of no use: what goes on after an answer, a refusal too, still carries whom its request carried. A call that waited inside the plugin carries the callers not answered as it goes out, and whom the delivery it was made in carried.
- **The handler of a call** is to end by itself within its caller's time, 5 seconds at most, also when what it waits for does not come. Until it answers, its call keeps its place among the 64 a plugin may serve and the 32 one caller may have there, though the caller stopped waiting: with its 32 taken, or 1 MiB of inputs as they weigh, that caller's next call is refused, `budgetExceeded`/`pendingCalls`; with 48 of the 64 taken a caller that has 4 there gets `unavailable`, and with all 64 every caller. Its input counts among the 4 MiB that others may have sent the plugin until then too, and with those taken every caller gets `unavailable`: a handler that waits long should answer first, or be given little. A long handler looks at `info.cancelled` and stops. The answer goes out as the handler ends, whatever else the plugin still has to ask: await what the answer says is done, a `storage.set` for example, or the caller may ask again before it is. A plugin past its pace keeps the places of its calls while it makes up for it, so its callers wait with it, and may get `timeout`, or `unavailable` once the places are taken. Writing an answer takes the plugin's own time, the more the more values it holds: give a part of a long list, and not all of it. Many may go out in one delivery; when they are very large the delivery goes on in further turns, each with the time of a delivery. Ask what is for the caller before the handler ends: what the plugin asks afterwards may pass for its own. What handlers compute and keep for their callers is the plugin's own time and memory, and so are the answers of other plugins that a handler holds while it waits for more: no sum counts them. Thirty calls that each hold two answers as heavy as one may be hold 30 MiB, nearly all that a plugin has without a grant, so a handler that gathers large answers should use each before it asks for the next.
- **How a plugin lives.** After 30 seconds with nothing to do but its own timers it sleeps, unless it holds `background.persistent` or a widget or a panel of it is in view; the next call, event or timer runs its code from the top. Its variables are gone; its `storage` and its timers stay. What started the plugin comes once its module ran. A request that is refused while the module starts, awaited there and not caught, fails the start, and the third failure in ten minutes suspends the plugin until the person resumes it: catch what may be refused, a tree and a value too.
- **Timers** last while GeppIO runs, and end before that with an update of the plugin, with Stop, Pause and Disable, and when failures suspend it. After any of these, or when GeppIO starts again, a plugin has none until it runs and sets them. `"activation": "startup"` runs it with GeppIO, but not yet after an update or once it is resumed: there it waits for the next call or event, or for a widget or a panel of it to be in view. Set them while the module starts, at its top level or in what that awaits. There a timer set with the numbers it has goes on as it was (clear it first to begin it anew); set later, it begins its wait anew at each start, and may never fire. After an end by a slow computer they wait with the plugin, 10 seconds and twice as long each time, up to 10 minutes, and then each that is due fires once. For a long interval, take a shorter one and keep in `storage` when the job last ran.

**What a value may hold:** at most 32 levels, and 65,520 values, each list, object and scalar in it being one; a tree of `ui.render` may have 38 levels of lists and objects. The `geppio` global refuses one past either and sends nothing (`invalid`/`params`, `budgetExceeded`/`messageSize`); a handler that answers with one past the levels fails that call alone, `failed`, and one past the values is too large, as below.

**Every plugin value is sized as the host encodes it**, which can be longer than the plugin wrote it (a float written `1e15` becomes `1000000000000000.0`, an integer past 2^64 a float in exponent notation): a stored value, a call's input, an emitted payload, and a provider's result. A provider's result that is longer, or that weighs too much for its caller, does not end the provider: its caller's request is answered `budgetExceeded`/`messageSize`, however large the result is, and receives no part of the value; the provider's call counts as answered and failed. No frame acknowledges a reply, so the plugin itself is not told; its log has a line of the host's, once a minute at most, with how many such answers came since it last did. A command returns no value, and what its handler returned is not written, however large; if its provider answers anything but success, its caller gets `failed` without a message. Every value a host frame carries is therefore within that size, and the largest host frame, with the longest names, fits 262,144 bytes. The answer to `storage.keys` is bounded the same way: no character of a key is escaped in JSON, so 1,024 keys of 128 bytes take 2 + 1,024 × 128 + 3 × 1,024 − 1 = 134,145 bytes.

**Texts a plugin sends** (a log line, the exception of a failed start, a provider's failure message) are its data, never the host's text: bounded, kept as written for structured storage, and shown to a person only escaped (a backslash doubled, every invisible character as `\u{…}`). A failure of the host's own (its storage) reaches a plugin as a code, `failure: "storage"`, never as text of the host.

| Method | Params | Needs |
| --- | --- | --- |
| `storage.get`, `storage.delete` | `{key}` | `storage` |
| `storage.set` | `{key, value}`, value not `null` | `storage` |
| `storage.keys` | `{}` | `storage` |
| `timer.set` | `{name, afterMs, everyMs?}`, 1,000 to 86,400,000 ms; replaces the timer of that name, but one that a module sets with the same numbers while it starts goes on as it was; an event that the timer fired and that waits still comes | `timer` |
| `timer.clear` | `{name}`; such an event does not come, except to a module that still starts | `timer` |
| `endpoints.call` | `{provider, kind, name, version, input, timeoutMs?}`, timeout 1 to 5,000 ms | a granted edge |
| `endpoints.emit` | `{name, version, payload}` | its own event exposure |
| `ui.render` | `{surface, tree}` | `ui.surface`, and the surface's own kind: `ui.widget` or `ui.panel` |
| `ui.values` | `{source, values}`, 1 to 64 fields | `ui.surface` |
| `ui.focus` | `{surface, list?, row?, key?}`, which name [a node](#the-interfaces-messages) | as `ui.render` |
| `ui.show` | `{surface}` | as `ui.render` |

`messageSize` in the answer to `endpoints.call` may be said of three things: the input, the provider's result, and, whatever the call holds, more waiting for the plugin itself than its share. `pendingCalls` is said of 32 calls under way as of 1 MiB of inputs at one provider.

Error codes: `denied` (`notDeclared`, `noGrant`, `tier`, `trust`, `policy`, `chain`), `revoked`, `budgetExceeded` (`messageSize`, `storage`, `timers`, `pendingRequests`, `pendingCalls`; from 1.1 `uiValues`, what `ui.values` holds for the plugin, its fields and their bytes, and `uiTrees`, the latest trees of all its surfaces together, and those it asks for in one delivery), `invalid` (`method`, `params`), `unavailable`, `timeout`, `cancelled` (the prelude's, never on the wire), `failed` (a provider's `message`, or the host's `failure`: `storage`, also while the host cannot read the plugin's kept data; the plugin goes on). A plugin's own data belongs to its installation and outlives its instances and the host's runs; uninstalling keeps it unless the person removes it ([data](data.md#a-plugins-own-data)). Plugin values are data: the host re-encodes them compactly with object members in the bytes' order of their keys.

Budgets, as minimum guarantees: memory 32 MiB (to 128 with `budget.memory`), 2,000 ms per delivery, or per turn of one with very much to answer (to 10,000 with `budget.time`), a time share of 15,000 ms per minute, a pace of 60 requests per second after 120 at once (`callsPerSecond`, `callBurst`), own data 1 MiB in 1,024 keys, 16 timers, 64 pending requests of which 32 calls (a request is pending until it is answered, though its answer may still wait to be taken: only calls stay so, and no more than 32 go out at a time, so no plugin meets `pendingRequests`, and `pendingCalls` only at a provider still at work on calls it gave up, or that holds 1 MiB of its inputs), a 5,000 ms call deadline; from 1.1, values for 1,024 fields, 1 MiB with their names (`uiValues`), and 1 MiB for the latest trees of all surfaces, each as the request that brought it, and for those asked for in one delivery (`uiTrees`). An instance's effective budgets lie from these defaults to their caps: nothing outside them is built or read.

### What a value weighs

A value takes memory in the plugin that is given it, and one of many small parts takes many times its text. So what one plugin sends another counts what it weighs (`Json::weight`):

| Part | Weight, in bytes |
| --- | --- |
| The whole value | the length of its text, as the host encodes it |
| Each value in it: a list, an object, a text, a number, `true`, `false`, `null` | 24 |
| Each text, list and object | 88 more |
| Each key, the first time the value has it | 112, as a text |
| Each set of keys that an object has, the first time | 88 |
| A text or a key with a character past U+00FF | 48 more, and twice its UTF-16 units less its bytes in UTF-8, when that is more than nothing |
| A number with a fraction, or of 2^53 or more, whatever its sign | 24 more: it takes no more memory, but longer to write |
| One of 1e21 or more, or under a millionth and not zero, whatever its sign | 448 more instead: it takes many times as long to read or write |
| One of 1e250 or more, or under 2.2250738585072014e-308 and not zero, whatever its sign | 2,800 more instead: the engine takes up to 45 times as long for it as for one like `1e-7` |
| A control character that JSON writes by its number (`\u001b`; a line break or a tab is none), in a text, or in a key each time it is written | 24 more for each: it takes no more memory, but longer to write |

- **One value for another plugin weighs at most 524,288:** a call's input, an emitted payload, a provider's result. Past it the request is refused, and a result is as one that is too long. A value a plugin keeps for itself (`storage.set`) is held to its bytes alone.
- **One text within its bytes is not too heavy,** unless thousands of its characters are control characters: at most 17,472 of them alone, and 11,259 in a text of all the bytes one may have. In a terminal's output each change of colour begins with one.
- **A long list goes in parts, or as one list for each member.** In one value fit 1,688 records like `{"id":7,"name":"n7","done":true}`, 1,072 like `{"id":"n7","title":"Fix the build","done":false,"at":1765000000000,"by":null}`, 881 of three members with a text of 200 letters, 1,431 files of a path of 45 letters, a size and a time, 3,276 of those paths alone, 20,160 one-digit numbers, 10,080 like `0.5` and 1,098 like `1e-7`. `budgets.valueBytes` is the only one of these limits that a plugin can read, and no measure for a list: one of small parts is too heavy long before it is that long.
- **One character past U+00FF doubles a text of Latin letters.** The engine holds a text in one byte for each character when none is past it, and otherwise in two for every one. So 585 messages of 400 letters fit, and 421 when each has one long dash, curly quote or emoji. Accented Latin letters are within U+00FF. A text in a script that is past it anyway, like Cyrillic or Japanese, weighs 48 more and little else.
- **The sums of what others send a plugin are sums of weights:** 1 MiB of inputs of one caller at one provider, 1 MiB of events of one provider, and 4 MiB for all that others send and what waits ([how](plugins.md#the-broker)). An answer that waits for the plugin that asked counts its text there and not its weight: it comes only to a call of the plugin's own, at most 32 at a time.

## The interface's messages

What a plugin draws and what the person did there: the four `ui` methods and the event source `ui`, since `1.1` (`src/geppio-plugin-api/src/protocol/ui.rs`). The broker holds what a plugin draws and tells it what the person did ([Surfaces](plugins.md#surfaces)). A plugin of level `1.1` has it as `geppio.ui`, whose `on(surface, handler)` takes one handler for each surface, the last one given; what happens in a surface without one is dropped, so a handler that is not set while the module starts misses the first `visible`. A name that the manifest does not have is not refused there, and its handler hears of nothing. **Of this only widgets are on screen yet:** no panel of the window is a plugin's, and nothing opens because a plugin asks with `ui.show`, which is accepted all the same.

**The member `surface`** names a widget, a panel or the status item, by its name in the manifest. Only the first two are surfaces, which the plugin draws in; the status item's events are ordered and counted as a surface's are. A widget or a panel is *open* while it has a place in the interface, and then it is *in view* or *hidden*, behind another tab for one; without a place it is *closed*, as it is once its permission ends. A status item shows what the manifest says, or the value its `bind` names: it takes no tree and no focus, and gives `activate` alone.

- **`ui.render`**: this tree is now the whole of what the surface shows. The answer says that it was accepted, not that it was drawn: of several that wait, only the last that reached GeppIO is, and between those of two events there is [no order](#the-protocol). The latest trees of all the plugin's surfaces take at most 1 MiB together, each as the request that brought it: one that finds no room is refused (`budgetExceeded`/`uiTrees`), and the surface keeps the tree it had. So is one that comes after others in the same delivery when they are more than 1 MiB with it: a plugin that draws each surface once in a delivery meets that only after a tree with a fault, which was read as well. A fault in the tree is refused at its node, `/tree/children/3/label`, and the plugin goes on. The reply says where; what is wrong there is in the plugin's own log. What no frame may hold is not a fault of a tree: past 38 levels of lists and objects, which a tree reaches from about 20 of its own, or 65,520 values the `geppio` global refuses it and sends nothing ([What a value may hold](#the-protocol)). A frame that goes out all the same and that the host cannot read ends the run.
- **`ui.values`**: sets fields of one of the plugin's sources, which its texts and flags bind to: a text of at most 4,096 UTF-16 units, `true` or `false`, or `null`, which removes it. The other fields keep their values. It is how a small part changes without sending the tree again. Name the fields in the plugin's code, never after its data, which goes in the texts, and remove one that nothing shows any more: until then it counts. A plugin has values for at most 1,024 fields, 1 MiB with the names of their sources and fields: past either the answer is `budgetExceeded`/`uiValues`. A text that the status item shows keeps the rules of [the one it stands for](#contributions-and-texts), at most 40 units and never GeppIO's name, in a place of one width where a longer one is cut; `null` brings that one back. What breaks them is refused at its field (`/values/state`), and what is wrong there is in the plugin's own log. A request that is refused, for one field or for all, sets nothing.
- **`ui.focus`** and **`ui.show`**: move the focus to a node, or bring a widget or a panel into view; one that is closed opens where the host chooses. Both are only for the answer to something the person just did in a surface of the plugin or on its status item, less than 2 seconds before, and `unavailable` at any other time. The 2 seconds count from what the person did: waiting for something else in the handler does not make them longer. One act brings one surface into view, and a surface the plugin just asked for takes a tree and a move of the focus at once, before it opens: show, draw and focus, in one handler. `null` says that the request was accepted: when the person went on to something else meanwhile nothing moves, and no answer tells the plugin so. The target of a focus may be an event as it came: only its `list`, `row` and `key` are sent.

A tree and the values are read into forms of the host's own and handed to no other plugin, so the frame of 262,144 bytes is their bound, and a request within the limits of a tree may still be too large for it (`budgetExceeded`/`messageSize`).

**The first of these that refuses a request is its answer:** a fault in what it holds, each member in the order of its record (`invalid`, at its place), but for the inside of a tree; more waiting for the plugin than its share (`budgetExceeded`/`messageSize`); the permission (`denied`); a surface that is no widget or panel of the manifest (`invalid` at `/surface`); for `ui.render` and `ui.focus`, one that is not open, and for `ui.focus` also one that is hidden or where this run has rendered nothing yet (`unavailable`), but one the plugin just asked to show counts as open and in view; for `ui.focus` and `ui.show`, nothing the person just did (`unavailable`); for a tree, the room left for it, beside the other surfaces' and in this delivery, and then what is wrong in it, from the root down (`invalid`, at its place), since the host reads no tree that may not be drawn; then what only the host knows: a text its tables do not have (`invalid` at its place in the tree; `unavailable` as long as the tables of a new version are not read), a value its status item may not show (`invalid` at its field), a node the latest tree does not have, the room left for values.

An event holds `surface`, `dropped` (how many events of that surface were lost since the last one the plugin was told; some of them may have happened after this one) and its own members, and names its node as `ui.focus` does: a row by `list` and `row`, a node in a row by `list`, `row` and `key`, any other by `key` alone. A row is always `row`: `key` never means one, and `list` and `row` come together or not at all. A request that leaves one out is refused at the member that is missing, once what it does hold is found right.

| Event | Besides the node | When | Given by |
| --- | --- | --- | --- |
| `activate` | | a button or a row was activated, or the status item, which names no node | `button`, `listItem`, a status item |
| `select` | `value`, a key | an option, a row or a tab was chosen; the node is the control that holds it | `select`, `segmented`, `list`, `tabs` |
| `change` | `value`, the whole text, or on or off | what the control holds changed; never the keys pressed | `textField`, `toggle`, `checkbox` |
| `submit` | `value`, the whole text | Enter in a text field | `textField` |
| `visible` | `shown`, and no node | the surface came into view, or left it | a widget, a panel |

The first four are what the person did: a value that a tree or `ui.values` sets gives no event, so a plugin never hears of its own changes. No member of an event says that the person did it: the host knows, and a plugin has nothing to decide with it. The events of all the surfaces of a plugin come in the order things happened, after what a run that starts is told first. A `select` or a `change` takes the place of the one before it when both are about the same node and nothing came between them; of the `visible` of one surface only the latest waits.

**What the person writes** in a surface goes to its plugin alone, at most 4,096 UTF-16 units of a text, and GeppIO writes it into no log, activity record or report. What the plugin does with it is the plugin's: it keeps that out of its own log lines and of the names it gives its errors. It also keeps it out of what it throws as it starts, or in the handler of a service. GeppIO passes that on as a text: the first stays with how the run ended, the second goes to the caller.

**A handler that fails** ends nothing. One of `geppio.ui` leaves a line in the plugin's log: the event, the surface and the name of the error (`The handler of change in panel failed: TypeError`), without its message, which may quote what the person wrote. The name is cut to 64 characters, and is `Error` when it is no plain word of letters, digits, `_` and `$`, or when what was thrown is no error. One of a timer or of another plugin's event leaves no line: a plugin that wants one writes it.

**What a run finds.** A run knows nothing of its surfaces when it starts. It is told first of each one in view, by a `visible` with `shown` true, and then of what else waited. What the run before it drew and set stays on screen while the plugin sleeps, and after a run that failed, was too slow or lost a budget: so a plugin renders again, and sets its values again, at every `visible` with `shown` true; what its status item shows it sets as each run starts. Trees and values go at the third failure, when the person stops, pauses or disables the plugin, and when it is updated or uninstalled. While the application allows no surfaces all of them close, and their trees go; the values stay, and what binds to them shows them once surfaces are allowed. A plugin with a surface in view is started again after any end but these: a Stop, until the person shows a surface of it, acts on one or starts it; a Pause, a Disable and a suspension, until they resume it. After a failure that takes a second, and after a second failure ten. After an end by a slow computer it takes ten, and twice as long each time, up to 10 minutes; its timers wait for that too, and each that is due then fires once. What the person does there starts it at once.

**A surface that closed or changed meanwhile.** A plugin that renders at every `visible` with `shown` true has nothing else to keep track of:

| What comes | What happens |
| --- | --- |
| a surface the manifest does not contribute, or a status item in a request | `invalid`/`params` at `/surface` |
| a tree for a surface that is hidden | kept, and drawn when it shows |
| a tree for one that is not open, and that the plugin did not just ask to show | `unavailable`, and nothing is kept |
| a tree right after an update, before GeppIO read the texts of the new version | `unavailable`, and nothing is kept; once they are read, a `visible` with `shown` true comes for each surface in view |
| a focus on one that is closed or hidden, and that the plugin did not just ask to show, or on one where this run has rendered nothing yet | `unavailable` |
| a focus on a node the surface's latest tree does not have | `invalid`/`params` at `/key`, or at `/row` for a row |
| a focus on a node that is hidden or disabled | the surface itself takes it |
| values | kept, whatever is open: they belong to the plugin |
| what the person did before this run's first tree | told, whatever that tree holds: often it is what started the plugin |
| what they did on a tree that is gone since, with a Stop or a third failure, or on anything of the version before an update | dropped, not counted |
| what they did in a surface that closed, or on a node the latest tree no longer has or has as another kind; a `select` of an option, a row or a tab that is gone | dropped, not counted: nothing is lost |
| a `select` or a `change` older than another `revision` of its node | dropped, not counted: the node holds what the plugin set |
| an `activate` or a `submit` of a node that is hidden or disabled by then (a tab that is not the open one hides nothing) | dropped, not counted: a button that is off does nothing, a second click on it included |
| any other `select` or `change` of a node that is hidden or disabled by then | told: the node still holds it |
| more than 16 acts of the person waiting in one surface | the oldest go, counted in `dropped` of the surface's next event |
| an act that finds no room among the 256 KiB of them that may wait for the plugin, or that GeppIO could not bring to it | gone, and counted there too |
| a `change` or a `select` that takes the place of the one before it | needs no room: it comes, however much waits |
| a `visible` | never dropped: the one with `shown` false comes though the surface closed |

An event names its node by keys alone: when a button comes to act on something else it needs another key, or a click meant for the first acts on the second.

**The interface's language can change while a plugin runs**, and the plugin goes on: restarting it would end the work it has under way. A text of its tables changes at once, since the host resolves the key; a text it wrote itself, in a tree or in `ui.values`, stays as it was written. `instance.locale` is the language the instance started with, and the next one starts with the new one. So what should follow the language belongs in the tables, with the parts that vary as `args`.

**Names kept for later**, refused today like any unknown one: the methods `ui.patch` (a part of a tree, by its key), `ui.append` (more text at the end of a value), `ui.source` and `ui.rows` (a list's rows kept by the host, in pages) and `notifications.post`; the events `pointer`, `keyboard` and `resize` (a drawn area), `expand` and `menu` (a row), `fetch` (rows the host does not have), `command` and `language` (the interface's language changed); the members `region` (a part of a drawn area), `project` and `copy` (which of several copies of a widget). The event is `keyboard` and not `key`, since `key` is the member that names a node.

## The environment of a plugin's code

A plugin's entry is one ES module, compiled by the host to bytecode and run once per instance. It has the language's standard built-ins except source compilation (`eval` and the `Function` family of constructors throw) and modules (an `import` never resolves: a static one does not compile, a dynamic one rejects), and the `geppio` global, frozen with every function in it, present before its code runs. `Date.now()` is the time of day in whole milliseconds, the same through every delivery of one pump of the host. `Math.random()` is seeded for each instance from the system's random generator but is not for secrets: it is a fast generator whose state its own outputs reveal. Stack traces cannot be hooked (`Error.prepareStackTrace` and `Error.stackTraceLimit` are fixed). There are no timers of the language's environment (`setTimeout`), no `performance`, and no file, network, process or environment access.

## Declaration file

`sdk/geppio-plugin.d.ts` declares the `geppio` global for authors. It is rendered from the crate's tables (`geppio_plugin_api::dts::render`): every union from its enum (locales, error codes, deny and invalid reasons, budgets, host failures, call kinds, start reasons), the log's members from the log levels, and, in the namespace `Geppio.Ui`, the nodes of a tree from the vocabulary (`view::kind`) and the events of the interface from their table (`UI_EVENTS`); the other interfaces are typed by hand. A comment states only what the crate enforces, or says "enforced by the host". The file is tracked in the repository, refused by a test and by `xtask check repo` when it differs from what the crate renders, and rewritten by `cargo run --locked -p xtask -- bless`.

## Texts

The contract names its owner-visible texts by message id only (`geppio_plugin_api::messages`): each capability's display name and grant sentence, the shared feature, the acknowledgement of a protected exposure, the provenance of a folder plugin and the quotation of a purpose. The texts are in the catalogs of `geppio-i18n`; `xtask check i18n` requires every id the contract names in both.
