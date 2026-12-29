# Newer module versions in go.mod and go.work — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Mark `require` lines in go.mod and `use` lines in go.work that have newer module versions with a "!" in the gutter, and update one, all, or the whole workspace from there (#94).

**Architecture:** A new `crate::gomod` module parses go.mod/go.work, orders Go versions, runs the checks (sources A and B behind a `Source` trait, merged) and the updates (behind a `GoRunner` trait) on worker threads. The workspace owns one `gomod::Modules` (cache + updater), turns its results into per-line `Marks` for the active go.mod/go.work tab each frame, and handles the actions the editor view returns. The view draws the marks in the run lane, the hint after the line, the popup and the right-click items.

**Tech Stack:** Rust, egui, serde_json (already a dependency), `std::process::Command` for `go`.

**Spec:** `docs/superpowers/specs/2026-12-29-gomod-updates-design.md`

## Global Constraints

- Same major version only; replaced modules and workspace members never marked.
- Direct "!" `c.orange` on a faint orange disc; indirect dim outlined; hint `→ vX` in the comment colour; go.work hint `5 updates` / `1 update (indirect)`.
- Status bar (option A): left, after the GitHub counts; `↑ 7 updates` counting every go.mod in the project, whatever tab is open; hover lists go.mods; click opens a menu (each go.mod → open it; Update workspace (n) / Update all (n); Check for newer versions); `Checking modules…`, `Updating 2 / 7`, `1 update · 1 failed`; hidden at 0.
- Source A: `go list -m -e -json <path>@latest …` in the module folder. Source B: `go list -m -u -e -json all` with `GOWORK=off`. Timeouts 60 s / 180 s.
- Cache in memory, one hour; re-check on save and on Check for newer versions.
- Update: `go get path@version` per module (go.mod/go.sum restored on failure), then one `go mod tidy` (failure = warning only); `go work sync` after Update workspace. Exact version, no fallback.
- Update/Update all disabled while the go.mod tab has unsaved edits: hover "Save go.mod first".
- Settings › Languages › Go: **Check go.mod for newer versions**, on by default.
- Tests never run real `go` or touch the network (fake `Source`/`GoRunner`); one `#[ignore]` test runs the real thing.
- No Claude attribution in commits.

## Review Focus

- A go.mod with CRLF line endings or a `require` line with a trailing comment other than `// indirect`: must still parse, with right line numbers. (Task 1)
- Pseudo-versions (`v0.0.0-20240101000000-abcdef123456`) and `+incompatible`: never shown as newer when they're older. (Task 2)
- `go list -e` output for a module that failed has an `Error` field and no `Version`: that module adds nothing, the others still count. (Task 3)
- The go.mod tab edited while a check runs: marks are worked out from the current text's lines, so a moved line never gets a stale "!". (Task 6)
- An update run while the tab is dirty must be impossible from every path (popup, menu, palette, status bar). (Task 7)

---

### Task 1: Parse go.mod and go.work

**Files:** Create `src/gomod.rs`, `src/gomod/parse.rs`. Modify `src/main.rs` (`mod gomod;`).

**Interfaces — Produces:**
- `pub struct Require { pub path: String, pub version: String, pub line: usize, pub indirect: bool }`
- `pub struct GoMod { pub requires: Vec<Require>, pub replaced: HashSet<String> }`, `pub fn parse_mod(text: &str) -> GoMod`
- `pub struct Use { pub dir: String, pub line: usize }`, `pub struct GoWork { pub uses: Vec<Use>, pub replaced: HashSet<String> }`, `pub fn parse_work(text: &str) -> GoWork`
- `pub fn is_go_mod(path: &Path) -> bool`, `pub fn is_go_work(path: &Path) -> bool` (file name exactly `go.mod` / `go.work`).

Lines are 0-based. Handles `require (…)` and single-line `require p v`, `use (…)` and `use ./x`, `replace a [v] => …` (both forms, block and single), quoted paths, `//` comments, CRLF.

- [ ] Tests `parses_block_and_single_requires`, `indirect_and_other_comments`, `replace_block_and_single`, `crlf_keeps_line_numbers`, `work_uses_and_replaces` — assert exact `Require`/`Use` values.
- [ ] Implement; `cargo test gomod::parse` passes. Commit.

### Task 2: Go version ordering

**Files:** Create `src/gomod/version.rs`.

