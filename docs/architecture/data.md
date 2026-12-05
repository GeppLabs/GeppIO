# Stored data

The application keeps its data in `%APPDATA%\GeppLabs\GeppIO` and uses no other folder. If that folder is a link or a junction, the application runs without persistence.

Stored formats are versioned from `0.2.0-beta.1`. Each file states its kind and version. A breaking change to a format needs a new version and a migration path, and the owner's decision in the Issue.

Writes go to a temporary file in the same folder, are flushed, renamed over the target and read back. A file that cannot be read is kept untouched and reported; it is never replaced by an empty one.

The workbench document and the preferences have one current shape and version each: nothing reads an earlier shape, and files written before `0.2.0-beta.14` are not migrated.

## The workbench document

`workbench.json` holds the layout and its organization (`src/geppio-core/src/workbench/codec.rs`). It is read only up to 64 KiB.

```json
{
  "schemaVersion": 1,
  "kind": "geppio-workbench",
  "layout": {
    "schemaVersion": 1, "engine": "freeform", "constraintVersion": 1,
    "reference": { "main": { "width": 1567, "height": 774 }, "sidebar": { … }, "bottom": { … } },
    "placements": [ { "id": "…", "region": "main", "x": 0, "y": 0, "width": 640, "height": 480, "preferred": { … } } ]
  },
  "organization": {
    "views": [ { "id": "…", "typeId": "host:file-editor", "modelId": "model:host:file-editor" } ],
    "bars": [ … ], "activeBar": "home",
    "compositions": [ … ], "favorites": [ … ], "defaultComposition": "system:default",
    "chrome": { … }, "presentations": { "version": 2, "entries": [ … ] },
    "groups": { "version": 1, "entries": [ … ] }, "compositionOrder": [ … ]
  }
}
```

- `schemaVersion` 1 and `kind` `geppio-workbench` identify the document; any other version or kind is refused and the file opens in recovery, untouched.
- The fixed markers inside it (`layout`'s `schemaVersion`, `engine` and `constraintVersion`, `presentations.version` 2, `groups.version` 1) are part of this one shape; other values are refused.
- `groups` and `compositionOrder` are written only when present. A saved composition is either a stored record or an imported recipe (`{ id, name, portable }`).
- Views refer to widget types the application registers; a document naming another type is refused. At most 14 custom bars besides Home are active.

## Preferences

`preferences.json` holds the interface preferences (`src/geppio/src/prefs.rs`), read up to 64 KiB:

| Field | Holds |
| --- | --- |
| `version` | 1 |
| `theme` | `light` or `dark` |
| `locale` | `auto`, `pt-BR` or `en` |
| `snapCenter`, `horizontalExpansion` | booleans |
| `projectName` | the layout's display name, or empty |
| `zoomLevel` | the page zoom as a power of 1.2, 0 is 100% |
| `pinnedApps` | the app ids pinned in the switcher; absent until the person chose |

A field it does not know is ignored and not written back; a value out of range falls back to its default. A file of another version or that is not JSON is moved aside as `preferences.unrecognized-<ms>.json` before the next write. Region sizes and visibility are not preferences: they live in the workbench document's `organization.chrome`.

## Ids, not display text

Stored files hold ids, never text in an interface language ([text](../development/text.md)):

| File | Field | Holds |
| --- | --- | --- |
| `workspace-session.v1.json` (the remembered project) | `files[].language` | the document language's id: `plain-text`, `json`, `typescript`, `javascript`, `markdown`, `css` or `html`, or null |
| the workbench document | `organization.bars[].name` of a bar whose `userNamed` is false | the id of its default name, `bars.default_tools`; the interface names it in the current language |

Names the user typed (bars, compositions, files) are stored as written. The built-in compositions are not stored; their names are ids named at display time.

## Diagnostics

When the application hits an unexpected error it writes `diagnostics/crash-<UTC time>.txt` in the data folder: version, time, thread, the error message, its source location and a backtrace. It holds no file contents. The ten most recent reports are kept. Nothing is sent anywhere.
