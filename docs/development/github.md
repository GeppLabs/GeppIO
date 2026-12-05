# Git, versioning and acceptance

Use the relevant Issue for the agreement, continued work and evidence. Check the branch, HEAD, index and worktree. Preserve the owner's work and Git history.

## Assign the target

Check the workspace version in the root `Cargo.toml`, the history and concurrent Issue reservations. Record the unused target and scope in the Issue before the first tracked edit. Local iterations share their target. Every later delivered application-source batch advances the version, even when correcting an unaccepted delivery. Keep abandoned assignments reserved. Read-only work and machine setup need no version bump. `Cargo.toml` owns the version and `CHANGELOG.md` records delivered effects.

## Integrate the verified change

1. Review the actual changed files, including deletions and new entry points. Run the relevant unit, build, desktop, dependency and secret checks. Record the platform, exact commands, failures and limitations.
2. Stage intended paths only. Inspect the staged diff and run `bash scripts/precommit.sh` (whitespace check and secret scan of the staged change); commit only when it exits 0.
3. Commit completed, validated in-scope changes to `main`. Preserve any explicit do-not-commit instruction across continuations. Use the exact bracketed target in the commit subject and delivery report.
4. Record the exact commit in the active Issue. Keep manual acceptance open until observed.

This repository has no remote yet. Adding a remote, pushing, a release, Issue closure, deployment or a repository settings change each needs the owner's authority.
