# Newer module versions in go.mod and go.work

Mockups (signed off 2026-12-29): https://claude.ai/artifact/PBe8YCtpn3hcyZkSu33Lzm
(A: go.mod markers and popup, B: hover and right-click menu, C: go.work,
D: while updating).

## Why

Keeping dependencies current means running `go list -m -u all` by hand and
reading the output. Ackers wants the editor to show which lines in go.mod
(and go.work) are behind, and to update one or all of them from there.

The over-riding requirement is **reliability**: no line should miss its "!"
because one way of checking failed. So two independent checks run and
their answers are merged. A third (gopls) comes later, behind a switch.

## Goals

- A small "!" in the gutter beside every `require` line in go.mod whose
  module has a newer version, and beside every `use` line in go.work whose
  module has any.
- From the "!", update that module, or update everything (the file, or the
  whole workspace from go.work).
- Never slow down opening or typing in the file.

## Non-goals

- Major version upgrades (v1 → v2, v5 → v6). A v2+ module is a different
  path; Go doesn't call it an update, and neither do we.
- Modules not written in the file (transitive modules missing from go.mod).
  They have no line to mark.
- Retraction and deprecation notices, vulnerability checks (later, maybe).
- Updating `toolchain`, `go` or `tool` lines.

## Anti-goals (a failure even if it works)

- Changing go.mod without a click.
- A "!" that flickers on and off while the checks come in.
- Offering a version older than the one in the file.
- Freezing the editor while Go or the network is slow.

## What you see

### go.mod (mockups A, B)

- **Gutter.** The "!" goes in the run lane (`Gutter::run`, `src/editor/view.rs`),
  which breakpoints and TODO markers use in Go files and which is otherwise
  empty in go.mod. Direct dependencies get an orange filled "!" (`c.orange`
  on a faint orange disc). Lines marked `// indirect` get a dim outlined "!".
  The "!" on the line the popup belongs to is drawn solid.
- **Line hint.** A faint italic `→ v0.31.0` after the version, in the
  comment colour (kept, Ackers 2026-12-29).
- **Hover** on the "!": `v0.14.0 → v0.31.0 · click to update`.
- **Click** opens a popup styled like the change-marker Rollback popup
  (`hunk_popup`): the module path, a MINOR or PATCH chip, the old → new
  version, the release date when known, **Update** (primary) and
  **Update all (n)**, a close button, and a footer with the commands it will
  run and a pkg.go.dev link. Esc closes it.
- **Right-click menu**, in its own group after Paste:
  **Update ‹short path› to ‹version›** (enabled when the caret's line has a
  "!"), **Update all modules (n)**, **Check for newer versions**.
- **Command palette:** the same three commands (registered in
  `src/commands.rs`, so they also reach the menu bar and MCP).
- **Status bar:** see "Status bar" below.

### go.work (mockup C)

- A "!" on each `use` line whose module has updates, with a faint
  `5 updates` hint (`1 update (indirect)` when only indirect ones). Orange if
  any direct module is behind, dim if only indirect ones are.
- Popup: the module's folder and path, then a list of its updates (direct
  first, indirect dimmed), then **Update ./api**, **Update workspace (n)**
  and **Open go.mod**.

### While updating (mockup D)

- The "!" on each line being updated turns into a cyan spinner. Each line
  shows a green tick when its update finishes, then goes blank after about
  two seconds.
- The status bar shows `Updating modules 2 / 7`.
- The Activity window logs the round's summary ("7 newer versions in
  shop/go.mod"), each command run, and the result.
- A module whose update fails keeps its "!"; its popup then shows Go's error
  message (and Activity logs it as an error).

### Status bar (mockup "Status bar: x updates", option A; Ackers 2026-12-29)

