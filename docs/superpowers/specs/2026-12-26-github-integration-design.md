# GitHub integration: a switch, and a Pull Requests panel

## Why

The user wants GitHub as one integration that they can turn off. When it's
on, they want to deal with a project's pull requests without leaving the
editor: see the list, act on one, or jump to it on GitHub. They don't need
the full details of a request inside the app. The Welcome screen's
pull-request and issue badges already come from GitHub, so they become part
of the integration.

The mockup (Settings › GitHub, the Welcome screen with the switch on and off,
the Pull Requests pane) was approved as shown, with its full list of
actions.

## Goals

- **Settings › GitHub**, a new page:
  - The master switch, **GitHub integration**, on by default.
  - Under it:
    - **Badges on the Welcome screen** (on).
    - **Pull Requests panel** (on).
    - **Check for changes every** (2 minutes; choices 1, 2, 5 and 15
      minutes).
  - A **GitHub CLI** box: whether `gh` was found and is signed in, its path,
    and "ackyDevelop keeps no tokens of its own". It has a **Check again**
    button.
- **Switch off** means:
  - No `gh` calls anywhere.
  - The Welcome screen shows no PR or issue badges, and no `gh` hint under
    its header.
  - The Pull Requests icon leaves the left strip, and a panel that's open
    closes.
  - Local Git badges (problems, changed files, ahead and behind) stay.
