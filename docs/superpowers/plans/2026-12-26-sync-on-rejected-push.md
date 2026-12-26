# Sync on a Rejected Push Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** When a push is rejected because the remote is ahead, run Update
Project and push once more, without asking. Update on the current branch
runs the full Update Project too.

**Architecture:** A pure helper in `git/work.rs` wraps `work::push` with a
retry through the existing `work::update`. The git worker (`git.rs`) reads
a small `Sync` options value that the app sets from settings every frame,
and routes every push path, and Pull on the current branch, through it.

**Tech Stack:** Rust, egui, the git CLI. Tests use `cargo test` with the
`with_remote` helper in `git/work.rs`.

**Spec:** `docs/superpowers/specs/2026-12-26-sync-on-rejected-push-design.md`

## Global Constraints

- The update follows `settings.git.rebase_on_update`. Nothing new decides
  between merge and rebase.
- New setting: `settings.git.update_on_rejected_push`, **on by default**.
  Settings label: "Update and push again when a push is rejected".
- Never retry a `--force-with-lease` push, and retry only once.
- No fetch or update before a push that would have worked.
- No Claude attribution in commits.

## Review Focus

1. **Pushing a branch that isn't checked out** (branch menu › Push on another
   branch): Update Project pulls the *current* branch, so there must be no
   retry. The rejection is reported as it is today.
2. **A first push of a new branch** (`-u`, no upstream yet): no retry, so
   nothing tries to pull from an upstream that doesn't exist.
3. **Offline, or the update fails without conflicts:** the local changes come
   back from the stash (`update` already does this). The message has both
   the rejection and the update's error.
4. **Hints turned off** (`advice.pushUpdateRejected=false`): spot the
   rejection from porcelain stdout (`[rejected] (fetch first)` or
   `[rejected] (non-fast-forward)`), never from `hint:` lines.
5. **Commit and Push where the sync hits conflicts:** the commit is kept, the
   error starts "Committed, but", and the app still clears the commit message.

---

### Task 1: `push_synced` in `git/work.rs`

**Files:**
- Modify: `src/git/work.rs` (code, and tests in its `mod tests`)

**Interfaces:**
- Produces:
  - `#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] pub struct Sync { pub retry: bool, pub rebase: bool }`
  - `pub const SYNCED: &str = "Updated from the remote first.";`, the first
    line of a successful synced push's output.
  - `pub fn push_synced(top: &Path, branch: &str, force_with_lease: bool, set_upstream: bool, sync: Sync) -> Result<String, String>`
  - `fn rejected_as_behind(err: &str) -> bool`, true when `err` contains
    `[rejected] (fetch first)` or `[rejected] (non-fast-forward)`.

- [ ] **Step 1: Write the failing tests** with `with_remote`. Each one makes
  the remote move on (the clone commits and pushes), then commits locally:
  - `a_rejected_push_updates_and_pushes_again`: for `rebase` in
    `[false, true]`, `push_synced(.., Sync { retry: true, rebase })` is `Ok`.
    Its output starts with `SYNCED`, and the remote's `main` contains both
    commits (`git log origin/main` after a fetch).
  - `a_synced_push_keeps_uncommitted_edits`: an edited tracked file and an
    untracked file are still there after the synced push.
  - `a_synced_push_stops_on_conflicts_and_says_the_commit_is_safe`: both
    sides change `main.go`. The result is `Err` containing `main.go` and
    "Your commit is safe; push again once it's resolved." The local commit
    is still in `git log`.
  - `no_retry_when_turned_off_or_forced`: with `retry: false` the result is
    `Err` containing `[rejected]`. With `force_with_lease: true` and a stale
    lease it's `Err`, and the remote's head hasn't changed.
  - `rejection_is_spotted_without_hints`: `rejected_as_behind` is true for
    `"!\trefs/heads/main:refs/heads/main\t[rejected] (fetch first)"` and for
    `(non-fast-forward)`, and false for `"[rejected] (stale info)"`.
- [ ] **Step 2: Run** `cargo test work::tests::` and expect compile errors
  (`push_synced` is undefined).
