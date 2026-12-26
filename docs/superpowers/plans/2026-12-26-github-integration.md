# GitHub Integration Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add one GitHub switch (Settings › GitHub) that gates the Welcome
screen's PR and issue badges, plus a Pull Requests side panel that lists a
project's pull requests and acts on them through `gh`.

**Architecture:**
- A shared `src/github.rs` holds the `gh` helpers, moved out of
  `project_stats.rs`.
- `src/github/pulls.rs` is pure: it parses rows, builds each tab's and each
  action's `gh` arguments, and formats ages.
- `src/panels/pull_requests.rs` holds the panel's state, its background
  worker and its drawing, and `app.rs` wires it in like the Commit tool.
- Settings get a `[github]` section and a GitHub pane.

**Tech Stack:** Rust, egui, egui_phosphor, serde_json, the `gh` CLI.

**Spec:** `docs/superpowers/specs/2026-12-26-github-integration-design.md`

## Global Constraints

- No tokens stored, and no sign-in flow. Everything goes through `gh`, via
  `run_gh` (10 s time limit, `locked::lock_down`, `GH_PROMPT_DISABLED=1`).
- No `gh` call on the UI thread. None while the switch is off, or while the
  panel is hidden (apart from Settings' **Check again** and the GitHub
  page's first showing).
- Nothing changes on GitHub without a confirmation dialog: Approve, Request
  changes, Comment, Merge, Ready, Close.
- `[github]` defaults: `enabled = true`, `welcome_badges = true`,
  `panel = true`, `refresh_minutes = 2` (choices 1, 2, 5, 15),
  `merge_method = "squash"`.
- Copy, exactly as the spec gives it: "GitHub integration", "Badges on the
  Welcome screen", "Pull Requests panel", "Check for changes every", "ackyDevelop keeps no tokens of its own",
  "No open pull requests", "None of yours", "Nothing to review", "No closed pull requests",
  "This project isn't on GitHub", "Install the GitHub CLI (gh) to see pull requests",
  "Sign in with `gh auth login` to see pull requests".
- No Claude attribution in commits. The work happens on branch
  `github-panel` and goes in by PR.

## Review Focus

1. **A repository with several remotes, or no default repo for `gh`:** gh
   fails without prompting, and the panel shows gh's message as the problem
   line. It must not hang.
2. **Switching the integration off while the panel is open or loading:** the
   panel closes, any load in progress is discarded, and no further `gh`
   calls happen.
3. **Check out with local edits that would be overwritten:** gh's refusal is
   shown. Nothing is stashed, and open files were saved first.
4. **A title or branch with odd text** (very long, emoji, RTL): it's
   ellipsised on one line and never breaks the row layout.
5. **Request changes or Comment with blank text:** the main button stays
   disabled, so `--body ""` is never sent.

---

### Task 1: Shared `github` module, settings, and Welcome gating

**Files:**
- Create: `src/github.rs`
- Modify: `src/main.rs` (`mod github;`), `src/project_stats.rs`,
  `src/settings.rs`, `src/app.rs`, `src/panels/welcome.rs`

**Interfaces:**
- Produces:
  - In `github.rs`:
    - `pub fn run_gh(dir: &Path, args: &[&str]) -> Option<(bool, Vec<u8>)>`
      and `pub fn gh_binary() -> Option<PathBuf>` (moved as they are).
    - `pub fn on_github(remotes: &str) -> bool` (moved).
    - `pub enum GhHint` (moved, re-exported from `project_stats` as
      `pub use crate::github::GhHint;` so existing paths compile).
    - `pub fn is_github_repo(dir: &Path) -> bool`
      (`git remote -v` combined with `on_github`).
  - In `settings.rs`:
    - `pub struct GitHub { pub enabled: bool, pub welcome_badges: bool, pub panel: bool, pub refresh_minutes: u32, pub merge_method: MergeMethod }`,
      with a hand-written `Default` and a `Settings.github` field.
    - `GitHub::badges_on(&self) -> bool` and `GitHub::panel_on(&self) -> bool`
      (each ANDed with `enabled`).
    - `#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "lowercase")] pub enum MergeMethod { #[default] Squash, Merge, Rebase }`.
  - `ProjectStats::set_github(&mut self, on: bool)`. When it's off:
    - `badges()` leaves out the PR and issue badges.
    - `gh_hint()` returns `None`.
    - `refresh` skips the network half.

- [ ] **Step 1: Write the failing tests.**
  - `settings::tests::github_defaults`: `GitHub::default()` gives
    `enabled`, `welcome_badges` and `panel` true, `refresh_minutes == 2` and
    `merge_method == MergeMethod::Squash`.
    `toml::from_str::<Settings>("[github]\nenabled = false\n")` gives
    `!badges_on()`, `!panel_on()` and `welcome_badges` still true.
  - `project_stats::tests::github_off_hides_pr_and_issue_badges_and_the_hint`:
    `set_for_test` with `prs: Some(3)`, `issues: Some(2)`,
    `problems: Some((1, 0))`, `gh_failed: Some(GhHint::SignIn)`.
    - On: the badges include `icon::GIT_PULL_REQUEST` and `gh_hint()` is
      `Some`.
    - After `set_github(false)`: no PR or issue badge, the error badge is
      still there, and `gh_hint()` is `None`.
  - `project_stats::tests::github_off_never_asks_gh`: a git repository with
    a `github.com` remote. After `set_github(false)` and `refresh` (wait
    for `running` to clear), `saved(..).gh_checked == 0`.
- [ ] **Step 2: Run** `cargo test github_` and expect compile errors.
- [ ] **Step 3: Implement.**
  - Move the helpers.
  - Add a `github: bool` field to `ProjectStats` (the `Default` is `true` by
    hand, or store it as `github_off`) and clone it into the worker before
    the network loop.
  - In `app.rs`, before `self.project_stats.refresh(..)`, call
    `self.project_stats.set_github(self.settings.github.badges_on())`.
  - Add `github` to the `Settings` destructure in `settings_window::groups`
    (it's an exhaustive pattern).
- [ ] **Step 4: Run** `cargo test` (skipping `terminal::shell`, which fails
  in this environment before any change) and expect it to pass.
- [ ] **Step 5: Commit** "One GitHub switch: the Welcome badges follow it".

### Task 2: The pull request model, `src/github/pulls.rs`

**Files:**
- Create: `src/github/pulls.rs`, as `pub mod pulls;` in `github.rs`

**Interfaces:**
- Produces:
  - `pub struct PullRequest { pub number: u64, pub title: String, pub branch: String, pub author: String, pub is_draft: bool, pub url: String, pub updated_at: String, pub checks: Checks, pub review: Review }`
  - `pub enum Checks { None, Running, Passed, Failed(usize) }`
  - `pub enum Review { None, Wanted, Approved, ChangesRequested }`
  - `pub const FIELDS: &str = "number,title,headRefName,author,isDraft,reviewDecision,statusCheckRollup,updatedAt,url";`
  - `pub fn parse(json: &[u8]) -> Result<Vec<PullRequest>, String>`
  - `#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub enum Tab { Open, Mine, ToReview, Closed }`,
    with `Tab::ALL`, `Tab::label()` ("Open", "Mine", "To review", "Closed")
    and `Tab::empty()` (the spec's four empty lines).
  - `pub fn list_args(tab: Tab) -> Vec<String>`: `pr list` plus the spec's
    per-tab arguments, plus `--json FIELDS`.
  - `pub enum PrAction { Checkout(u64), Approve(u64), RequestChanges(u64, String), Comment(u64, String), Merge { number: u64, method: MergeMethod, delete_branch: bool }, Ready(u64), Close(u64), CreateWeb }`
  - `pub fn action_args(a: &PrAction) -> Vec<String>`
  - `PrAction::done(&self) -> String`, the Activity line: "Checked out #N",
    "Approved #N", "Asked for changes on #N", "Commented on #N",
    "Merged #N", "Marked #N ready for review", "Closed #N", "Opened GitHub to
    create a pull request".
  - `pub fn age(updated_at: &str, now_secs: u64) -> String`, giving "now",
    "Nm", "Nh", "Nd", "Nw", "Nmo" or "Ny". Parse RFC 3339 `YYYY-MM-DDTHH:MM:SSZ` by hand, with
    days-from-civil, so there's no new dependency.

- [ ] **Step 1: Write the failing tests** in `pulls.rs`:
  - `parses_rows_checks_and_reviews`: inline JSON with four PRs:
    1. Every check SUCCESS and APPROVED: `Passed`, `Approved`.
    2. One FAILURE, one SUCCESS, and CHANGES_REQUESTED: `Failed(1)`,
       `ChangesRequested`.
    3. One IN_PROGRESS (conclusion `""`), REVIEW_REQUIRED, draft: `Running`,
       `Wanted`, `is_draft`.
    4. An empty rollup and an empty review decision: `Checks::None`,
       `Review::None`.

    Also check that `author` is read from `author.login`, and that the
    rollup's StatusContext entries (`state` rather than `conclusion`) count:
    FAILURE and ERROR fail, PENDING is running.
  - `bad_json_is_an_error`: `parse(b"nope")` is `Err`.
  - `tab_arguments`:
    - `list_args(Tab::ToReview)` contains `--search` then
      `review-requested:@me`.
    - Closed has `--state closed` and `--limit 30`.
    - Mine has `--author @me`.
    - All of them end with `--json`, `FIELDS`.
  - `action_arguments`:
    - `Merge { 7, Rebase, delete_branch: true }` gives
      `["pr","merge","7","--rebase","--delete-branch"]`.
    - `RequestChanges(3,"fix it")` gives
      `["pr","review","3","--request-changes","--body","fix it"]`.
    - `CreateWeb` gives `["pr","create","--web"]`.
    - `Checkout(5)` gives `["pr","checkout","5"]`.
  - `ages`: with `now` fixed at the seconds for `2026-12-26T12:00:00Z`:
    - `11:59:30Z` gives "now"
    - `10:00:00Z` gives "2h"
    - `2026-12-25T12:00:00Z` gives "1d"
    - `2026-12-12T12:00:00Z` gives "2w"
    - `2026-09-26T12:00:00Z` gives "3mo"
    - `"junk"` gives `""`
- [ ] **Step 2: Run** `cargo test pulls::` and expect compile errors.
- [ ] **Step 3: Implement**, with serde structs matching gh's JSON
  (`#[serde(rename_all = "camelCase")]`).
- [ ] **Step 4: Run** `cargo test pulls::` and expect it to pass.
- [ ] **Step 5: Commit** "Pull requests read from gh, and the gh commands for
  each action".

### Task 3: Settings › GitHub

**Files:**
- Modify: `src/panels/settings_window.rs`, plus
  `src/panels/settings_window/github.rs` (new) for the CLI box

**Interfaces:**
- Consumes: `settings::GitHub`, `github::gh_binary` and `github::run_gh`
  (Task 1).
- Produces:
  - `Pane::GitHub`, placed between VersionControl and About, with icon
    `icon::GITHUB_LOGO` and colour `c.text`.
  - Its group.
  - `check_when(label, help, on, enabled) -> Row`, a tick box drawn disabled
    when `!enabled`.

- [ ] **Step 1: Write the failing test** in `settings_window` tests (or
  `app_tests` if that's where the Settings window is driven):
  `github_pane_has_the_switch_and_its_settings`.
  - Searching for "GitHub integration" finds the row on `Pane::GitHub`.
  - With `enabled = false`, the "Badges on the Welcome screen" row is
    disabled (via whichever harness hook the existing settings tests use;
    if there's none, test that `groups()` gives the GitHub group four rows
    with those labels).
- [ ] **Step 2: Run** it and expect it to fail.
- [ ] **Step 3: Implement.**
  - The group has these rows:
    - "GitHub integration": `check`.
    - "Badges on the Welcome screen": `check_when`.
    - "Pull Requests panel": `check_when`.
    - "Check for changes every": `row` with a combo box of 1, 2, 5 and 15
      minutes, wrapped in `add_enabled_ui(enabled)`.
  - After the groups on that pane, draw `github::cli_box(ui, state)`:
    - It shows "● gh <version> · signed in", "gh not found" or "not signed
      in", its path, and "ackyDevelop keeps no tokens of its own".
    - **Check again** reruns the check.
    - The check runs `gh --version` and `gh auth status --active` on a
      thread, stored in `SettingsUi` as an
      `Option<mpsc::Receiver<CliStatus>>`, and runs once when the page is
      first shown.
- [ ] **Step 4: Run** `cargo test` (skipping `terminal::shell`) and expect
  it to pass.
- [ ] **Step 5: Commit** "Settings › GitHub".

### Task 4: The Pull Requests panel

**Files:**
- Create: `src/panels/pull_requests.rs`
- Modify: `src/panels/mod.rs`, `src/app.rs` (SideTool, the frame, session
  restore, dialogs, outcome), `src/panels/tool_strip.rs`,
  `src/commands.rs` (and `menu.rs` if commands must appear in a menu)

**Interfaces:**
- Consumes: everything from Tasks 1 and 2, `open_url` (made `pub(crate)`),
  `diff::Viewer::open`, `panels::dialog`, `activity`, and `Notices`.
- Produces:
  - `SideTool::PullRequests`, with icon `icon::GIT_PULL_REQUEST` and title
    "Pull Requests".
  - `Cmd::TogglePullRequests`, as `view.pull_requests`, titled "Pull
    Requests", with no shortcut.
  - `pub struct PullRequests` with these methods:
    - `new(root: PathBuf)`
    - `show(&mut self, ui, settings: &GitHub) -> Option<PanelAction>`
    - `poll(&mut self)`
    - `load(&mut self)`
    - `run(&mut self, action: PrAction)`
    - `take_outcome(&mut self) -> Option<(PrAction, Result<String, String>)>`
    - `cancel(&mut self)`
    - `dialog(&mut self, ctx) -> Option<PrAction>`
  - `PanelAction` is one of: `Open(url)`, `Copy(url)`, `Compare(PullRequest)`,
    or `Run(PrAction)` for actions that need no dialog (Checkout,
    CreateWeb).
  - Pure: `fn tool_shown(tool: SideTool, github: &GitHub) -> bool`, used by
    `show_left` and by the frame's check that closes the panel.

- [ ] **Step 1: Write the failing tests.**
  - In `app_tests.rs`, `pull_requests_tool_follows_the_switch`:
    - `tool_shown(SideTool::PullRequests, &on)` is true.
    - With `enabled = false` or `panel = false` it's false.
    - Other tools are always true.
    - In the harness, with `layout.side = Some(PullRequests)` and
      `settings.github.enabled = false`, one frame later `layout.side` is
      `None`.
  - In `app_tests.rs`, `pull_requests_panel_says_when_not_on_github`: a
    project with no remote. Open the panel (`toggle_side`), settle, and the
    UI shows "This project isn't on GitHub" (the harness's text lookup used
    by other panel tests).
  - In `pull_requests.rs` unit tests, `confirm_needs_text`: the dialog
    state's `can_confirm()` is false for `RequestChanges` and `Comment` with
    blank or whitespace text, and true for `Approve`.
- [ ] **Step 2: Run** them and expect them to fail.
- [ ] **Step 3: Implement.**
  - **Worker:** one thread per request. `load` sends the results for the
    current tab and the To review count, the login (cached) and `owner/repo`
    (`gh repo view --json nameWithOwner`, cached) on an `mpsc` channel.
    Problems come back as an enum: `NotGitHub`, `NoGh`, `SignedOut`, or
    `Failed(String)` with gh's stderr.
    - Use `is_github_repo` first, then `gh_binary`. A failed list runs
      `gh auth status --active` to tell SignedOut from Failed.
    - `cancel()` drops the receivers.
  - **Refresh:** reload when the panel is first shown, when a tab changes,
    on ⟳, after an action, and when `refresh_minutes` has passed while it's
    showing (the frame calls `poll` and asks for a repaint after the
    remaining time).
  - **UI:** the spec's layout.
    - Rows in a `ScrollArea`. Each title is a single-line truncated label.
    - Click selects. Double-click or ↵ gives `Open`.
    - The selected row has the **Check out**, **GitHub** and ⋮ buttons.
    - ⋮ and right-click open the menu: Merge is a submenu, and **Mark ready
      for review** shows only for drafts.
    - The footer has `owner/repo` and "Updated Ns/Nm ago".
  - **Dialog:** `PendingConfirm { action, text, method, delete_branch }`.
    - The header is "Approve #N Title?" and so on.
    - Merge has the method radio buttons (defaulting to
      `settings.github.merge_method`) and "Delete the branch" (on).
    - Close uses `Button::Danger`.
    - On confirm, Merge writes `settings.github.merge_method` back.
  - **`app.rs`:**
    - Each frame: if `!tool_shown(side)`, set `layout.side = None` and
      `cancel()`.
    - For `SideTool::PullRequests`, draw `pull_requests::show` the way
      Commit is drawn, and handle `PanelAction`:
      - `Open` calls `open_url` (only for `https://`).
      - `Copy` calls `ctx.copy_text`.
      - `Compare` runs
        `git fetch origin +refs/pull/N/head:refs/remotes/origin/pr/N` on
        `ws.git.read`, then opens
        `diff::Viewer::open(&ws.git, current branch, Some("origin/pr/N"), None)`.
      - Checkout saves files first, runs, and on its outcome calls
        `git.refresh()`, `load_status()` and `file_tree.refresh()`.
    - Outcomes: success goes to `notices.log_only(Kind::Git, action.done(), "")`.
      Failure goes to `notices.error_as(Kind::Git, "GitHub", gh's message)`.
      Either way the list reloads.
    - Session restore: an unknown or hidden tool gives `None`. (The frame
      check covers it.)
  - **`tool_strip::show_left`:** gains a `github: &GitHub` parameter and
    filters with `tool_shown`.
- [ ] **Step 4: Run** `cargo test` (skipping `terminal::shell`), then
  `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check`.
  Expect all of them to pass.
- [ ] **Step 5: Commit** "Pull Requests panel: list, check out, review,
  merge and close through gh".

## Finish

- Run the app (`cargo run -- .`) against this repository, open the Pull
  Requests panel and screenshot it. Then turn the switch off in Settings and
  check that the icon goes and the Welcome badges go.
- Open a PR from `github-panel` to `master` and merge it (the user asked for
  a PR and a merge).
