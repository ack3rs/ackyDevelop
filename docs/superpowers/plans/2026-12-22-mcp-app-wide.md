# One app-wide MCP server (#28) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One MCP server per app that routes each call to the window with the call's project open, and refuses everything else; plus the six left-over multi-window bugs.

**Architecture:** A pure routing module decides which open project a call is for (by name for HTTP, by folder for the bridge). The server tags each `Call` with a `Target` and keeps a list of open projects for the bridge's probe. `Host` is split: the server half moves up to `AckyDevelop`; the per-window half (questions, jobs, "always", started tabs) stays in each `WindowState` and receives calls the app routes to it.

**Tech Stack:** Rust, egui 0.38 / eframe, std sockets, serde_json. Tests: `cargo test` (unit + `src/*_tests.rs` harnesses), `tests/mcp.rs`.

**Spec:** docs/superpowers/specs/2026-12-22-mcp-app-wide-design.md

## Global Constraints

- Never bounce the Dock icon: no `RequestUserAttention`. Notifications are fine.
- No path in a URL or a setting. Error texts list open projects **by name only**.
- Never guess: ambiguous or unmatched calls are refused.
- The secrets check (`mcp::secrets`, applied in `host::answer`) stays on every answer, refusals included.
- Keys only in global settings; the token stays there.
- No Claude attribution in commits.
- After `git add src` always run `git reset -q -- "src/panels/plugin_editor 2.rs"`. Never touch the user's three untracked files.
- `rustfmt` only the files you changed; float_tests.rs and mcp_tests.rs have older unformatted parts: format only the lines you wrote (run `rustfmt --check` and apply only your hunks).
- Exact texts (from the spec):
  - `"{name} isn't open in ackyDevelop. Open projects: {a, b}"`
  - `"No project is open in ackyDevelop"`
  - `"More than one open project is called {name}"`
  - `"{folder name} isn't in a project open in ackyDevelop. Open projects: {a, b}"`
  - `"Two copies of ackyDevelop have this project open"`
  - `"Restart your MCP client: it's using an older ackyDevelop"`
  - Missing `?project` (builder's text): `"Name the project in the URL: add ?project=<project name>, the name of its folder"`

## Review Focus

1. A project closed (or its window closed) between routing and running: the call is answered "The project was closed", never run in another window. → Task 4 test `closing_a_window_answers_its_waiting_calls`.
2. Percent-encoded and odd names in `?project=` (`my%20api`, `a%2Fb`, empty `project=`): decoded, matched exactly, empty treated as missing. → Task 2 test `the_project_in_the_url_is_decoded`.
3. "Always for this session" granted in one window must not allow anything in another. → Task 4 test `always_in_one_window_allows_nothing_in_another`.
4. MCP switched off with calls waiting in a hidden or background window: all answered "turned off". → Task 4 test `turning_it_off_answers_every_window`.
5. The bridge's folder sits in a subfolder of a project, with a nested project open too: innermost wins. → Task 1 test `the_innermost_project_wins`.

---

### Task 1: Routing rules

**Files:**
- Create: `src/mcp/route.rs` (with `#[cfg(test)] mod tests` inside)
- Modify: `src/mcp/mod.rs` (add `pub mod route;`)

**Interfaces:**
- Produces:
  - `pub enum Target { Name(String), Folder(PathBuf) }` (Debug, Clone, PartialEq)
  - `pub struct Open<K> { pub key: K, pub name: String, pub path: PathBuf }`
  - `pub fn route<K: Copy>(open: &[Open<K>], to: &Target) -> Result<K, String>`
  - `pub fn depth(project: &Path, folder: &Path) -> usize` — components of `project` if `folder` is in it, else 0.
  - `pub fn names<K>(open: &[Open<K>]) -> String` — `"a, b"`, sorted, deduplicated.

- [ ] **Step 1: Write failing tests** in route.rs: `a_name_finds_its_project`, `an_unknown_name_is_refused_listing_names_only` (text exact; asserts no `/` in it), `nothing_open_says_so`, `two_projects_with_one_name_are_refused`, `a_folder_in_a_project_finds_it`, `the_innermost_project_wins` (open `/p/one` and `/p/one/two`, folder `/p/one/two/src` → key of two), `a_folder_in_no_project_is_refused` (text uses the folder's last component, e.g. `"elsewhere isn't in a project open in ackyDevelop. Open projects: one"`).
- [ ] **Step 2:** `cargo test mcp::route` → FAIL (module missing).
- [ ] **Step 3:** Implement. Name match is exact; folder match by `depth`, max wins, 0 means none.
- [ ] **Step 4:** `cargo test mcp::route` → PASS.
- [ ] **Step 5:** Commit "MCP: routing rules for one app-wide server".

### Task 2: The server tags calls and refuses the untargeted

**Files:**
- Modify: `src/mcp/server.rs` (and its tests module)

**Interfaces:**
- Consumes: `route::{Target, depth}`.
- Produces:
  - `Call { client, tool, args, reply, gone, pub to: Target }`
  - `Server::set_projects(&self, open: Vec<(String, PathBuf)>)` (replaces `set_project`)
  - Bridge socket protocol: probe line `{"folder": "/x"}` → `{"depth": n, "names": [..]}`; old probe `{}` → `{"project": null}`; call line `{"client","tool","args","folder"}`; a call line without `folder` → `{"error": "Restart your MCP client: it's using an older ackyDevelop"}` without reaching the app.
  - HTTP: `?project=<name>` read from the request target, percent-decoded; empty = missing. A `tools/call` with none is answered with the missing-project text (as a tool error) without reaching the app; other methods work as before.
  - AddrInUse text becomes `"Port {port} is in use, perhaps by another app"`.

- [ ] **Step 1: Failing tests** (server.rs tests): `http_calls_need_a_project_in_the_url` (POST tools/call without `?project` → error text above, sink never called; `initialize` still works), `http_calls_carry_the_projects_name` (`/mcp?project=scansan-api` → `Call.to == Target::Name("scansan-api")`), `the_project_in_the_url_is_decoded` (`my%20api` → `"my api"`; `project=` → missing text), `the_bridge_probe_answers_how_deep_the_folder_is` (set_projects with `/p/one`; probe `/p/one/src` → depth 2 on `/p/one`… assert `depth == route::depth`, names `["one"]`), `an_old_bridge_is_told_to_restart` (call line without folder → that error; sink never called). Update existing tests that build `Call` or use `set_project`.
- [ ] **Step 2:** `cargo test mcp::server` → FAIL.
- [ ] **Step 3:** Implement. `Shared.project` → `projects: Mutex<Vec<(String, PathBuf)>>`. `Shared::call` takes `to: Target`.
- [ ] **Step 4:** `cargo test mcp::server` → PASS (bridge tests may fail until Task 3; mark which).
- [ ] **Step 5:** Commit with Task 3 if the bridge tests need it (one commit "MCP: calls name their project; bridge sends its folder").

### Task 3: The bridge probes with its folder and picks by depth

**Files:**
- Modify: `src/mcp/bridge.rs`, bridge tests in `src/mcp/server.rs`

**Interfaces:**
- Consumes: probe/call line formats from Task 2.
- Produces: `fn choose(editors: Vec<Editor>, folder: &Path) -> Result<Editor, String>` where `Editor = (usize /*depth*/, Vec<String> /*names*/, BufReader<UnixStream>)`.

- [ ] **Step 1: Failing tests:** rewrite `the_bridge_finds_the_window_with_the_clients_project` as two servers (two copies) with `/p/one` and `/p/one/two` → innermost; `two_copies_with_the_same_project_are_refused` (text exact); `a_folder_in_no_open_project_is_refused_even_with_one_copy` (text lists names); calls carry `folder` (the sink's `Call.to == Target::Folder(folder)`).
- [ ] **Step 2:** `cargo test mcp::` → FAIL.
- [ ] **Step 3:** Implement: probe every socket with `{"folder"}`; max depth wins; tie at max > 0 → refuse; max 0 → refusal listing all names (dedup, sorted); no sockets → today's text. Send `folder` with each call.
- [ ] **Step 4:** `cargo test mcp::` → PASS.
- [ ] **Step 5:** Commit.

### Task 4: One host for the app, calls for each window

**Files:**
- Modify: `src/mcp/host.rs`, `src/app_window.rs`, `src/app.rs`, `src/panels/status_bar.rs`, `src/mcp_tests.rs`, `src/float_tests.rs`, `tests/mcp.rs` (+ its support code if it builds `?project`/folder)

**Interfaces:**
- Consumes: `route::{route, Open, Target}`, `Call.to`, `Server::set_projects`.
- Produces:
  - `pub struct Host` (app-wide): `set_dir`, `sender` (test), `http`, `is_on`, `sync(ctx, settings, open: Vec<(String, PathBuf)>) -> bool` (true when it stopped a running server this frame), `take_calls(&self) -> Vec<Call>`.
  - `pub struct WindowCalls` (per window, `WindowState.mcp`): `take(&mut self, call: Call)`, `reset(&mut self, why: &str)`, `poll(ctx, ws, settings, state) -> Vec<Cmd>`, `show(...) -> Option<Cmd>`, `is_waiting()`.
  - `pub(crate) fn answer(call: &Call, answer: Answer)` (secrets-hiding, as now).
  - `AckyDevelop.mcp: Host`; `AckyDevelop::route_mcp(&mut self, ctx)` called at the top of `frame` and of `logic`: sync with the open projects (root if `root_open`, `others`; Workspace screens only, not closed), stop → reset every window with "The MCP server was turned off"; then route each call with `route::route` keyed by `ViewportId`, `take` into that window and `ctx.request_repaint()`; refusals answered with `answer`.
  - A question for a window: if any viewport of the app is focused (`ctx.input(|i| i.raw.viewports.values().any(|v| v.focused == Some(true)))`) and this one isn't, send `ViewportCommand::Focus` to it once per question; if the app isn't focused, post the notification as now and do not focus (ruling: never steal focus from another app).
  - Closing a window (before it's dropped in `arrange_windows`, and the hidden-root replacement) → `reset("The project was closed")`.

- [ ] **Step 1: Failing tests:**
  - mcp_tests.rs: helper `send` now goes through `app.mcp.sender()` with `to: Target::Name(<project name>)`; existing tests keep passing unchanged otherwise. New: `a_call_for_a_project_not_open_is_refused`.
  - float_tests.rs (windowed harness, two projects): `calls_go_to_the_window_with_their_project` (read a file unique to each project), `always_in_one_window_allows_nothing_in_another`, `a_question_for_a_background_window_brings_it_forward_and_shows_there`, `closing_a_window_answers_its_waiting_calls`, `with_no_windows_the_server_runs_and_refuses_then_works_again` (close all; `is_on`; call → "isn't open"; reopen; call works), `turning_it_off_answers_every_window`.
- [ ] **Step 2:** `cargo test` → FAIL (compile errors first, then the new tests).
- [ ] **Step 3:** Implement the split. Move `reset` calls at app.rs (project closed / another opened) to `self.win.mcp`. `is_waiting` in `logic` reads the window's part. Status bar and `settings_ui.mcp` read `self.mcp`. Update `tests/mcp.rs` so HTTP uses `?project=<name>` and the bridge runs in the project folder.
- [ ] **Step 4:** `cargo test` and `cargo test --test mcp` → PASS.
- [ ] **Step 5:** Commit "MCP: one server for the app; each window answers for its project".

### Task 5: Settings and README show the URL with the project

**Files:**
- Modify: `src/panels/settings_window.rs` (`SettingsUi.mcp_project: Option<String>`), `src/app.rs` (fill it from the focused window), `src/mcp_tests.rs`, `docs/README.md` (MCP section)

- [ ] **Step 1: Failing test** `settings_show_the_url_for_the_project_you_are_in`: label text `http://127.0.0.1:<port>/mcp?project=<name>`; with no project, `?project=<project name>` plus the help line `"Put the project's folder name after ?project="`.
- [ ] **Step 2:** run → FAIL. **Step 3:** implement. **Step 4:** PASS.
- [ ] **Step 5:** README: the URL with `?project=<name>`, name only (never the path), calls refused for projects not open, one server for the app (drop "the first has the port"). Commit.

### Task 6: Close Window greyed with no windows (bug 4)

- [ ] Failing test in float_tests: with no windows, `commands::available(Cmd::CloseWindow, &state)` is Err / the menu item disabled. Add `State.window_open: bool` (or reuse an existing field) and `need(s.window_open, "No window open")`. Implement, pass, commit.

### Task 7: Plugin Editor from Settings with no windows (bug 5)

- [ ] Failing test in float_tests: `no_windows`, open Settings, request `OpenPluginEditor` → a window shows the Welcome Plugins page (`Screen::Welcome(w)` with `w.plugins.is_some()`). Implement: when `nothing_shown()`, open a window (`open_window(ctx, None)`) and push `Action::PluginEditor` to it. Pass, commit.

### Task 8: Cancelled Quit keeps Don't Save windows' tabs (bug 2)

- [ ] Find where Don't Save during `Leave::Quit` clears tabs before the quit completes. Failing test in float_tests: two windows with unsaved edits; Quit; Don't Save in the first; Cancel in the second → the first still has its tabs and unsaved text. Fix so discarding happens only when the quit goes ahead. Pass, commit.

### Task 9: Window commands from a floated tab (bug 3)

- [ ] Find where a window command from a floated tab focuses the main window first. Failing test in float_tests: floated tab focused, a window command (e.g. the Window menu's other window, or Close Window) → no `ViewportCommand::Focus` sent to the tab's main window before acting. Fix, pass, commit.

### Task 10: Blank frame when waking from no windows (bug 1)

- [ ] Reproduce in a test (no windows → New Window/Open Recent → the first rendered frame of the root shows content, not a blank). If it can't be reached by the harness, rule and ledger it, fix by requesting an extra repaint after `Visible(true)`, and note a manual check. Commit.

### Task 11: Root NSWindow lookup (bug 6)

- [ ] `menu.rs` takes `windows.firstObject()` as the root. Replace with the window whose content view belongs to the root viewport (e.g. `mainWindow`/`keyWindow` at install, falling back to `firstObject`), or match by egui's root window number if available. No harness: ledger a ruling and a manual check. Commit.

### Finish

- [ ] `cargo clippy --all-targets` clean; `cargo test`; `cargo test --test mcp`.
- [ ] Whole-branch review (fresh reviewer), fix Critical/Important test-first.
- [ ] Merge the branch into master locally (user: "Commit all to master"). Don't push.
