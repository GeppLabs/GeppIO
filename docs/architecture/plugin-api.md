# Plugin API

The contract between a plugin and GeppIO, version 1 of the manifest at API level `1.1`, defined by the crate `geppio-plugin-api` ([crates](crates.md)). The security model it serves is in [plugins](plugins.md). This crate is the contract only: it runs no plugin, stores no grant and shows nothing.

## Stability

What an author relies on becomes a public contract from the first release the owner marks as stable (until then, through the whole beta, it may still change without migration): the manifest, the capability vocabulary and its scopes, the methods with their params, results and error codes, the budgets as minimum guarantees, and the `geppio` global with its declaration file. The frames between a plugin instance and the host are not: the host ships the prelude that speaks them, so they change with the host build (`init.protocol`).

| Change | Within the major | Needs a new major |
| --- | --- | --- |
| A new capability, method, optional param, optional manifest field, locale, error code or deny reason, or a reserved name implemented | yes, tagged with the minor that adds it (`since`) | |
| A new member of a result; a higher default budget | yes | |
| Removing or renaming anything; a new meaning, type, default or error for an existing case; a field made required; a lower limit or budget | | yes: manifest `version: 2`, `api: "2.m"`, a kept reader of version 1 |

A plugin declares its level (`api: "1.m"`); a host that implements `1.H` reads it when `m ≤ H`, and the plugin then sees exactly the items of its minor and the earlier ones. **A name once reserved gets one answer from every host that reads the manifest:** below the minor that defined it, it is still refused as reserved, as an earlier host refuses it. An item that never was reserved is "not in this level" for a host that knows it, and unknown to an earlier one. `1.1` adds what a plugin contributes to the interface; it stays open while the interface contract is built ([what does not exist yet](plugins.md)). A change that closes a hole may narrow behaviour at any level; nothing ever widens authority without a new capability name.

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
| Name of a contribution | one segment; it is the plugin's own: a host is to hold it beside the plugin's identity and never join the two into one text | starts with `geppio` or `gepplabs` |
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

What a plugin adds to the interface is said in its manifest, so a host can list it without running any of the plugin's code. A contribution grants nothing by itself, and a widget or a panel appears only where the person places or opens it. A plugin's surfaces are built from components GeppIO draws, never from HTML or a web page; drawing freely inside its own area comes in a later minor. **Not in the contract yet:** the components, the format of the file a `view` names (only its path is checked) and the method that sets a bound value; `1.1` stays open for them.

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
- **`view`** is a data file, what the surface shows until the plugin draws. Two surfaces may name one file.
- **`bind`** names a value the plugin sets while it runs; `text` shows until there is one. The value keeps the rules of that text: the host refuses one that breaks them, and the last good one stays.
- **Icons** are named by meaning, a closed set (`Icon` in `src/geppio-plugin-api/src/icon.rs`): `add`, `archive`, `bell`, `chart`, `check`, `chevron-down`, `chevron-right`, `clipboard`, `close`, `code`, `copy`, `download`, `edit`, `file`, `folder`, `folder-open`, `git`, `grid`, `info`, `list`, `more`, `move`, `pin`, `refresh`, `search`, `settings`, `terminal`.

**Binding rules for hosts.** A contribution is listed, shown and drawn only while the capability of its kind is allowed, and goes at once when it no longer is; each draw is authorized by that capability, since `ui.surface`, which every plugin holds, would go on drawing in a panel the person refused. A widget may name a smallest size of one pixel, and the host raises it to its own least size: a surface nobody can see would keep its plugin awake.

**Reserved members**, refused as such at their place, before the typed record is read: in `contributes`, `apps`, `commands`, `keys`, `menus`, `notices`, `projects`, `settings`, `viewers`, `windows`; in a widget, `presence`, `presents`, `project`; in a panel, `badge`, `project`; in a status item, `command`, `priority`, `side`. **Reserved values**, refused as such when their member is read: a panel's places `main` and `window`; the icons `attach`, `chat`, `error`, `play`, `send`, `stop`, `warning`.

**A text table** is a file of its own, one per language: `{"kind": "geppio-plugin-texts", "version": 1, "texts": {"agents.title": "Agents"}}`, at most 64 KiB, 1,024 texts and 2,000 UTF-16 units a text, read by the strict rules. `en` is required. The `pt-BR` file may be left out, and the English texts are then shown; when it is there, both hold exactly the same keys, so a forgotten text is refused by its key instead of appearing in English in the middle of a Portuguese screen.

A table's texts are drawn inside the plugin's own area, so four things the display rules refuse are allowed: quotation marks, line feeds, spaces at the ends, and the joiners U+200C and U+200D with the variation selectors U+FE00 to U+FE0F, which several scripts and many emoji need. A text of nothing but those spaces, line feeds and joiners is refused as empty: a control labelled with it would have no name. A joiner between combining marks does not end their row. **What GeppIO's own screens show** (`Manifest::shown`) keeps every display rule: a title and a status text within 40 units that never name the host, a description within 120. A refusal of a table names the language and, for a text, its key: a key outside its grammar is never quoted.

The limits are in `src/geppio-plugin-api/src/limits.rs`.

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

