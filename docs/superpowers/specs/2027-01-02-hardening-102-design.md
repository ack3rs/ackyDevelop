# Hardening: git lockdown keys, plugin approval at run, gh limits (#102)

Short design. Approved by Ackers on 2027-01-02.

## Why

These are defence-in-depth fixes from the 2026-12-29 code review. None of them closes a hole anyone can use today. Each stops a future change, or a badly timed `git pull`, from running a program you didn't choose.

## Goals

1. **Git lockdown** (`src/git/locked.rs`): add `core.sshCommand`, `core.gitProxy`, `credential.helper`, `core.askPass` and `gpg.program` to `ALWAYS`, each set to empty. `remote show` counts as only looking when it has `-n`.
2. **Plugin approval at run** (`src/app/plugin_host.rs`): `start` reads `.acky/plugins.toml` and its scripts once more before it runs a project plugin. If they differ from what was approved, nothing runs and the "needs approving again" notice appears. Menu runs and runs on save both go through `start`.
3. **Stopping a plugin** (`src/plugins.rs`): stop the process group with `rustix::process::kill_process_group` instead of the `kill` program found on PATH.
4. **gh** (`src/github.rs`): gh starts in its own process group, and a timeout stops the whole group. Reading stops at 8 MiB, and output over that limit counts as a failure.

## Non-goals

- No change to what runs when you ask for it yourself (commit, pull, push).
- `go` in module updates (#95) already uses a process group, so it's left alone.

## Approaches

1. **Per-issue fixes in place (picked):** each fix goes where the issue points, reusing the process-group pattern in `src/git.rs` and `src/gomod/check.rs`.
2. **One shared "run a child with limits" helper:** this would bring gh, plugins and git onto one runner. It means more churn and a larger review, for callers that differ in how they read and time out. Not needed for this issue.

## Builder's call, made while building

An empty `core.sshCommand` makes git run `''` and fail: it doesn't fall back to ssh. gh shares `lock_down`, and `gh pr checkout` and `gh pr merge --delete-branch` fetch. So the five keys go in a separate `NO_NETWORK` list, set only for git's own calls that only look. gh keeps your network programs.

## Left to the builder

- The wording of the gh over-limit error.
- The exact shape of the tests.