- **Pull Requests panel:** a new tool in the left strip, after Bookmarks,
  with the `git-pull-request` icon.
  - **Header:** "Pull Requests", an "N open" badge, then ＋ (new pull request
    on GitHub), ↗ (the repository's pull requests on GitHub) and ⟳ (refresh).
  - **Tabs:**
    - Open
    - Mine
    - To review, with a count of requests waiting for the user's review
    - Closed (the 30 most recent, merged and closed)
  - **One row per request.** Line 1 has the number, the title (ellipsised)
    and ⋮. Line 2 has:
    - the branch
    - the author ("you" for the signed-in user)
    - the checks: ✓ checks, ✗ N failed, ◌ running, or — no checks
    - the review: ✓ approved, ● review wanted, or ✗ changes requested
    - the age (2h, 1d, 1w)
    - a "draft" tag after the title when it's a draft
  - **The selected row** shows quick buttons: **Check out**, **GitHub** and ⋮.
  - **The ⋮ menu (or right-click):**
    - Open on GitHub (↵), Copy link
    - Check out branch, Compare with current branch
    - Approve, Request changes…, Comment…
    - Merge › squash · merge · rebase
    - Mark ready for review (drafts only)
    - Close…
  - **Footer:** `owner/repo` on the left, "Updated 40s ago" on the right.
- **Confirmation:** anything that changes something on GitHub asks first in
  a dialog: Approve, Request changes, Comment, Merge, Ready, Close. The
  result goes to the Activity window, the way git actions' results do.
- **Empty and problem states,** as one dim centred line (the other panels'
  `side_panel::empty`):
  - "No open pull requests" (or the tab's own "None of yours", "Nothing to
    review", "No closed pull requests")
  - "This project isn't on GitHub"
  - "Install the GitHub CLI (gh) to see pull requests"
  - "Sign in with `gh auth login` to see pull requests"

## Non-goals and anti-goals

- No pull request details, diffs, review threads or comment history in the
  app. GitHub is one click away.
- No issues panel. Issues stay a Welcome badge only.
- **Anti-goal:** ackyDevelop never stores a token or asks for a GitHub
  sign-in. Everything goes through the user's signed-in `gh`.
- **Anti-goal:** no network calls while the panel is hidden, while the
  switch is off, or for a project that isn't on GitHub. The editor never
  waits on the network: every `gh` call runs off the UI thread.
- **Anti-goal:** nothing on GitHub changes without the user confirming it.

## Approaches

- **A. The `gh` CLI (picked).** `gh pr list --json` returns everything a row
  needs in one call, and each action is one `gh` command. It reuses
  `run_gh` and `gh_binary`, with the 10-second time limit and the locked-down
  environment (#38), and it keeps the no-tokens rule the badges already
  follow.
- B. GitHub's REST API directly. Rejected: it needs a stored token, a
  sign-in flow and token refresh, all for the same list.
- C. GraphQL through `gh api`. Rejected: `gh pr list --json` already gets
  everything in one call, so this is more code for nothing.

## Decided

- The approach is A.
- The pane goes on the **left**, with Project, Commit, Structure and
  Bookmarks.
- The actions are exactly the list above.

## How it's built

### Shared GitHub module: `src/github.rs`

- Move `run_gh`, `gh_binary`, `on_github` and `GhHint` out of
  `project_stats.rs` so the badges and the panel share them.
- `project_stats` keeps its badge logic and calls these.

### Settings: `settings.rs` and `settings_window.rs`

- A new `[github]` section: `enabled`, `welcome_badges`, `panel` (all
  `true` by default) and `refresh_minutes` (default `2`). Write the `Default`
  by hand, because these are `true`, as `Git` had to.
- A new `Pane::GitHub` sits between Version Control and About, with an icon
  in the same coloured-square style. Its three settings are greyed out while
  the master switch is off.
- The GitHub CLI box reuses `github::gh_binary` and runs
  `gh auth status --active` in the background on **Check again**, and once
  when the page is first shown.

### Welcome screen: `project_stats.rs` and `welcome.rs`

- When `enabled && welcome_badges` is false:
  - Skip the "network" half of `refresh`.
  - Don't push the PR or issue badges.
  - Hide the `gh_hint` line.
- Cached counts stay saved, so they're there again when the switch goes back
  on.

### Panel model: `src/github/pulls.rs`

- **`PullRequest`:** `number`, `title`, `branch` (headRefName), `author`
  (login), `is_draft`, `url`, `updated_at`, plus the two enums below. Parse
  it from
  `gh pr list --json number,title,headRefName,author,isDraft,reviewDecision,statusCheckRollup,updatedAt,url`.
- **`Checks`:** `None`, `Running`, `Passed`, or `Failed(n)`. Work it out from
  `statusCheckRollup`:
  - Any FAILURE, ERROR, CANCELLED or TIMED_OUT counts as failed.
  - Otherwise any PENDING, QUEUED or IN_PROGRESS (or an empty conclusion)
    counts as running.
  - Otherwise passed. An empty list is `None`.
- **`Review`:** `None`, `Wanted`, `Approved`, or `ChangesRequested`, from
  `reviewDecision` (REVIEW_REQUIRED means Wanted).
- **The query for each tab:**

  | Tab | Arguments |
  |---|---|
  | Open | `--state open --limit 100` |
  | Mine | `--state open --author @me` |
  | To review | `--state open --search "review-requested:@me"` |
  | Closed | `--state closed --limit 30` (`closed` includes merged) |

  The To review count comes from that query, run alongside Open.
- **"you":** the signed-in login, from `gh api user --jq .login` once per
  panel.
- **Age:** pure formatting of `updated_at` against now: "now", "5m", "2h",
  "3d", "1w", "4mo".

### Panel worker

- The panel owns a background worker, like `project_stats`. It loads when:
  - the panel is first shown or a tab is picked
  - ⟳ is clicked
  - an action finishes
  - `refresh_minutes` has passed while the panel is showing
- A load that's already running isn't started twice.
- The worker returns the list or a problem: not on GitHub, gh missing, signed
  out, or another error with gh's message.

### Panel UI: `src/panels/pull_requests.rs`

- Header, tabs, rows, footer and empty states as above, in the existing
  panel styles (`side_panel::header`, the tab look in the Commit panel,
  `widgets::dim`, `badge` tones).

### Actions

Each action runs in the worker as one `gh` command in the project folder.

| Action | Command |
|---|---|
| Open on GitHub | `open_url(url)` |
| Copy link | Copy `url` to the clipboard |
| Check out | `gh pr checkout N` |
| Compare | Open the diff viewer: current branch against the request's branch (fetch first) |
| Approve | `gh pr review N --approve` |
| Request changes | `gh pr review N --request-changes --body <text>` (text required) |
| Comment | `gh pr comment N --body <text>` (text required) |
| Merge | `gh pr merge N --squash`, `--merge` or `--rebase`, plus `--delete-branch` when ticked |
| Ready | `gh pr ready N` |
| Close | `gh pr close N` |
| ＋ | `gh pr create --web` |
| ↗ | `open_url` on the repository's `/pulls` page |

- **Check out** saves open files first (as Update Project does), then
  refreshes git status and the file tree afterwards, like a git action. If
  `gh` refuses because local changes would be overwritten, show its message.
  Never stash on the user's behalf.
- **Dialogs** use `panels/dialog.rs`:
  - The header names the request: "Merge #139 Retry on 503 from upstream?"
  - Merge has the method (default squash; the last one used is remembered
    in settings) and a **Delete the branch** tick box (on).
  - Close is red, since it's the destructive one.
  - Request changes and Comment have a text box. Their main button stays
    disabled until there's text.
- **Results:** success logs to Activity ("Merged #139", "Approved #142").
  A failure pops up with gh's message, like failed git actions. After either,
  the list reloads.

### Left strip and session: `app.rs` and `tool_strip.rs`

- Add `SideTool::PullRequests`.
- `show_left` skips it when the switch or the panel setting is off, and the
  frame closes it if it's open then.
- A saved session that names it while it's off falls back to no side panel.
- Add a palette command, **Toggle Pull Requests**, with no default shortcut.

## My calls (left to the builder before; settled here)

- **Clicking a row selects it** and shows the quick buttons. Double-click or
  ↵ opens it on GitHub. (The mockup's note said click opens GitHub, but then
  the quick buttons on the selected row couldn't be reached.)
- **The icon shows for every project** while the switch is on. A non-GitHub
  project gets the "isn't on GitHub" line, rather than the icon appearing and
  disappearing per project.
- **Merge doesn't check CI** first. GitHub's own branch rules decide, and a
  refusal shows gh's message.
- **Tests:**
  - Parsing (sample JSON for every `Checks` and `Review` case, a draft,
    "you").
  - Age formatting.
  - Settings defaults and the switch-off rules: no badges, `refresh` doesn't
    reach gh, the tool is absent from `SideTool` filtering.
  - The command arguments built for each action, as a pure function from the
    action to its `gh` arguments.
  - Live `gh` calls aren't tested.
