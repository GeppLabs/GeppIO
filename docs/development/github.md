# Git, versioning and acceptance

Use the relevant Issue for the agreement, continued work and evidence. Check the branch, HEAD, index and worktree. Preserve the owner's work and Git history.

## Assign the target

Check the workspace version in the root `Cargo.toml`, the history and concurrent Issue reservations. Record the unused target and scope in the Issue before the first tracked edit. Local iterations share their target. Every later delivered application-source batch advances the version, even when correcting an unaccepted delivery. Keep abandoned assignments reserved. Read-only work and machine setup need no version bump. `Cargo.toml` owns the version and `CHANGELOG.md` records delivered effects.

## Integrate the verified change

1. Review the actual changed files, including deletions and new entry points. Run the relevant unit, build, desktop, dependency and secret checks. Record the platform, exact commands, failures and limitations.
2. Stage intended paths only. Inspect the staged diff and run `bash scripts/precommit.sh` (whitespace check and secret scan of the staged change); commit only when it exits 0.
3. Commit completed, validated in-scope changes to `main`. Preserve any explicit do-not-commit instruction across continuations. Use the exact bracketed target in the commit subject and delivery report.
4. Check the remote before pushing: `origin` fetches from and pushes to `https://github.com/GeppLabs/GeppIO.git` (repository ID `1492863615`, object format SHA-256), and `origin/main` is an ancestor of `main`. `GeppLabs/GeppIO-legacy` (ID `1485104860`, the archived SHA-1 history up to `0.2.0-beta.61`) never receives a push. Push with `git push origin main`, nothing else. Stop on divergence, on a rejected push or when the outcome is unknown; never force, never rewrite history.
5. Record the exact commit in the active Issue. Keep manual acceptance open until observed.
6. Look at the run of the checks for the pushed commit and treat a failure as part of the work.

Each delivered version gets a pre-release on GitHub, by the owner's standing authority of 2026-12-09: once the checks of its commit pass, `bash scripts/release.sh <version>` creates the tag `v<version>` on that commit, titled "GeppIO <version>", with the notes of its CHANGELOG entry, marked as a pre-release; the script refuses a version that is not on `origin/main`, whose checks did not pass, or that is already released. A pre-release carries no file. A release marked stable, an attached executable, editing or deleting a release, Issue closure, deployment, deleting anything on GitHub or a repository settings change each needs the owner's authority.

## GeppUI

GeppUI's component libraries live in their own repository, `GeppLabs/GeppUI` (repository ID `1492988794`, object format SHA-256), checked out beside this one as `../GeppUI`, with their own version line, CHANGELOG, checks and pre-releases, as GeppUI's `AGENTS.md` describes; its work is tracked in this repository's Issues. A change to the libraries is delivered there first; Git authority over it is whatever `AGENTS.md` here gives. The GeppIO delivery that uses it then records that commit, a commit on GeppUI's `main` whose checks passed, in `xtask/geppui-commit.txt`, refreshes the root lockfile when GeppUI's version or dependencies changed, and runs its checks with `../GeppUI` at that commit (`check geppui` confirms it; CI checks GeppUI out at it). A GeppIO commit never records a GeppUI commit that is not on GeppUI's `main`.

## Labels

The labels are defined in `.github/labels.json`; a label that is not there is not used. Each prefix answers one question:

| Prefix | Question | Rule |
| --- | --- | --- |
| `type:` | What kind of work is it? | Exactly one per Issue, matching the title prefix (`[Epic]`, `[Feature]`, `[Task]`, `[Refactor]`, `[Bug]`, `[Investigation]`). |
| `area:` | What is it about? | Zero or more per Issue, across types. An area exists only when it helps filter the work: a subject people look for (accessibility, plugins, security), not a folder of the code. Add a new area in `.github/labels.json` first, with its description. |
| `status:` | What is it waiting for? | At most one, while it is true: a verified blocker, an owner decision, or evidence still to gather. |
| `attention:` | Does it need special care? | `attention:critical` for meticulous work (security or performance): tell the owner before starting and when it is delivered. |

`area:accessibility` goes on every Issue about the keyboard, focus, screen readers or contrast, together with its `type:`. `good first issue` and `help wanted` are not in use.
