---
name: delivering-changes
description: Walks through delivering a GeppIO change - target version, CHANGELOG, Issue evidence, commit and the owner report. Use when work is ready to commit, when assigning a version, writing a commit message or CHANGELOG entry, or writing the delivery report.
---

# Delivering a change

Read first: `docs/development/github.md` and the "Work and delivery" section of `AGENTS.md`.

## Steps

1. **Issue.** The work belongs to an Issue that states goal, scope, acceptance and authorized actions. Until the repository has its GitHub home, Issues are the local drafts in `.local/issues-draft/` (see the `drafting-issues` skill).
2. **Target Version.** Before the first tracked edit: read `[workspace.package].version` in the root `Cargo.toml`, check the history and reservations, pick the next unused `0.2.0-beta.N`. One target for all local iterations; every delivered application-source batch, corrective ones included, gets a new one.
3. **Verify.** Use the `verifying-changes` skill on the final candidate.
4. **Version files together.** Update `Cargo.toml`, then refresh the two lockfiles with `cargo metadata --format-version 1 --offline >/dev/null`: the root's and the engine module's (`--manifest-path src/geppio-plugin-engine/module/Cargo.toml`); `xtask check` fails on a stale one. A change to GeppUI's libraries is delivered in GeppUI first; this delivery then records its commit in `xtask/geppui-commit.txt` and refreshes the root lockfile. Then and add the entry at the top of `CHANGELOG.md`: what changed for a user or an author, in plain words, in GeppIO's own terms.
5. **Stage intended paths only.** Read the staged diff, then run `bash scripts/precommit.sh` on its own line (whitespace check and secret scan of the staged change; it also runs as the Git pre-commit hook once `git config core.hooksPath scripts/hooks` is set; it must exit 0 — never commit past a finding, and never hide its exit status behind a pipe). Look for absolute machine paths and unrelated files. A finding that is not a secret is fixed by renaming the data; only if that is impossible is it listed in `.gitleaksignore` with a reason.
6. **Review.** Ask the `delivery-reviewer` agent to check the staged change.
7. **Commit** to `main` with the subject `[0.2.0-beta.N] <what changed>`. English, imperative, no names of other products.
8. **Push and watch the checks** for the commit (`git push origin main`, nothing else). Note how long the run took: up to 15 minutes is good, above 20 is a problem to bring to the owner with a proposal. If the release job warns that the executable grew, either undo the growth or explain it in the Issue and record the size it reports (`cargo run --locked -p xtask -- release-binary --record <bytes>`) with the next commit.
9. **Publish the pre-release** once the checks pass: `bash scripts/release.sh <version>` (the tag and the notes of the CHANGELOG entry; nothing attached). A corrective version gets its own.
10. **Record** the commit, the checks and the release in the Issue, and every file the change leaves above 500 lines of code with its one responsibility (`docs/development/modules.md`). Manual acceptance stays open until the owner observed it.
11. **Report to the owner in pt-BR**, short: passed / failed / blocked / not executed, what changed and where, decisions needed (each with a recommendation), next step.

## Not authorized

Push only `git push origin main` to the verified repository (`GeppLabs/GeppIO`, ID `1492863615`, SHA-256), after the commit is verified; never to `GeppLabs/GeppIO-legacy` (ID `1485104860`); a GeppUI delivery pushes `main` of `GeppLabs/GeppUI` (ID `1492988794`) from `../GeppUI`, by the same rules; then look at the run of the checks for that commit. Never add or change a remote, amend, rebase, force or rewrite history, and never delete anything on GitHub. Beyond a delivered version's pre-release, publication (a release marked stable, an attached executable), editing or deleting a release, repository settings and closing Issues need the owner's authority each time.

## After delivering

Remove what you created: `geppio-test-*` folders, scratch files, extra build folders.