- [ ] **Step 3: Implement.** Call `push`. If it returns `Err(e)` while
  `sync.retry && !force_with_lease && !set_upstream && rejected_as_behind(&e)`,
  run `update(top, sync.rebase)`.
  - Update returns `Err(u)` with files in `conflicts(top)`: return
    `Err(format!("{u}\nYour commit is safe; push again once it's resolved."))`.
  - Update returns any other `Err(u)`: return
    `Err(format!("{e}\nUpdating first didn't work either:\n{u}"))`.
  - Update succeeds: run `push` again, with no further retry, and map `Ok(p)`
    to `format!("{SYNCED}\n{p}")`.
- [ ] **Step 4: Run** `cargo test work::tests::` and expect all to pass.
- [ ] **Step 5: Commit** "Push updates and tries again when the remote is
  ahead".

### Task 2: Wire it into the git worker and the settings

**Files:**
- Modify: `src/settings.rs`, `src/git.rs`, `src/app.rs`,
  `src/panels/settings_window.rs`

**Interfaces:**
- Consumes: `work::Sync`, `work::push_synced`, `work::SYNCED` and
  `work::update` from Task 1.
- Produces:
  - `Repo::set_sync(&self, sync: work::Sync)`, stored in `State.sync`.
  - `run(top, action, branches, sync: work::Sync)`.
  - `settings::Git.update_on_rejected_push: bool`, defaulting to `true`
    (replace the derived `Default` with a hand-written one).

- [ ] **Step 1: Write the failing tests.**
  - In `settings.rs` tests, `git_settings_default_to_updating_on_rejection`:
    `Git::default().update_on_rejected_push` is `true`. Deserialising
    `[git]\nrebase_on_update = true` gives `update_on_rejected_push == true`.
  - In `git.rs` tests (next to the `Repo::open` tests at ~`:864`), using a
    remote the way `work.rs`'s `with_remote` does:
    - `commit_and_push_syncs_when_behind`: `set_sync(Sync { retry: true, rebase: true })`,
      then `run(Action::Commit { push: true, .. })` with the remote ahead.
      The outcome is `Ok` and starts with "Committed" (whatever
      `work::commit` returns), and contains `SYNCED`.
    - `pushing_another_branch_never_syncs`: the remote's `feat` is ahead,
      `main` is checked out, `run(Action::Push("feat"))` is `Err` with
      `[rejected]`, and `main` hasn't moved.
    - `pull_on_the_current_branch_updates_with_local_commits`: one local
      commit and a remote that's ahead. `run(Action::Pull("main"))` is `Ok`
      and HEAD has both commits.
- [ ] **Step 2: Run** `cargo test git::tests:: settings::tests::git_` and
  expect failures.
- [ ] **Step 3: Implement.**
  - **`settings.rs`:** add the field and the `Default`.
  - **`git.rs`:**
    - `State.sync: work::Sync` and `Repo::set_sync`. `Job::Run` copies
      `s.sync` out under the lock and passes it to `run`.
    - In `run`, `let sync_here = |b: &str| if current.as_deref() == Some(b) { sync } else { work::Sync { retry: false, ..sync } };`.
    - `Action::Commit { push: true }` and `Action::PushWith` call
      `push_synced(.., sync_here(branch))`.
    - `Action::Push(b)` calls
      `push_synced(top, b, false, !has_upstream, sync_here(b))`. This also
      drops the hard-coded `origin`, since `work::push` uses `remote_of`.
    - `Action::Pull(b)` on the current branch calls
      `work::update(top, sync.rebase)`.
  - **`settings_window.rs`:** in the Version Control "Git" group, add
    `check("Update and push again when a push is rejected", "When someone else pushed first, update the project (as Update Project does) and push once more", &mut git.update_on_rejected_push)`.
  - **`app.rs`:**
    - Next to `ws.sync_gopls(..)` (~`:3251`), call
      `ws.git.set_sync(crate::git::work::Sync { retry: self.settings.git.update_on_rejected_push, rebase: self.settings.git.rebase_on_update })`.
    - In the outcome `match` (~`:651`), when `out.starts_with(work::SYNCED)`:
      - Push and PushWith log "Updated and pushed {branch}".
      - Commit with push logs "Committed, updated and pushed".
- [ ] **Step 4: Run** `cargo test` and expect the whole suite to pass. Then
  run `cargo clippy --all-targets -- -D warnings` and expect it to be clean.
- [ ] **Step 5: Commit** "Commit and Push, Push and Update sync with the
  remote instead of failing".
