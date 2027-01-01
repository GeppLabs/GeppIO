# Stored data

The application keeps its data in `%APPDATA%\GeppLabs\GeppIO` and uses no other folder. If that folder or its `GeppLabs` folder is a link, a junction or another reparse point, the application runs without persistence. The folder's layout (the file names below) and each file's size limit are defined once, in `src/geppio-fs/src/profile/layout.rs` and `src/geppio-fs/src/limits.rs`.

This page is the reference of every file the application stores or exchanges. Each format becomes a contract from the first release the owner marks as stable (until then, through the whole beta, a format may still change without migration): from then on, a reader of a later build reads it, or migrates it ([Changing a format](#changing-a-format)).

| File | Kind | Version | Where | Read up to |
| --- | --- | --- | --- | --- |
| `workbench.json` | `geppio-workbench` | 1 | the data folder | 64 KiB |
| `preferences.json` | `geppio-preferences` | 1 | the data folder | 64 KiB |
| `workspace-session.json` | `geppio-workspace-session` | 1 | the data folder | 512 KiB |
| `projects.json` | `geppio-projects` | 2 | the data folder | 4 MiB |
| `draft-recovery` | `geppio-draft-recovery` (its header) | 1 | the data folder | 16 KiB of header, 8 MiB of drafts |
| `plugin-grants.json` | `geppio-plugin-grants` | 2 | the data folder (written only while plugins run, and nothing installs one yet) | 3 MiB |
| `plugin-data/<64 hex>.json` | `geppio-plugin-data` | 1 | the data folder's `plugin-data` folder, one per plugin installation (written only while plugins run, and nothing installs one yet) | 1,064,960 bytes (1 MiB + 16 KiB) |
| `*.geppio-layout.json` | `geppio-layout` | 1 | wherever a person keeps it | 64 KiB |
| `.geppio/tools.json` | `geppio-project-reports` | 1 | a project's folder | 64 KiB |
| `geppio-plugin.json` | `geppio-plugin` | 1 | a plugin's folder (exchanged; read by nothing yet) | 64 KiB |
| a text table, named by the plugin's manifest | `geppio-plugin-texts` | 1 | a plugin's folder (exchanged; read by nothing yet) | 64 KiB |
| a view, named by the plugin's manifest | `geppio-plugin-view` | 1 | a plugin's folder (exchanged; read by nothing yet) | 256 KiB |

The plugin manifest, its text tables and its views are the plugin contract's files, documented field by field in [plugin API](plugin-api.md); the manifest adds `api`, the API level, to the envelope, and that level says which nodes a view may hold.

## Common rules

Every file, or the header of a binary file, is one JSON object in UTF-8 with the fields `kind`, the name of its format, and `version`, an integer; a writer puts them first. A reader (the crate `geppio-format`, which the model names `stored`) checks, in order:

1. the size, against the format's limit;
2. the syntax: one JSON value, no object repeating a key (`"a"` and `"\u0061"` are the same key), at most 64 levels of arrays and objects and, for a format that has such a limit ([the projects](#the-projects)), at most its number of values. The value read is built by the same walk of the text that checks it, so every key is an ordinary key: none has a meaning of its own in the JSON library, and nothing deeper than the limit is ever parsed;
3. the envelope: another `kind` is "another kind of file"; a `version` other than the one this build reads, or none, is "unsupported version";
4. the record of that version: a missing field, a field it does not know, a value of another type, or a value in another form than the one the record writes (an array for an object) is "malformed".

A record is read only from a document that passed the first three steps, as it passed them: the reader's document types cannot be built or changed elsewhere. A record never holds a value type of the JSON library, whose own value deserializer would parse text again on its own terms; a record that holds any JSON holds a `Plain`, read by the same walk and written with object members sorted by their keys. Whether a format is read strictly or leniently belongs to its definition (`Format` or `LenientFormat`), not to the call. A description of a malformed file can quote it (a field's name, a value): it is cut to 160 bytes and every character outside printable ASCII is escaped, and the application shows a fixed message instead.

Then the format checks its own ranges and cross-references, listed below. Integral values are integers; geometry is in CSS pixels, written as JSON numbers that read back to the same value. A file is written as compact JSON, fields in a fixed order, so writing what was read gives the same bytes; a number that is not finite is never written.

A file the application cannot read is kept untouched and reported; it is never replaced by an empty one. A link, junction or hard link in place of a stored file is never read or written through. Writes go to a staging file created new in the same folder, are flushed and read back, renamed over the target through the staging file's own handle and read back again (`src/geppio-fs/src/atomic/`), so a crash leaves the old or the new file. A file whose witness (identity, attributes, change time, size) differs from the one read blocks the write; the check comes just before the rename, not with it, and it relies on the change time and the size, so a change in that gap or a same-size rewrite within one tick of the change time goes unnoticed. The layout and the remembered project are not blocked by a change of the witness alone when the content is still the one read.

Every write to the data folder runs on one background thread, the writer (`src/geppio-fs/src/writer/`), never on the interface's. The preferences and the layout changes saved as they happen (the active bar, a region shown, hidden or resized, a pair divider, a presentation) are handed over and written in the background: a newer content for the same file replaces one still waiting (in that one's place in the queue), and a write that fails shows the message the same write showed before ("Preferência alterada somente nesta sessão.", or the layout's "Não foi possível salvar" and conflict messages) after the change was shown as saved. The layout saves the user asks for (Save, Save and finish, the compositions' saves, the bar form, archiving, restoring, moving or deleting a bar) wait for their write on the interface's thread, at most 1 second: a conflict or a failure shows its message and leaves Edit open with its draft, and past the second the save is reported as failed. That bounded wait is a compromise of this version: a save still queued then is cancelled and never written, but one already started runs to its end, so the file may then hold the document reported as not saved; the next save replaces it. The layout is read from disk once, at startup; a later change by another program is found by the write, which then refuses to write over it; a file that cannot be read again is a failure, and one that is gone is written again. The preferences are written while the file is the one the save read: a file the preferences do not read is set aside first, a file that cannot be read fails the save, and a file changed meanwhile is read once more. The remembered project, the list of projects and the copies of drafts wait for their writes, from threads off the interface's. Closing the window and quitting wait at most 2 seconds, for the plugins' thread to end (half of it at most) and then for what is queued; past that the process ends, each file holding its old or its new content. The next start removes only the unique staging files left (`.geppio-staged-<16 hex>.tmp`, at most 16 at a time); the remembered project's fixed staging file (`.workspace-session.tmp`) is never removed by it, and while one is left it still blocks the remembered project's writes until the user forgets the project ("Esquecer recuperação local").

Stored files hold ids, never text in an interface language ([text](../development/text.md)): the name of a bar the person did not name is the id of its default name (`bars.default_tools`), a document's language is a language id. Names a person typed (bars, compositions, files) are stored as written.

## The workbench document

`workbench.json` holds the layout and its organization. Records in `src/geppio-core/src/workbench/records.rs`, checks in `codec.rs`. The file is read up to its limit and no further: a larger one is not read; the layout opens in recovery and the file stays as it is until the person saves a preview, which replaces it only while it is still the file found.

```json
{
  "kind": "geppio-workbench",
  "version": 1,
  "layout": {
    "reference": {
      "main": {"width": 1567.0, "height": 774.0},
      "sidebar": {"width": 253.0, "height": 950.0},
      "bottom": {"width": 1543.0, "height": 147.0}
    },
    "placements": [
      {"id": "host:file-editor:view:main", "region": "main", "x": 0.0, "y": 0.0, "width": 640.0, "height": 480.0,
       "preferred": {"width": 640.0, "height": 480.0}}
    ]
  },
  "organization": {
    "views": [{"id": "host:file-editor:view:main", "type": "host:file-editor"}],
    "bars": [
      {"id": "home", "name": "bars.default_tools", "userNamed": false, "icon": "home", "archived": false,
       "members": [], "positions": []}
    ],
    "activeBar": "home",
    "compositions": [],
    "favorites": ["system:default", "system:focus", "system:balanced"],
    "defaultComposition": "system:default",
    "chrome": {"sidebar": {"visible": true, "size": 283.0}, "bottom": {"visible": true, "size": 167.0}},
    "presentations": []
  }
}
```

| Field | Holds |
| --- | --- |
| `layout.reference` | the inner size of each region the placements were recorded at: positive, at most 100,000 |
| `layout.placements[]` | `id` (a view), `region` (`main`, `sidebar` or `bottom`), `x`, `y`, `width`, `height`, `preferred` `{width, height}`; at most 16; within the type's limits in that region (each size at most 4,096) and the reference size; a Sidebar placement at `x` 0 as wide as the Sidebar, a Bottom one at `y` 0 as tall as the Bottom; clear of its neighbours (Sidebar placements per bar). The placement of a view shown as a docked or overlay panel keeps its Normal geometry, checked alone. |
| `organization.views[]` | `id` and `type`, the id of a widget type; the id is the type's own or starts with `<type>:view:`; at most 16, those without a placement too. The rules of a type that nobody contributes: [widgets of somebody who is away](#widgets-of-somebody-who-is-away) |
| `organization.bars[]` | `id`, `name` (not blank, at most 100 characters), `userNamed`, `icon` (one of the bar icons), `archived`, `members` (widget types that may go in the Sidebar, each in the Sidebar) and `positions` (`[{type, y}]`, one per member at most, `y` within 0 to 100,000). The first bar is Home and is active; at most 101 bars, 14 of them active besides Home. |
| `organization.activeBar` | an active bar's id |
| `organization.compositions[]` | at most 100: `id` (`composition:…`), `name` and either `saved` or `portable` (below) |
| `organization.favorites` | at most 9 ids, each a built-in composition (`system:default`, `system:focus`, `system:balanced`) or a saved one |
| `organization.defaultComposition` | a favorite, or `null` |
| `organization.chrome` | `sidebar` and `bottom`, each `visible` and `size` (the Sidebar 180 to 430, the Bottom 125 to 250) |
| `organization.presentations[]` | `view`, `presentation` (`normal`, `docked` or `overlay`, one the type offers), `open`, `anchor` (`top`, `bottom`, `left`, `right`, or `null`; required when docked, `null` when normal), `preferred` `{width, height}` (at least 240 × 220, at most 4,096) and `position` `{x, y}` (0 to 100,000); one per view; active panels in Main do not share an edge |
| `organization.groups` | optional: tab groups `[{id, frame, members, active}]`; `id` is `group:<uuid>`; 2 to 16 members whose types join groups, none in two groups; the frame's type hosts groups |
| `organization.compositionOrder` | optional: the library's order, at most 103 known composition ids |

A saved composition (`saved`) holds `mode` (`format` or `format-widgets`), `scopes` (up to two of `main` and `bottom`, distinct), `reference`, `placements` and `views` (as above, in its scopes only; a `format` has none), `format` (slots `{id, region, x, y, width, height}` inside the reference, not overlapping), and optionally `chrome` (`sidebar` and `bottom`, each with `visible` or `size` or both) and `groups`. An imported recipe (`portable`) is a whole composition file, version 1, as below.

### Widgets of somebody who is away

A layout opens, and keeps every widget where it is, when nobody contributes the type of one now: its plugin was removed or is not loaded yet, or a later GeppIO has it (`registry.rs` and `widgets.rs` in `src/geppio-core/src/workbench/`). The file records nothing about it but its `type`.

- The type of a plugin's widget is `plugin:<32 hexadecimal digits>:<name>`. One function makes it, from the plugin's whole identity and the name of the contribution (`geppio_app_core::contributor`). It is compared, never read back into an identity, never decides authority, and is never logged or shown as a text. The id of the element that stands in the widget's place has it, as every such id has its view's, and assistive technology can read that. No composition saved on this computer is exported with it; one that came from a file is exported as it came, with whatever types its file named.
- A type that is not GeppIO's own is read by the same rules with its contributor there or away: one view in one region, each size 180 × 105 to 4,096, no entry in `presentations` (a widget that was a panel once has one), no tab group. A plugin that asks for a smaller least size gets 180 × 105. What else it asks for beyond these rules is refused when it registers; what it asks for within them (a larger least size, fewer regions) counts for a new place or size, never for the file. Two ids, of views or of types, that differ only in punctuation or in the case of letters are refused when nobody contributes the type of one of them.
- A widget whose type nobody contributes moves and changes size only in the regions where a kept document has it. One of a later GeppIO gets no smaller than it is, so that the later version still opens the file. Its width in the Sidebar and its height in the Bottom are those of the region, so there it follows the region down to 180 and 105; a later version whose type asks for more in that region then refuses the file.
- A widget whose type is not GeppIO's own leaves no place behind, with its contributor there or away. Removed, its view leaves the file with it at the next save. One of the Sidebar leaves with that save too once no bar has it, in use or archived, since only a bar shows it. The height that it had there is lost: put in a bar again when its contributor is back, it has that of its type. The place of one of GeppIO's own stays in the file, for the next bar that gets it.
- The 16 views are counted as the file has them. Once it is open, a view without a place counts only when its type is GeppIO's own. A composition is applied without counting the views whose place it takes, with the same exception.
- A saved composition keeps to the same rules: a plugin's widget goes back to the region and the size that were saved, though its plugin may ask for more now, or no longer for that region.
- The types change as a whole, when a contributor comes, leaves or changes, and never in the middle of an act: while the person drags a widget, a tile of the catalog or a divider, it is refused, and whoever brought it brings it again when the act ends.
- GeppIO's own types keep their declared limits as conditions of the file.

## Preferences

`preferences.json` holds the interface preferences (`src/geppio/src/prefs.rs`).

```json
{"kind":"geppio-preferences","version":1,"theme":"dark","locale":"auto","snapCenter":true,"horizontalExpansion":false,"projectName":"","zoom":100}
```

| Field | Holds |
| --- | --- |
| `theme` | `light` or `dark` |
| `locale` | `auto`, `pt-BR` or `en` |
| `snapCenter`, `horizontalExpansion` | booleans |
| `projectName` | the layout's display name (at most 60 characters, no hidden characters), or empty |
| `zoom` | the interface scale in percent, an integer from 50 to 300 in steps of 10; any other number is 100 |
| `pinnedApps` | the app ids pinned in the switcher; absent until the person chose |

Preferences are read leniently within their version: a field this version does not know is ignored and not written back, a value out of range falls back to its default. A file of another kind or version, that is not JSON or that exists but cannot be opened, is moved aside as `preferences.unrecognized-<ms>.json` before the next write; a link or a hard-linked file there is neither read nor moved, and the preferences are then not saved. Region sizes and visibility are not preferences: they live in the workbench document's `chrome`.

## The remembered project

`workspace-session.json` holds the project folder the application reopens and its open files (`src/geppio-core/src/workspace.rs`). The version is in the file, not in its name.

```json
{"kind":"geppio-workspace-session","version":1,"remember":true,
 "project":{"path":"C:\\Projetos\\app","chain":"7:3:3000/7:2:2000/7:1:1000"},
 "files":[{"names":["src","a.ts"],"hash":"0123…cdef","dirty":false,"language":"typescript",
           "selection":{"start":4,"end":12,"top":120,"left":0}}],
 "active":0,
 "arrangement":{"split":false,"active":0,"sides":[[0],[]],"selected":[0,null],"pinned":[]}}
```

| Field | Holds |
| --- | --- |
| `remember` | the preference to remember the project |
| `project` | `null`, or `path` (an absolute, normalized drive path of at most 8,192 UTF-16 units, no control characters) and `chain` (the identities of the folders, the project's own first and the drive's last, joined by `/`: 1 to 65,536 characters among digits, `:`, `/` and `-`) |
| `files[]` | at most 8: `names` (1 to 32 names below the project, each one a name the Explorer shows as it exists (`geppio_fs::name::shown`), none `.git`), `hash` (lowercase SHA-256 of the confirmed bytes), `dirty`, `language` (`plain-text`, `json`, `typescript`, `javascript`, `markdown`, `css`, `html` or `null`), `selection` |
| `files[].selection` | `start` and `end`: the primary selection's anchor and head as offsets in characters (Unicode scalar values) from the start of the text, at most 1,048,576; `top` and `left`: the scroll in whole pixels, at most 10,000,000 |
| `active` | the index of the active file, or `null` |
| `arrangement` | optional, only with a project: the editor groups over file indices: `split`, `active` (0 or 1), `sides` (two lists of distinct indices, every file in one), `selected` (each group's selected index among its tabs, `null` for an empty group) and `pinned` |

Without the preference or a project nothing else is remembered; no two files have the same case-folded names. A folder's identity is the volume's 32-bit serial number and the object's 64-bit file index; the 128-bit identity the system also offers may come in a later version ([security](security.md)).

## The projects

`projects.json` holds the projects GeppIO knows, in the order they were added (`src/geppio-core/src/projects/`): which folder each one is, who created it, who may see it and whether the person trusts it. The application registers in it each folder that the person opens (`src/geppio/src/projects_fs.rs`). The window "Projects" shows it, and there the person decides about each project (`src/geppio/src/projects_view.rs`). Each plugin that is to run is given its own part of it ([Projects](plugins.md#projects)); the keys it knows them by are in no file of GeppIO's.

```json
{"kind":"geppio-projects","version":2,"projects":[
 {"id":"3f0c2b9e-7a41-4d8b-9c55-0e6a1f2d8b77","name":"Shop",
  "folders":[{"path":"C:\\Projetos\\app","chain":"7:3:3000/7:2:2000/7:1:1000"}],
  "creator":{"app":"geppio-code"},"visibility":"core","trust":"restricted",
  "created":1766275200000,"opened":1766361600000}]}
```

| Field | Holds |
| --- | --- |
| `projects[]` | at most 256; no two with one `id` or one folder |
| `id` | a random UUID (version 4, lowercase), given when the project enters the list, never changed and never made from the folder; a project that leaves the list takes it along |
| `name` | the name the person gave it, as written: 1 to 255 UTF-16 units, without the characters U+0000 to U+001F and U+007F. The controls from U+0080 to U+009F and the marks of a text's direction are accepted, so a view makes the name safe to display. Left out until they give one, and the project is then called by its folder's name (a drive's is `C:`) |
| `folders[]` | exactly one in this version: `path` (an absolute, normalized drive path of at most 1,024 UTF-16 units, each folder of it with a name the Explorer shows as it exists (`geppio_fs::name::shown`)) and `chain` (one identity for each folder of the path, the project's own first and the drive's last, at most 64, joined by `/`; each is `volume:index:creation`, three numbers of 64 bits in decimal, without leading zeros; all of one volume, which has a serial number; the project's own folder, also when it is a drive, and each folder between it and its drive with an index, which 0 and 18446744073709551615 are not) |
| `creator` | `{"app":"geppio-code"}`, or `{"plugin":…}` with an installation: `publisher` (`local`, `key:` and 64 hexadecimal digits, or `official` for a plugin that GeppIO publishes, whose `id` starts with `gepplabs.`), `id` (3 to 64 lowercase letters, digits, `.` and `-`) and `installation` (32 hexadecimal digits), the digits in lowercase. The form of `id` is looser than the [plugin contract](plugin-api.md)'s, which the model does not know: every id of the contract has it. One `installation` with two plugins is refused, in the whole file |
| `visibility` | who sees it besides the core: `core` (nobody), `creator` (the plugin installation that created it; refused when an app did), `all` (every plugin), or `{"plugins":[…]}` (1 to 16 installations, each once, and no other) |
| `trust` | `restricted` or `trusted` |
| `created` | when it entered the list, in milliseconds since 1970-01-01 UTC, at most 2^53 − 1 |
| `opened` | when the person last opened its folder, as `created`; left out while they never did. A plugin that registers the folder does not move it, and a clock set back does not either |

Version 1 had the same fields and no `official` publisher. It is read too, with the trust it holds, and the next change writes version 2.

The file holds at most 24,000 values, counted as the common rules count them. The largest list, every project at every bound, has 20,740 and is 2.8 MiB (a test builds it).

A project is known by its folder's own identity, the first of the chain, never by its path: a folder moved or renamed on its drive is the same project. A folder that is not in the list is a new project, restricted, also at the path of a listed one; a listed folder that is renamed into the path of another keeps what the person decided about it. The trust the person gave stays while the folders above the project's are the same ones, whatever their names; opened inside others, the project is restricted again.

An entry is a record of what was seen and never a permission: whoever uses one inspects the folder again and compares, the whole chain where trust counts.

Besides what the person removes, their own folders leave the list only when they open another one, and only those they decided nothing about and do not have open: the one whose path another folder has now, or, with 256 listed, the one opened longest ago. When none may leave, the folder opens, works and is not listed. A plugin's registration takes nothing out, and plugins create at most 128 of the 256; a file with more is read.

**When it is read and written.** A folder is registered each time a window opens it, a restoration of the remembered project included, once the Explorer has it and off the interface's thread. The path is inspected again first, and nothing is registered when another folder is there by then. One job on the writer's thread reads the file, makes the change and, when there is one, writes it over the file it read. When another running copy of GeppIO changed the file meanwhile, or it cannot be read or written at the moment, all of it is done again: the file is read 4 times at most, and once more after each look at an old path. What another copy writes between the last check and the replacement of the file is lost, so two copies can undo each other's last write. The moment of the last opening is in the file, so each opening writes it. What could not be written is known for the run and goes to the file with the next folder that opens, unless the file has a later opening or trusts the folder at another path. Before the first folder of a run the file is not read, unless the window "Projects" opens or a plugin is to run: then it is read once for what the plugins see, off the interface's thread, and written only to take out of `visibility` a plugin that is not installed any more.

**What the person decides** (`src/geppio/src/projects_fs/decisions.rs`). What gives, a trust or that somebody sees the project, counts once the file has it, but for an answer that goes to no file (below), which counts once it was given. The folder is inspected and held open before the person is asked, and inspected again as they answer: nothing is given when it is not the one that was shown, inside the same folders and at the same path, nor when something was decided about the project, or its trust ended, since the question showed. Whoever sees the project no more by an answer stops seeing it at once, whatever comes of the rest. When nobody can tell whether an answer was written, it counts as not given, and the next write takes it out of the file. What takes away, "Stop trusting", "Stop sharing" and "Remove from the list", counts at once for this run and for its plugins, then goes to the file. A project that a window has open does not leave the list. The window "Projects" reads the file as it opens, and writes what an earlier change left unsaved. When it cannot read it at the moment, it says so and shows the list that was known before.

**An answer that lasts until GeppIO closes.** The file gets an answer only for a folder on a drive of this computer with NTFS, whose file numbers stay with a folder for good, and while "Remember project and saved tabs" is on. Any other answer is in no file: it holds while GeppIO runs and has the folder open, shared for reading, writing and deleting. Until then, or until the trust ends, Windows cannot eject the drive or rename a folder above that one. It becomes an answer for good only when "Trust this folder?" is asked again and answered, as it is once that preference is on. As the file never had the answer, another running copy that stops trusting the folder does not end it here; one that takes the project out of the list does. A new list, begun because the file cannot be read, does.

**"Remember project and saved tabs" off.** The folder is known for the run, and an opening writes nothing, neither its own path and moment nor what waited to be written. What the file has already stays; a trust that ended, a sharing that was taken back and a removed project are still written to it, and a plugin that is not installed any more still goes out of it. Each job that may write reads the preference again from the remembered session's file, so one that is turned off after the folder opened counts, here or in another running copy. It counts as off when that file cannot be read, and when this copy of GeppIO could not save the session. What another copy turns off between that reading and the write comes too late.

**A file that cannot be read** (damaged, of a newer version, past its limit, a link, a second name of another file, or one that the system refuses at every reading) is kept and never written over. There is no list then: nothing is shared and nothing is trusted, folders open and work all the same, and an entry in the bell says so once until it is solved, from the first folder that opens on, or the window "Projects". The window "Projects" offers to start a new list; the old file then stays beside it as `projects.unrecognized-<ms>.json`.

**A trusted project found at another path** in the same folders has the path it had looked at before anything is saved. Inside other folders its trust ends at once. The folders are asked from the drive down, and no link is followed. The same folder still there means that the drive was copied, and the trust ends. It ends too at a link, and when the drive fails or gives no answer in 15 seconds. Nothing there (a drive's letter that is no more included), or another folder, ends no trust. One look is made at a time: a trusted project found elsewhere while a drive still owes an answer is not registered, and the next opening looks. Until its old path was looked at, the trust of a folder is not decided, which counts as no.

**What ended stays ended** for the whole run, whatever is written or read after it: a trust, a sharing and a project that was removed. When it could not be saved, an entry in the bell says so once until it is solved, the project's row says it too (one that left the list has none), and it is written with the next folder that opens or as the window "Projects" opens. If GeppIO closes before that, what the file still says holds again. So a window that closes waits, 5 seconds at most, for what the file is about to get. When the file still gives by then what was taken away, or did so already with nothing more to be written, a message of its own says that before the window goes, after the one about the session if that was not saved either. A folder that is only slow to be registered takes nothing away, and nobody is told.

What an identity cannot do:

- A folder on a drive that does not tell its folders apart (no serial number, no index), such a drive itself, and a folder past the bounds above (a path of more than 1,024 units, more than 64 levels) open and work, and are not listed.
- A copy of a whole disk repeats the identities, so a folder and its copy there are one project. The copy, opened while the original is at the path of the list, ends the trust; opened without the original, it has it.
- FAT and exFAT make a folder's index from its place, and that of ReFS is not promised to be unique. There a folder may come back as a new, restricted project, and a new folder may, rarely, have the identity of a deleted one, trust included. So an answer about a folder there lasts only until GeppIO closes.
- Paths are compared without regard to letter case. Where a folder tells letter cases apart, opening its `Proj` can take the undecided `proj` out of the list: no decision is lost, only the id.

The file holds absolute paths and the moments of their opening, which are personal data. One module of the application names it (`xtask check policy`), so no plugin reads it, and no error, log or automation state holds a piece of it; the elements on screen, which the automation channel reads, have what the person sees of it.

## Draft recovery

`draft-recovery` holds copies of unsaved drafts (`src/geppio-core/src/document/recovery/codec.rs`): a 4-byte big-endian header length, the JSON header, then each copy's UTF-8 text in order. Writes rotate through `draft-recovery.tmp` and keep the last good file as `draft-recovery.previous`.

```json
{"kind":"geppio-draft-recovery","version":1,"enabled":true,
 "records":[{"key":"<document id>","revision":"<revision id>",
             "name":"a.txt","bom":false,"length":6,"hash":"<SHA-256 of the 6 bytes>"}]}
```

| Field | Holds |
| --- | --- |
| `enabled` | whether recovery is on; a disabled file holds no copies |
| `records[]` | at most 8: `key` (the copy's lowercase UUID v4, unique), `revision` (a UUID v4 per content), `name` (a name recorded by the rule this format was published with, `geppio_fs::name::recorded`), `bom` (the text had a byte-order mark), `length` (bytes of its text) and `hash` (its lowercase SHA-256) |

A copy is at most 1 MiB with its mark and the copies 8 MiB together; the header is at most 16 KiB; the texts follow exactly, with no trailing bytes. A header of another kind or version makes the file unreadable: it is kept and reported.

## Plugin grants

`plugin-grants.json` holds the grants the person gave plugins until revoked and the plugin installations whose advanced mode is on (`src/geppio-plugin-host/src/grants_file/`; what grants mean is in [plugins](plugins.md#grants)). Grants given once or for the session are never stored. No plugin can read it. The application reads it as it starts the plugins, and takes out of it for good what its policy of the moment lets nobody give ([plugins](plugins.md#time-and-the-plugins-thread)); without a plugin that is enabled it neither reads nor writes it, and nothing installs one yet.

```json
{"kind":"geppio-plugin-grants","version":2,
 "advanced":[{"publisher":"local","id":"acme.reader","installation":"0101…01"}],
 "capabilities":[{"holder":{"publisher":"local","id":"acme.reader","installation":"0101…01"},
   "name":"budget.memory","scope":{"memoryMiB":48},"purpose":{"en":"Keeps a day of samples in memory."},
   "source":"person","given":1765000000000,"used":1765000000000,"waiting":false}],
 "edges":[{"holder":{"publisher":"local","id":"acme.reader","installation":"0101…01"},
   "provider":{"publisher":"local","id":"acme.store","installation":"0202…02"},
   "kind":"service","name":"store.get","version":1,"protected":false,
   "purpose":{"en":"Reads notes to show them."},"exposurePurpose":{"en":"Reads a stored note."},
   "source":"person","given":1765000000000,"used":1765000000000,"waiting":false}],
 "programs":[{"holder":{"publisher":"official","id":"gepplabs.agents","installation":"0303…03"},
   "program":{"name":"tool","purpose":{"en":"Answers you."},"set":[["NO_COLOR","1"]]},
   "path":"C:\\Tools\\tool.exe","shape":"file",
   "files":[{"part":"program","path":"C:\\Tools\\tool.exe","identity":"7:11:1330000000",
     "size":2048,"changed":"1330000001","sha256":"abab…ab","signer":{"name":"Acme","subject":"cdcd…cd"}}],
   "given":1765000000000,"used":1765000000000,"waiting":false}],
 "folders":[]}
```

| Field | Holds |
| --- | --- |
| an installation (`holder`, `provider`, each of `advanced[]`) | `publisher` (`local`, or `key:` and 64 lowercase hexadecimal digits; or `official`, only with an id of GeppIO's own table, which has none yet), `id` (a plugin id, [plugin API](plugin-api.md#identifiers)) and `installation` (the id the host gave that installation: 32 lowercase hexadecimal digits); one installation id names one plugin in the whole file |
| `advanced[]` | at most 256 installations whose advanced mode is on, each once |
| `capabilities[]` | `holder`, `name` (a capability of tier 1 to 3 that is allowed as a whole: `programs.run`, a built-in, reserved, never or unknown name is refused), `scope` (present exactly when the capability has one, by its grammar, as the person saw it), `purpose` (the purpose the person saw, `{"en", "pt-BR"?}` under the display rules), `source`, `given`, `used` and `waiting`; one per holder and capability; an advanced (tier 3) grant only for a holder in `advanced` |
| `edges[]` | `holder` (the consumer) and `provider` (another plugin's installation), the endpoint (`kind`: `command`, `service` or `event`; `name`; `version`, 1 to 255), `protected` (whether the endpoint was protected when the person approved the grant), `purpose` (the consumer's) and `exposurePurpose` (the provider's) as the person saw them, `source`, `given`, `used` and `waiting`; one per holder, provider and endpoint |
| `programs[]` | at most 64, each of an official `holder` in `advanced`: `program` as its manifest asks for it (the name, the purpose and the variables, [plugin API](plugin-api.md#capabilities)); its place (`path`: the final path of the last of `files`; for a `link`, another path) and how it is installed (`shape`: `file`, `link`, `script`, `starter`); the `files` that take part, by the shape and in their order (`part`: `program`, `script`, `batch`), each with its final path, its identity, its size (at most 1 GiB), when it changed (a decimal text, in the system's 100 ns), its SHA-256 and who signed it, if anybody; `given`, `used` and `waiting`; one per holder and name |
| `folders[]` | at most 64, each of an official `holder` in `advanced`: `name`, `purpose`, `path`, `identity`, `files` (1 to 8 names, each with one `*` at most), `depth` (0 to 8), `given`, `used` and `waiting`; one per holder and name. Nothing gives one yet, and a load drops them |
| a `path` and an `identity` of those two | an absolute, normalized path below a drive, at most 259 UTF-16 units; `volume:index:creation`, three numbers of 64 bits in decimal, not all zero |
| `source` | who gave a capability or an edge: `person`; `assembly` is reserved and refused, like any other value |
| `given`, `used` | milliseconds since 1970-01-01 UTC, at most 2^53 − 1: when the grant was given and last used; a use is written once it moved a day from the last one written; a time later than the moment of a load is read as that moment ([plugins](plugins.md#grants)) |
| `waiting` | the grant counts as not given until the person confirms it (a program or a folder: until a new question allows it): an update changed a purpose the person saw, or a load found its item no longer declared, a purpose changed or the endpoint no longer protected |

Version 1 had no programs and no folders, and is not read: no plugin was ever installed with it. At most 1,024 capabilities and edges together; the largest file, every list full and every id, name, path and purpose at its longest, fits the 3 MiB limit (a test builds it). A program with a variable that is refused now, since that list grows, is left out by itself, and the person is asked about it again. A file that breaks any other rule is unreadable as a whole: no grant in it counts, it is kept untouched and it is never written over; a write reads its own bytes back by these rules first and is refused if they break one. A load keeps only the grants and advanced modes of the plugins that were installed before the start, one whose files cannot be read now included; what it leaves out is taken out of the file as the host starts ([plugins](plugins.md#grants)).

Two things follow from this. A permission that was taken back, or that was answered as not saved, does not count, but it can count at the next start if the file has it then: the disk refused the write until GeppIO closed, a write that had begun ended after the wait and GeppIO crashed before the next one, or another GeppIO that runs changed the file meanwhile, which this one then never writes over. The write that failed is told. And an id that leaves GeppIO's own table makes a file that names it unreadable, with the permissions of every plugin in it: whoever takes one out of the table first finds a way for those entries.

## A plugin's own data

`plugin-data/<name>.json` holds the data one plugin installation keeps with `geppio.storage` (`src/geppio-plugin-host/src/data_file/`; what a plugin may keep is in [plugin API](plugin-api.md#protocol)). Only a plugin that runs has one, and nothing installs one yet.

```json
{"kind":"geppio-plugin-data","version":1,
 "owner":{"publisher":"local","id":"acme.notes","installation":"0101…01"},
 "values":{"count":3,"notes":{"a":"olá","b":[1,2.5,null]}}}
```

| Field | Holds |
| --- | --- |
| `owner` | the installation the data belongs to: `publisher` (`local`, or `key:` and 64 lowercase hexadecimal digits), `id` (a plugin id) and `installation` (32 lowercase hexadecimal digits). A file whose owner is not the installation reading it is unreadable for it |
| `values` | the plugin's keys (each a storage key: 1 to 128 bytes of UTF-8, no control character, no `"` or `\`) with their values (any JSON within 32 levels and 65,536 bytes as the host writes it). At most 1,024 keys and 1,048,576 bytes of keys and values as the host writes them; a key with a meaning elsewhere (the JSON library's markers, `__proto__`) is an ordinary key |

The file's **name** is derived from the installation's identity only: the SHA-256 of `geppio-plugin-data`, the publisher, the plugin id and the installation id, each followed by a NUL byte, in 64 lowercase hexadecimal digits, then `.json` (`geppio_fs::profile::plugin_data_name`). No text a plugin chose reaches the name, which is valid on every system, never shared by two identities, and holds no letter a file system could fold.

**Reading.** The file is read when the installation's first instance of the host's run starts, by the strict rules above and then the owner, each key, each value and the budget: at most 1,064,960 bytes, once per installation per run when the read succeeds, on the plugins' thread (possibly inside a pump, when a call starts the plugin as its provider; outside the plugin's time share). A plugin's requests never read the disk. A file that breaks any rule is unreadable as a whole for the run: kept as it is, never written over, the plugin's storage answering `failed` with the host's storage code, the problem (with its cause: size, not a plain file, kind, version, form, owner, key, value, quota) reported to the host once; a later start in the same run reports nothing new. A read the system failed is tried again at a later start, 1 s after the failure is seen, then with twice the delay each time, at most a minute, so starts another plugin causes cannot make the host read again and again.

**Writing.** Changes are kept in memory, the plugin's data, and a file whose values changed is handed to the writer at the host's tick, at most once every 5 seconds, and at most once every 30 seconds while its data is above 128 KiB, counted on the monotonic clock from its last hand-over, or from when it was last found to hold the values already (`HANDOVER_MS`, `LARGE_HANDOVER_MS`, `LARGE_BYTES` in `src/geppio-plugin-host/src/data_file/store.rs`): the first change after a quiet period goes at the next tick, and the values are encoded and checked only when a hand-over is due. A value set to what it was is no change. So a plugin that changes its data at every tick costs one write per interval, and if the process dies, the changes of a plugin's last 5 or 30 seconds can be lost; a normal exit loses only what the disk then refuses, since the host hands over every file with changes not on disk as it is dropped, whatever the delays, and the application flushes the writer after it, within the time an exit has ([plugins](plugins.md#time-and-the-plugins-thread)). Each file has one coalesced job at a time; a hand-over is skipped only when the file holds, or the job already handed over will leave, the same content. The job replaces the file atomically while it is still the one last read or written (another content is never written over). A write that failed in a way that may pass is handed over again 1 s after the failure is seen, then with twice the delay each time, at most a minute.

**Removing.** Uninstalling keeps the file unless the person asks to remove it; the same plugin installed again with the same installation id finds it, and no other installation ever does. Only an uninstall that removes the data deletes a file: a job handed over before that removal does nothing once it is asked, and one handed over after it removes the file first. An update that changes the plugin's identity (another publisher) leaves the earlier identity's file where it is, untouched; no installation finds it any more. Such a file, whose installation no longer exists, is left for the future plugin manager to list and remove.

## Composition files

A composition is exchanged as a `.geppio-layout.json` file (`src/geppio-core/src/workbench/portable.rs`). It is read from files people pass around, so every rule is strict; any breach refuses the whole file with one message.

```json
{"kind":"geppio-layout","version":1,"name":"Estúdio","mode":"format-widgets","scopes":["main","bottom"],
 "reference":{"main":{"width":960.0,"height":620.0},"bottom":{"width":960.0,"height":128.0}},
 "chrome":{"sidebar":{"size":283.0}},
 "format":[{"key":"s1","region":"main","x":0.0,"y":0.0,"width":400.0,"height":300.0}],
 "views":[{"key":"v1","type":"host:file-editor"},{"key":"v2","type":"host:terminal"}],
 "placements":[{"view":"v1","region":"main","x":0.0,"y":0.0,"width":400.0,"height":300.0,"preferred":{"width":400.0,"height":300.0}},
               {"view":"v2","region":"bottom","x":0.0,"y":0.0,"width":300.0,"height":128.0,"preferred":{"width":300.0,"height":128.0}}],
 "groups":[]}
```

| Field | Holds |
| --- | --- |
| `name` | not blank, at most 100 characters, no control characters |
| `mode` | `format` (slots only, no views) or `format-widgets` |
| `scopes` | up to two of `main` and `bottom`, distinct; with none, `chrome.sidebar` is required |
| `reference` | the size of each scope, and of the scopes only |
| `chrome` | optional `sidebar` and `bottom` (only with that scope) `{size}` within the regions' limits |
| `format[]` | slots `s1`, `s2`… in order, inside their scope's reference, not overlapping |
| `views[]` | `v1`, `v2`… in order, each with the id of a widget type of GeppIO's own: a composition saved here with a plugin's widget, or with one that nobody contributes now, is not exported, and one that came from a file is written as it came; a type this build does not offer is reported when the composition is applied |
| `placements[]` | one per placed view, in a scope (a Main placement may extend right up to 100,000), a Bottom one at `y` 0 as tall as the Bottom; one per type and region; not overlapping |
| `groups[]` | `frame` (a placed view), `members` (2 or more views, the others not placed and of distinct types) and `active` (a member) |

Every list holds at most 16 items; the file as written is at most 64 KiB.

## Project reports

A project may describe reports for the Reports window in `.geppio/tools.json` (`src/geppio-core/src/workspace_tools.rs`). It is written by people, so it is read strictly; values stay literal text, and any breach shows the read error.

```json
{
  "kind": "geppio-project-reports",
  "version": 1,
  "reports": [
    {
      "id": "quality",
      "title": "Quality",
      "blocks": [
        { "type": "text", "text": "Build and tests of the last run." },
        { "type": "list", "items": ["Build finished", "Tests passed"] },
        { "type": "table", "columns": ["Check", "Result"], "rows": [["Tests", "12/12"], ["Lint", "clean"]] }
      ]
    }
  ]
}
```

| Field | Holds |
| --- | --- |
| `reports[]` | at most 8: `id` (lowercase letters and digits in parts joined by `.` or `-`, at most 64, unique, not a device name by the rule of recorded names, `geppio_fs::name::recorded`), `title` (at most 80 characters) and `blocks` |
| `blocks[]` | at most 8, each with its `type`: `text` (`text`, at most 4,096 characters), `list` (`items`, at most 50) or `table` (`columns`, at most 6, and `rows`, at most 50, each as wide as the columns) |

List items, column headers and cells are at most 256 characters each and 1,000 in the whole file. One leading byte-order mark is skipped.

## Changing a format

Version 1 of each strict format refuses fields it does not know, so any change to its fields is a new version:

1. Decide it with the owner in the Issue: what changes, why, and the new version.
2. Keep a reader of the previous version that turns its record into the current model (the migration), with a fixture of a file of that version and its expected result. Until the first release the owner marks as stable, this step is not required: the new version replaces the old.
3. Write only the current version.
4. Update this page and bless the recorded results.

The preferences are lenient: a new optional field with a default may be added within version 1, since earlier builds ignore it. Changing the meaning of a field is a new version there too.

## Diagnostics

When the application hits an unexpected error it writes `diagnostics/crash-<UTC time>.txt` in the data folder: version, time, thread, the error message, its source location, what became of the writes queued then (flushed first, waiting at most 2 seconds; not flushed when the error is on the writer's thread, the writer's queue is locked at that moment, or the wait runs out) and a backtrace. It holds no file contents. The ten most recent reports are kept. An error on the plugins' thread, on the one that counts the time of their code, or while what a plugin drew is prepared or its files are read for its areas, is contained there and the application goes on without flushing the writes; when it ended the plugins, an entry behind the bell says so ([plugins](plugins.md#time-and-the-plugins-thread)), and otherwise nobody is told. Its report is `diagnostics/plugins-<UTC time>-<number>.txt`, the first of each place in the code and at most four in a run, and the ten most recent of these are kept apart, so they push out none of the others; the error message is in it only when it is a fixed text of the code, since one put together as a plugin ran could hold what the plugin or the person wrote. Nothing is sent anywhere.

What is missing of the plugins while the application goes on (grants or a plugin's own data that could not be read or saved, a plugin refused, why none runs) is told behind the bell and noted, with its causes, in `diagnostics/plugin-notes-<UTC time>-<process id>-<number>.txt`: the version, the time and fixed texts, with the plugins' installation ids and nothing that a plugin or the person wrote. A run notes each thing once, in a new file with all it noted before; what could not be written is in the next one, and what the plugins' thread told last, what the disk refused of the last writes and that some were late are noted as the application ends, when the 2 seconds it takes at most leave time for it. The ten most recent files are kept, and always the one just written, apart from the reports.