- At the **left**, after the GitHub pull-request and issue counts (#92):
  an orange `↑` icon and `7 updates`. It counts the **whole project**:
  every go.mod found in the project (same folders skipped as the file
  walker: hidden, `vendor`, `node_modules`, …), so it shows whatever file
  is open. Hidden when there are none.
- Hover: "7 newer module versions", then one line per go.mod with updates
  (`go.mod · 4 direct, 3 indirect`), then "Click to update or open go.mod".
- Click: a small menu above it: "Newer module versions" (plus
  "· workspace" when there's a go.work), one row per go.mod with its count
  (dim "n indirect" when only indirect), which opens that go.mod; then
  **Update workspace (n)** when there's a go.work, otherwise **Update all
  (n)** (every go.mod in the project, one after another), and **Check for
  newer versions**.
- States: `Checking modules…` with a spinner during the first round
  (before any count is known); `Updating 2 / 7` in cyan with a spinner
  while updating; `1 update · 1 failed` with the icon in red when some
  failed; hidden when nothing is left.
- The project's go.mod files are found again when a go.mod or go.work is
  created, deleted or saved (and when the project opens).

## Rules

- **Indirect dependencies** are marked (dim) and **Update all includes
  them** (Ackers 2026-12-29).
- **Replaced modules** (a `replace` for that path, with or without a
  version, in the go.mod or in the go.work it belongs to) are never marked:
  the version in `require` isn't what's built.
- **Workspace members** (a module that is a `use` line of the go.work the
  go.mod belongs to) are never marked either: Go builds them from the local
  folder, so a newer published version is irrelevant. The go.work's `use`
  and `replace` lines therefore feed each member's check.
- `exclude`, `retract`, `toolchain` and `tool` lines are ignored.
- Both forms of require are handled: the `require ( … )` block and the
  single-line `require path vX`.
- A go.mod with unsaved edits: **Update** and **Update all** are greyed out
  with the hover "Save go.mod first". Checking still runs on the saved
  file's requires.

## Finding newer versions: sources, merged

Sources A and B are built now; source C is **later** (Ackers,
2026-12-29): gopls's check_upgrades runs `go list -m -u` itself, so it
mostly fails the same way as B. Build A and B, see how reliable they are,
then add C behind a Settings switch if needed. The merge must take any
number of sources so C drops in without changes.

The sources run in the background for a module (the folder holding the
go.mod). Each is independent; any can fail without affecting the others.

1. **`go list` per module (source A).** Parse the require lines, then run
   one `go list -m -e -json <path>@latest …` in the module's folder. Works
   the same with or without go.work, needs no go.sum and nothing
   downloaded. With `-e`, a module the proxy can't see only fails its own
   entry.
2. **Go's outdated listing (source B).** `go list -m -u -e -json all` in
   the module's folder with `GOWORK=off`. Keep only paths written in the
   file. Slow on a fresh clone and needs downloads; fine as a background
   cross-check.
3. **gopls (source C, later; not in this build).** Send `workspace/executeCommand` with
   `gopls.check_upgrades` (`{"URI": <go.mod uri>, "Modules": [paths]}`).
   gopls answers with diagnostics on go.mod ("‹path› can be upgraded"); the
   target version comes from the matching quick fix ("Upgrade to vX"), via
   `textDocument/codeAction` or the diagnostic's data. This needs go.mod
   opened in gopls with `languageId: "go.mod"` (today `Lsp::sync` always
   sends `"go"`), and a way to send `executeCommand` and read its
   diagnostics apart from the Problems ones. gopls's other go.mod
   diagnostics are dropped (not shown in Problems or as squiggles): only
   the "can be upgraded" ones are kept. If gopls isn't running, this source
   just doesn't answer.

**Merging.** Per module path, the newest version any source reported,
compared as Go compares versions (semver, with pseudo-versions ordered by
Go's rules). Ignored if it's not newer than the file's version. A source
that failed or timed out adds nothing.

**No flicker.** A "!" appears as soon as the first source reports an
update. Later sources can only raise the version shown, never remove a
"!", during a round. A new round (on save, on Check for newer versions, or
when the hour is up) keeps showing the old results until it finishes, then
swaps them in all at once.

**Which source said so.** The popup footer gets a dim second line: "Checked
by go list @latest · go list -u failed: ‹reason›", so a missing answer is
visible.

**When it runs.** For every go.mod in the project when the project opens
and whenever its results are more than an hour old; for one go.mod when
it's saved; for all on Check for newer versions. A
go.work checks each `use` module (sharing the same cache, so opening
api/go.mod afterwards is instant). Results are kept in memory per module
folder, for the app's lifetime. Every source has a timeout (proposed
60 s; source B 180 s).

**Network and privacy.** Sources A and B ask your Go module proxy, the
same as `go get`; your `GOPROXY`, `GOPRIVATE`, `GONOPROXY` and `GOFLAGS`
apply because the commands inherit the environment. A setting in Settings ›
Go, **Check go.mod for newer versions** (on by default), turns all of it
off.

## Updating

- **Update (one module):** in the module's folder, `go get path@version`,
  then `go mod tidy`.
- **Update all (a go.mod):** `go get path@version` once per flagged module,
  one after another (so each line gets its own spinner and tick, and one
  failure doesn't stop the rest), then one `go mod tidy` at the end.
- **Update ./api (from go.work):** the same as Update all for that module.
- **Update workspace:** Update all for each flagged `use` module in turn,
  then `go work sync` in the workspace folder.
- **Exact version.** Update asks for exactly the version shown. If
  `go get` can't find it (say it was only seen by one source), that line fails with Go's
  message; there's no fallback to `@latest`.
- **Failures and rollback.** go.mod and go.sum are copied before each
  module's `go get`. If that `go get` fails, both are put back and the line
  keeps its "!" with the error. If the final `go mod tidy` fails, the
  updates stay (a successful `go get` leaves go.mod and go.sum consistent),
  the lines get their ticks, and Activity logs the tidy error as a warning.
- One update run at a time per module folder; the buttons are disabled
  while one runs.
- **Afterwards** go.mod (and any open go.mod in the workspace) reloads from
  disk as one undoable edit, so ⌘Z restores the text (go.sum isn't rolled
  back; extra go.sum lines are harmless). The change bars show what moved.
  A new check round starts straight away.

## Where it goes (proposal; builder may adjust)

- `src/gomod/`: `parse.rs` (requires, replaces, `use` lines, with
  positions), `version.rs` (Go version ordering), `check.rs` (the
  sources and the merge, background thread like `godoc::Service`),
  `update.rs` (the update queue).
- (Later, source C) `src/lsp.rs`: languageId by file name;
  `execute_command`; code actions for go.mod; check_upgrades diagnostics
  kept apart.
- `src/editor/view.rs`: draw the "!", spinner and tick in the run lane;
  the popup next to `hunk_popup`; hint text after the line; the menu items.
- `src/commands.rs`: `UpdateModule`, `UpdateAllModules`,
  `CheckModuleUpdates`.
- Status bar item, Activity entries (`activity::note/warn/error`),
  Settings › Go toggle.

## Testing

- Unit tests: go.mod and go.work parsing (both require forms, comments,
  replace, CRLF), version ordering (incl. pseudo-versions and
  +incompatible), merging (higher wins, failures ignored, never lower).
- Each source's output parsing, from recorded `go list` JSON.
- Whole-app tests (`src/app/tests/gomod.rs`) with a fake checker and fake
  updater injected, so no test touches the network: "!" appears, popup
  buttons by AccessKit `Click`, Update all runs per line, a failure keeps
  its "!", unsaved go.mod disables Update, status bar count and click.
- One ignored-by-default test that runs real `go` against a temp module.

## Approaches considered

1. Only `go list path@latest` (A). Simple and works in workspaces, but a
   single failure path.
2. Only Go's outdated listing (B). Covers more than the file shows; slow,
   needs downloads and a correct go.sum.
3. Only gopls check_upgrades (C). Reuses gopls; needs new LSP plumbing,
   doesn't cover go.work.

**Chosen: merge several sources for reliability** (Ackers, 2026-12-29):
A and B now, C later behind a switch once A and B have been seen in use.

## Calls I made (check these)

- Settings toggle, on by default.
- Status bar "Update all" with no go.work updates every go.mod in the
  project in turn.
- One-hour cache, in memory only.
- Replaced modules are never marked.
- Update is disabled while go.mod has unsaved edits.
- Per-module `go get` for Update all (progress and isolation over speed).
- The "which source said so" footer line in the popup.
- Timeouts: 60 s, 180 s for source B.
- Workspace members and go.work `replace` targets are never marked.
- gopls's other go.mod diagnostics are dropped (when source C comes).
- Update uses the exact version shown, no fallback.
- go.mod/go.sum restored when a `go get` fails; a tidy failure is only a
  warning.
