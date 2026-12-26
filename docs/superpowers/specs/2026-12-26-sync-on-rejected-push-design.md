# Sync on a rejected push

## Why

Commit and Push keeps failing with "rejected" or "Not possible to
fast-forward" whenever something lands on GitHub first (usually a
Dependabot merge). The user wants it to just work, the way GoLand does:
bring the branch up to date, push again, and only stop for a real conflict.

## Goals

- A push that's rejected because the remote is ahead runs Update Project
  (stash, pull, restore) and pushes once more, with no prompt.
- The same holds for every push: Commit and Push, the Push dialog, and Push
  from a branch's menu.
- Update on the current branch (branch menu) runs the full Update Project
  rather than `pull --ff-only`.
- One line in Activity says what happened, for example "main was behind
  origin: updated and pushed."

## Non-goals and anti-goals

- No fetch or update before a push that would have worked anyway.
- A rejected force push (`--force-with-lease`) is never retried: retrying
  could overwrite someone else's work.
- Only one retry. If the second push is rejected too, report it.
- A conflict never gets resolved automatically. It stops in the existing
  Resolve, Continue and Abort flow.

## Approaches

- **A. Retry when rejected (picked).** Push as now. On a non-fast-forward
  rejection, run `work::update` and push once more. It lives in the git
  worker, so every push path gets it, and it reuses the tested update code.
- B. Always update before pushing. Rejected: it adds a fetch to every push
  and rebases when nothing needed it.
- C. Ask on rejection ("Update and push?"). Rejected: it keeps the extra
  step the user wants gone.

## Decided

- The update follows the existing setting **Rebase when updating**
  (`settings.git.rebase_on_update`, which defaults to merge).
- A new setting in Settings › Version Control › Git: **Update and push
  again when a push is rejected**, on by default.
- Sync goes first, and the GitHub integration (settings page and Pull
  Requests pane, mockup approved) follows as its own piece.

## For the builder

- **Spotting a rejection.** Look for `[rejected]` with `fetch first` or
  `non-fast-forward` in `git push --porcelain`'s output. Route
  `Action::Push` through `work::push` so all three paths share one helper.
- **Passing the settings.** The rebase choice and the retry setting have to
  reach `Action::Commit`, `Action::PushWith`, `Action::Push` and
  `Action::Pull` (as fields, or one small options struct).
- **Messages when it stops:**
  - The update hits conflicts: keep the existing conflict message and add
    "Your commit is safe; push again once it's resolved."
  - The update fails without conflicts (offline, say): report the original
    rejection plus the update error.
- **The setting's default.** `Git` derives `Default`, so a `bool` field would
  default to off. It needs a serde default of `true`.
- **Tests** use the existing `with_remote` helper:
  - Clean remote-ahead, for both merge and rebase.
  - Local uncommitted edits survive the sync.
  - A conflicting remote stops with the commit kept.
  - A rejected force push isn't retried.
  - With the setting off, the old error comes back.
  - Pull on the current branch with local commits works.