An edge from a consumer to a provider's endpoint exists only when the provider exposes it, the consumer consumes it naming the provider's publisher and id, and the person granted that directed pair. Endpoint kinds are `command` (no data flows back, in either direction: its caller gets `null`, or `failed` without the provider's message), `service` and `event`; `slot` is reserved. Versions go from 1 to 255 and match exactly. A protected exposure is reached through an intermediary only when every plugin of the call's chain holds its own grant, for the session or until revoked; the chain is the host's, never sent by a plugin.

## Protocol

JSON frames, read strictly by one `Channel` per instance; only the channel builds the frame the broker acts on. A frame from an instance is at most 262,144 bytes, 40 levels and 65,536 values, with exactly the members of its type: an identity, chain or handle member ends the instance. Requests carry ids that follow one another from 1; a reply names a call the host issued; `started` or `startFailed` comes once, before any reply. A provider answers only a value, `failed` or `unavailable`. A frame that ends the instance leaves the channel dead: it reads nothing more. A request the plugin's level does not allow is refused with a reply: an unknown method (`invalid`/`method`), params other than the method's record (`invalid`/`params`, naming only a member the method defines), a value deeper than 32 levels, a value larger than 253,952 bytes as the host encodes it (`budgetExceeded`/`messageSize`). Every request counts toward the `rate` budget, a refused one included, and the broker answers `rate` before any other refusal.

**Every plugin value is sized as the host encodes it**, which can be longer than the plugin wrote it (a float written `1e15` becomes `1000000000000000.0`, an integer past 2^64 a float in exponent notation): a stored value, a call's input, an emitted payload, and a provider's result. A provider's result over 253,952 bytes does not end the provider: its caller's request is answered `budgetExceeded`/`messageSize` and receives no part of the value; the provider's call counts as answered and failed, and the provider observes nothing, since no frame acknowledges a reply. Every value a host frame carries is therefore within that size, and the largest host frame, with the longest names, fits 262,144 bytes. The answer to `storage.keys` is bounded the same way: no character of a key is escaped in JSON, so 1,024 keys of 128 bytes take 2 + 1,024 × 128 + 3 × 1,024 − 1 = 134,145 bytes.

**Texts a plugin sends** (a log line, the exception of a failed start, a provider's failure message) are its data, never the host's text: bounded, kept as written for structured storage, and shown to a person only escaped (a backslash doubled, every invisible character as `\u{…}`). A failure of the host's own (its storage) reaches a plugin as a code, `failure: "storage"`, never as text of the host.

| Method | Params | Needs |
| --- | --- | --- |
| `storage.get`, `storage.delete` | `{key}` | `storage` |
| `storage.set` | `{key, value}`, value not `null` | `storage` |
| `storage.keys` | `{}` | `storage` |
| `timer.set` | `{name, afterMs, everyMs?}`, 1,000 to 86,400,000 ms | `timer` |
| `timer.clear` | `{name}` | `timer` |
| `endpoints.call` | `{provider, kind, name, version, input, timeoutMs?}`, timeout 1 to 5,000 ms | a granted edge |
| `endpoints.emit` | `{name, version, payload}` | its own event exposure |

Error codes: `denied` (`notDeclared`, `noGrant`, `tier`, `trust`, `policy`, `chain`), `revoked`, `budgetExceeded` (`rate`, `messageSize`, `storage`, `timers`, `pendingRequests`, `pendingCalls`), `invalid` (`method`, `params`), `unavailable`, `timeout`, `cancelled` (the prelude's, never on the wire), `failed` (a provider's `message`, or the host's `failure`: `storage`, also while the host cannot read the plugin's kept data; the plugin goes on). A plugin's own data belongs to its installation and outlives its instances and the host's runs; uninstalling keeps it unless the person removes it ([data](data.md#a-plugins-own-data)). Plugin values are data: the host re-encodes them compactly with object members in the bytes' order of their keys.

Budgets, as minimum guarantees: memory 32 MiB (to 128 with `budget.memory`), 2,000 ms per delivery (to 10,000 with `budget.time`), a time share of 15,000 ms per minute, 60 requests per second with a burst of 120, own data 1 MiB in 1,024 keys, 16 timers, 64 pending requests of which 32 calls, a 5,000 ms call deadline. An instance's effective budgets lie from these defaults to their caps: nothing outside them is built or read.

## The environment of a plugin's code

A plugin's entry is one ES module, compiled by the host to bytecode and run once per instance. It has the language's standard built-ins except source compilation (`eval` and the `Function` family of constructors throw) and modules (an `import` never resolves: a static one does not compile, a dynamic one rejects), and the `geppio` global, frozen with every function in it, present before its code runs. `Date.now()` is the time of day in whole milliseconds, the same through every delivery of one pump of the host. `Math.random()` is seeded for each instance from the system's random generator but is not for secrets: it is a fast generator whose state its own outputs reveal. Stack traces cannot be hooked (`Error.prepareStackTrace` and `Error.stackTraceLimit` are fixed). There are no timers of the language's environment (`setTimeout`), no `performance`, and no file, network, process or environment access.

## Declaration file

`sdk/geppio-plugin.d.ts` declares the `geppio` global for authors. It is rendered from the crate's tables (`geppio_plugin_api::dts::render`): every union from its enum (locales, error codes, deny and invalid reasons, budgets, host failures, call kinds, start reasons) and the log's members from the log levels; the interfaces that hold them are typed by hand. A comment states only what the crate enforces, or says "enforced by the host". The file is tracked in the repository, refused by a test and by `xtask check repo` when it differs from what the crate renders, and rewritten by `cargo run --locked -p xtask -- bless`.

## Texts

The contract names its owner-visible texts by message id only (`geppio_plugin_api::messages`): each capability's display name and grant sentence, the shared feature, the acknowledgement of a protected exposure, the provenance of a folder plugin and the quotation of a purpose. The texts are in the catalogs of `geppio-i18n`; `xtask check i18n` requires every id the contract names in both.
