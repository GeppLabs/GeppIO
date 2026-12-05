# Stored data

The application keeps its data in `%APPDATA%\GeppLabs\GeppIO` and uses no other folder. If that folder is a link or a junction, the application runs without persistence.

Stored formats are versioned from `0.2.0-beta.1`. Each file states its kind and version. A breaking change to a format needs a new version and a migration path, and the owner's decision in the Issue.

Writes go to a temporary file in the same folder, are flushed, renamed over the target and read back. A file that cannot be read is kept untouched and reported; it is never replaced by an empty one.

## Ids, not display text

Stored files hold ids, never text in an interface language ([text](../development/text.md)):

| File | Field | Holds |
| --- | --- | --- |
| `workspace-session.v1.json` (the remembered project) | `files[].language` | the document language's id: `plain-text`, `json`, `typescript`, `javascript`, `markdown`, `css` or `html`, or null |
| the workbench document | `organization.bars[].name` of a bar whose `userNamed` is false | the id of its default name, `bars.default_tools`; the interface names it in the current language |

Names the user typed (bars, compositions, files) are stored as written. The built-in compositions are not stored; their names are ids named at display time.

## Diagnostics

When the application hits an unexpected error it writes `diagnostics/crash-<UTC time>.txt` in the data folder: version, time, thread, the error message, its source location and a backtrace. It holds no file contents. The ten most recent reports are kept. Nothing is sent anywhere.