**Interfaces — Produces:** `pub fn compare(a: &str, b: &str) -> Ordering` (semver with Go's rules: prerelease < release, pseudo-versions are prereleases, `+incompatible` ignored for ordering, invalid sorts lowest); `pub fn newer(current: &str, candidate: &str) -> bool`; `pub enum Bump { Patch, Minor, Major }`, `pub fn bump(old: &str, new: &str) -> Bump`.

- [ ] Tests: `v1.10.0 > v1.9.9`; `v1.0.0 > v1.0.0-rc.1`; `v0.0.0-20240101000000-abc > v0.0.0-20230101000000-abc`; `v1.2.3 > v1.2.3-0.20240101000000-abc`; `v2.0.0+incompatible == v2.0.0`; `!newer("v1.2.0","v1.1.0")`; `bump("v0.14.0","v0.31.0") == Minor`; `bump("v5.5.5","v5.5.6") == Patch`.
- [ ] Implement; tests pass. Commit.

### Task 3: Sources and merge

**Files:** Create `src/gomod/check.rs`.

**Interfaces — Produces:**
- `pub struct Found { pub version: String, pub time: Option<String> }`
- `pub trait Source: Send + Sync { fn name(&self) -> &'static str; fn ask(&self, dir: &Path, paths: &[String]) -> Result<HashMap<String, Found>, String>; }`
- `pub struct Latest;` (source A), `pub struct Outdated;` (source B) implementing `Source`, each built on `fn parse_list_json(out: &str, want_update: bool) -> HashMap<String, Found>` (decodes the concatenated JSON objects `go list -json` prints; B reads `.Update`, A reads `.Version`/`.Time`; entries with `Error` skipped).
- `pub struct Report { pub updates: BTreeMap<String, Found>, pub sources: Vec<(&'static str, Result<(), String>)> }`
- `pub fn merge(requires: &[Require], skip: &HashSet<String>, answers: &[(&'static str, Result<HashMap<String, Found>, String>)]) -> Report` — per path the highest `Found` that is `newer` than the require's version; paths in `skip` (replaced, workspace members) dropped; a failed answer only records its error.
- `fn go_command(dir, args, env, timeout) -> Result<String, String>` (kills the child after the timeout).

- [ ] Tests from recorded JSON: `latest_json_reads_versions_and_skips_errors`, `outdated_json_reads_update_field`, `merge_takes_highest_and_never_lower`, `merge_ignores_failed_sources_and_skipped_paths`.
- [ ] Implement; tests pass. Commit.

### Task 4: Modules service (cache, rounds, updates)

**Files:** Create `src/gomod/service.rs`; re-export `Modules` from `src/gomod.rs`.

**Interfaces — Produces:**
- `pub trait GoRunner: Send + Sync { fn run(&self, dir: &Path, args: &[&str]) -> Result<String, String>; }`, `pub struct RealGo;`
- `pub struct Modules` with `pub fn new(sources: Vec<Arc<dyn Source>>, go: Arc<dyn GoRunner>) -> Self`, `pub fn real() -> Self`.
- `pub fn tick(&mut self, ctx: &egui::Context)` — takes worker answers.
- `pub fn want(&mut self, dir: &Path, gomod: &GoMod, skip: HashSet<String>, ctx)` — starts a round if none cached or older than an hour; `pub fn refresh(&mut self, dir: &Path)` — next `want` re-checks.
- `pub fn report(&self, dir: &Path) -> Option<&Report>` — the last finished round, or the running round's merge so far if none finished yet.
- `pub fn update(&mut self, dir: &Path, items: Vec<(String, String)>, then: After, ctx)`, `pub enum After { Tidy, TidyAndWorkSync(PathBuf) }`; one run per dir.
- `pub fn line_state(&self, dir: &Path, path: &str) -> LineState`, `pub enum LineState { Idle, Busy, Done, Failed(String) }` (Done clears 2 s after).
- `pub fn discover(root: &Path) -> Vec<PathBuf>` (every go.mod via `project_files::walk`, plus the root go.work if any) and `pub fn watch_project(&mut self, root: &Path, ctx)`: finds them on a worker thread, then `want`s each; `pub fn summary(&self) -> Summary { per_mod: Vec<(PathBuf, usize /*direct*/, usize /*indirect*/)>, total, checking: bool, failed: usize, work: Option<PathBuf> }`.
- `pub fn progress(&self) -> Option<(usize, usize)>`; `pub fn take_finished(&mut self) -> Vec<PathBuf>` (dirs whose run ended, to reload tabs and re-check).
- Activity: `activity::note(Kind::Language, …)` for "7 newer versions in shop/go.mod", each `go …` command, the result; `warn` for tidy failure; `error` for a failed `go get`.
- Update worker: per item copy go.mod/go.sum, `go get p@v`, on Err restore both and mark Failed; after all, `go mod tidy` (Err → warn); then `go work sync` in the workspace dir if asked.

- [ ] Tests with fake source/runner: `first_answer_shows_before_round_ends`, `new_round_keeps_old_report_until_done`, `cache_lasts_an_hour_and_refresh_rechecks`, `update_runs_each_module_then_tidy`, `failed_get_restores_files_and_marks_failed`, `tidy_failure_is_only_a_warning`, `workspace_update_runs_work_sync`.
- [ ] Implement; tests pass. Commit.

### Task 5: Marks and the gutter, hint and popup in the editor view

**Files:** Create `src/editor/view/modules.rs`; modify `src/editor/view.rs` (ViewState field, run-lane drawing, click in run lane, popup, Output field).

**Interfaces — Produces:**
- `pub struct Mark { pub line: usize, pub indirect: bool, pub hint: String, pub tip: String, pub state: LineState, pub popup: MarkPopup }`
- `pub enum MarkPopup { Module { path: String, old: String, new: String, bump: Bump, time: Option<String>, all: usize }, Workspace { dir: String, module: String, list: Vec<(String, String, String, bool)>, total: usize } }` (list: path, old, new, indirect)
- `pub struct Marks { pub marks: Vec<Mark>, pub footer: String, pub dirty: bool }`; `ViewState.modules: Option<Marks>`.
- `pub enum ModAction { Update(usize /*line*/), UpdateAll, UpdateWorkspace, UpdateUse(usize), OpenGoMod(usize), Check }`; `Output.module: Option<ModAction>`.
- Clicking a run-lane "!" opens the popup (not a breakpoint); buttons as in mockups A and C; Update/Update all disabled with hover "Save go.mod first" when `dirty`; spinner for Busy, green tick for Done.
- Right-click group after Paste when `modules` is set: "Update ‹short› to ‹v›" (caret line has a mark), "Update all modules (n)", "Check for newer versions".

- [ ] Tests (view tests with `Preview`): `bang_click_opens_popup_and_update_reports_action`, `dirty_disables_update`, `hint_text_drawn_after_line`.
- [ ] Implement; tests pass. Commit.

### Task 6: Wire into the workspace, status bar, commands and Settings

**Files:** Modify `src/app.rs` (Workspace field `modules: crate::gomod::Modules`), `src/app/workspace.rs` (per-frame: build `Marks` for the active go.mod/go.work tab from its current text + `report`; `want` on open/save; handle `ModAction`; after a finished run `adopt_disk_edit` open tabs and `refresh`), `src/panels/editor.rs` (`EditorState.module_marks`, `module_action`), `src/panels/status_bar.rs` (`pub fn modules_item(summary: &Summary, progress: Option<(usize, usize)>) -> Option<Item>` (left item), `Click::ModuleUpdates`, and `pub fn modules_menu(ctx, at: Rect, open: &mut bool, summary: &Summary) -> Option<ModMenu>` with `pub enum ModMenu { Open(PathBuf), UpdateAll, Check }`), `src/app/draw.rs`, `src/commands.rs` + `src/menu.rs` (`Cmd::UpdateModule` "Update Module", `Cmd::UpdateAllModules` "Update All Modules", `Cmd::CheckModuleUpdates` "Check for Newer Module Versions"; available only on a go.mod/go.work tab), `src/app/actions.rs`, `src/settings.rs` (`Languages.check_module_updates: bool`, default true), `src/panels/settings_window.rs` (checkbox "Check go.mod for newer versions", help "Asks your Go module proxy, as go get does").

- [ ] Tests: `status_bar` unit tests for `modules_item` text/tip/hidden; whole-app tests in `src/app/tests/gomod.rs` with a fake service: `gomod_tab_shows_bangs_and_status_count`, `update_all_from_status_bar_updates_and_reloads`, `gowork_counts_per_use_line`, `switch_off_shows_nothing`, `commands_need_a_gomod_tab`.
- [ ] Implement; `make check` passes. Commit.

### Task 7: Docs, real-go test, verify in the app

**Files:** `docs/plan.md` (row for #94), `docs/design.md`/`docs/architecture.md` (short section), `src/gomod/service.rs` (`#[ignore] real_go_finds_an_update`).

- [ ] Add the ignored real test; run it once with `cargo test -- --ignored real_go` and record the result.
- [ ] `make check`; launch `target/debug/ackydevelop` on a temp module with an old dependency and screenshot the app's own window (markers, popup, update).
- [ ] Commit; push the branch; open the PR "Refs #94"/"Fixes #94".
