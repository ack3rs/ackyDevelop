# ackyDevelop: next features, split and ordered

> **Superseded for tracking.** From 2026-12-12 the to-do list is the GitHub
> issues, summarised and ordered in the [current plan](plan.md). This file keeps the original
> design notes.
>
> **Status (2026-12-15):** everything here has shipped except F7 (releases,
> [#7](https://github.com/ack3rs/ackyDevelop/issues/7)). Later decisions win
> over this text, e.g. no Windows build and a notarised macOS app.

Source: Ackers' list of 2026-12-12. The shell and file editing steps are
complete. All six [custom editor phases](2026-12-12-editor-widget-design.md#progress) are complete.

## Task 1. Look and feel, welcome screen (done)

See `2026-12-12-look-and-feel.md`. Islands layout, title bar, tool strips,
placeholder panels, and the welcome screen of recent projects grouped by
folder. It also covers most of F1: the palette is in `src/theme.rs`.

## F1. Theme and colours (mostly done in task 1)

One `Theme` struct in `src/theme.rs`, applied to egui `Visuals` at startup and
used by the syntax highlighter.

| Role             | Colour    |
|------------------|-----------|
| Default text     | `#FCFCFA` |
| Background       | `#2D2A2E` |
| Deleted / errors | `#FF6188` |
| Comments         | `#A9DC76` |
| Variables        | `#AB9DF2` |
| Strings          | `#FF66F0` |
| Parameters       | `#FC9867` |
| Cyan (functions, types, HTML tags) | `#78DCE8` |

Derived shades (panels, selection, current line, gutter) are computed from the
background so only the eight values above need setting.

**Done when:** the whole window uses the palette, and the theme can be swapped
in one place.

## F2. Settings window, macOS System Settings style (done)

Built as described below. Panes: Appearance, Editor, Terminal,
Go/HTML/HTMX, About. Colours, font sizes and wrapping apply live. The
editor also applies tab width and spaces. Terminal and language settings
take effect when F4 and F5 land. Every UI shade comes from the eight palette colours
(`theme::Colours::from_palette`). Esc or ⌘W closes the window.

Original brief:

- Opens with Cmd+, (and a menu item), as its own window (egui viewport).
- Left: search field, then a sidebar of categories with coloured icons.
- Right: grouped, rounded sections; each row is label on the left and control
  on the right.
- First categories: Appearance (theme colours), Editor (font, size, tab
  width), Terminal (shell, font), Languages (Go, HTML/HTMX options).
- Saved to `~/Library/Application Support/ackyDevelop/settings.toml`
  (`serde` + `toml`), applied live.

**Done when:** changing a colour or font size updates the editor straight away
and survives a restart.

## F3. Editor foundation (shell step 2, plus highlighting) — complete

The custom editor handles all tabs. Its gutter numbers the first display row
of each logical line when wrapping is enabled. It supports multiple carets,
incremental syntax colouring, selected-text matches and parser error underlines.
See the [editor design](2026-12-12-editor-widget-design.md) for the six migration phases.

The [user guide](README.md) covers file operations, supported languages and
Go template actions. Imported Go packages now offer member suggestions on
dot, including aliases and module dependencies. The project index and gopls integration shipped in #13. Ranked Go suggestions and the clickable index status display shipped in #22.

Original brief:

Needed before F4 and F5 are worth much.

- Open folder, file tree in the Navigator, tabs, Cmd+S.
- Syntax highlighting with tree-sitter (Go, HTML, CSS, JS, Go templates),
  coloured from the F1 theme.
- A completion popup hook in the editor. egui's `TextEdit` gives little
  control over this, so expect to replace it with a custom editor widget
  (cursor, selection, layout per line) at this point.

**Done when:** a real Go/HTMX project can be opened, browsed, highlighted and
edited.

## F3a. Notice files changed on disk (done, #1)

Built as below, with these choices: open files are checked every 2 s and
when the window regains focus (polling; a watcher can replace it later).
Overwrite on a conflict writes without asking again; "Keep Mine" on the bar
marks the disk version as seen so the next ⌘S overwrites it. Save As writes
straight away, because the save dialog already confirmed replacing a file.

Original brief:

**Problem:** the editor reads a file once on open and never checks it again.
If git (`checkout`, `pull`, `stash`), gofmt/goimports or another app changes
the file, the tab keeps the old text, and ⌘S silently writes it back over the
new version. Switching branches with files open is the likeliest way to hit
it. Until fixed: close or reopen tabs after running git or formatters.

**Fix:**
- Remember each open file's modified time and size when it is loaded or
  saved.
- **Before every save** (⌘S, Save All, save-on-close), compare with what is
  on disk now. If it changed, don't write; ask instead: "“main.go” changed on
  disk" with Reload (lose my edits) / Overwrite / Cancel.
- **While open**, check open files when the window regains focus and every
  couple of seconds (a file watcher can replace the polling later; F5 and F6
  need one anyway).
  - No unsaved edits: reload quietly, keeping the cursor line.
  - Unsaved edits: show a bar above the text: "Changed on disk" with Reload
    / Keep mine.
  - File deleted or renamed: mark the tab (struck-through name) and keep the
    text; ⌘S recreates it.
- Refresh the file tree on the same check, so new and deleted files appear.

**Done when:** with a file open, `git checkout` of another branch updates
the tab (or prompts if edited), and ⌘S never overwrites a newer file without
asking. Covered by unit tests that change a file behind the editor's back.

## F4. Terminal panel

Use [libghostty-vt as the sole terminal engine](plan.md#f4-ghostty-terminal).
Each tab runs a login shell in the project folder through a pseudoterminal.
Ghostty maintains the grid, cursor, modes and scrollback. egui renders the
grid inside the existing bottom panel alongside Problems and Git.
Keep the menu and shortcut in sync with the shared command registry in F8.

**Done when:** `vim`, `htop` and `go test ./...` run correctly in the panel,
with colours from the theme and copy/paste working.

## F5. Go, HTML and HTMX intelligence (largest)

**Background indexer**: a worker thread walks the project on open and on file
change (`notify` crate), parses with tree-sitter, and keeps an in-memory index:

- CSS class names from `.css`/`.scss` files and `<style>` blocks, with file
  and line.
- Go functions, methods, types, and HTTP routes (`http.HandleFunc`,
  `mux.Handle`, chi/echo/gin patterns).
- Go template names (`{{define "x"}}`) and the files they live in.

**Completions in HTML / templates:**

- `class="…"`: CSS classes from the index.
- `hx-*` attributes and their values (`hx-swap`, `hx-trigger` keywords) from a
  built-in HTMX list.
- `hx-get/post/put/delete="…"`: routes found in Go code.
- `{{template "…"}}`: template names.
- Go-to-definition (Cmd+click) for all of the above.

**Go itself:** GoLand-level Go completion means type checking, which we should
not rebuild. Recommended: run `gopls` in the background for `.go` files only
(a narrow LSP client), and use our own index for HTML/HTMX/CSS, where no good
language server gives this cross-file view. This changes the shell design's
"no LSP" non-goal for Go only.

**Done when:** in an HTML template, typing `class="bt` offers `btn` and
`btn-primary` from the project CSS, and `hx-get="/` offers the Go routes.

## F6. First-class Git, GoLand style

Modelled on GoLand's branch widget (screenshots of 2026-12-12). Today the
title bar shows a branch name that does nothing, and the bottom panel has an
empty Git tab (⌘9); F6 makes both work.

**Backend:** run the `git` CLI (`--porcelain` / `-z` output) on a worker
thread rather than linking libgit2. This keeps the user's SSH agent,
credential helpers, hooks, signing and worktrees behaving exactly as they do
in the terminal. A `GitRepo` service owns the repo state (HEAD, branches,
upstream ahead/behind, changed files) and refreshes it on file-watch events
(the `notify` watcher from F5) and on window focus.

### F6a. Status bar and branch popup

- Status bar, right side, in GoLand's order: `line:col`, line endings
  (`LF`), encoding, indent (`2 spaces`), file schema/type, branch
  (`⑂ main`), read-only lock, and a background-task indicator. Each is
  clickable (for example, clicking the indent changes it for that file).
- Clicking the branch (status bar or title bar) opens the **branch popup**:
  - A search field, "Search for branches and actions", that filters
    everything below. Next to it, Fetch and settings buttons.
  - Actions: **Update Project…** ⌘T, **Commit…** ⌘K, **Push…** ⇧⌘K.
  - **New Branch…** ⌥⌘N, **New Worktree…**, **Checkout Tag or
    Revision…**.
  - **Recent**: the last few branches checked out. A favourite star; the
    current branch highlighted; the upstream shown on the right (for example
    `origin/main`).
  - **Local** and **Remote** trees. Branches are grouped into folders by
    prefix (`ci/`, `feat/`, `fix/`).
  - A `›` submenu on each branch: Checkout, New Branch from…, Checkout and
    Rebase onto Current, Rebase Current onto, Merge into Current, Compare with
    Current, Show Diff with Working Tree, Pull/Update, Push, Rename…,
    Delete. Plus incoming/outgoing commit counts.
- Keyboard: arrows, type-to-filter, Enter to check out, → to open a
  submenu.

**Done when:** in a real repo, branches can be switched, created and deleted
from the popup. Search filters branches and actions together.

### F6b. Commit, push, update

- **Commit (⌘K)**: the Git tool window lists changed files as a checkbox tree
  (staged by tick, not by the index), with a message box underneath, an
  Amend toggle, and Commit / Commit and Push buttons. Remember recent
  messages.
- **Push (⇧⌘K)**: a dialog that lists the outgoing commits per branch, with
  their files, and offers force-with-lease and set upstream.
- **Update Project (⌘T)**: fetch, then merge or rebase (a setting). Stash
  local changes automatically and restore them afterwards.
- Errors (rejected push, hook failures) appear as a notification with the
  git output.

### F6c. In the editor

- Gutter change markers: added, modified and deleted, coloured from the
  theme. Clicking one shows a popup of the old text, with Rollback.
- A side-by-side **diff viewer** used by commit, compare and history.
- Annotate (blame) as a gutter toggle.

### F6d. Log and conflicts

- The **Log** tab: a commit graph, filters (branch, author, path, text), and
  details of the selected commit.
- **Merge conflicts**: a list of conflicted files and a three-pane resolver
  (theirs | result | yours), with per-hunk accept.
- **Worktrees**: list, open in a new window, remove.

**Done when:** a normal day's work needs no terminal git: branch, commit,
push, update, review a diff, and resolve a simple conflict.

## F7. Releases: `make release`, CI builds, Homebrew (like ackyEdit)

> Built 2026-12-17 (#2): see [Releasing a version](README.md#releasing-a-version-2).
> Since then: notarised with a Developer ID; no Windows; a Cask for macOS and a
> Formula for Linux; the branch is `master`; macOS is Apple silicon only
> (no Intel Macs, 2026-12-17); Linux packages come later.

Copy ackyEdit's flow (its `Makefile` `release` target and
`.github/workflows/build.yml`), adapted for a Rust GUI app.

- **`make release`**: bump the patch version in `Cargo.toml` (and
  `Cargo.lock`), commit "Release vX.Y.Z", tag `vX.Y.Z`, push the commit and
  tag. Refuse if the tree is dirty or not on `main`. `make release
  PART=minor|major` for bigger bumps.
- **GitHub Actions `build.yml`**, on push to `main`, pull requests and `v*`
  tags:
  - `test`: `make check` (clippy, fmt, tests) on macOS and Linux.
  - `dist` (matrix): macOS arm64 and x86_64 (`ackyDevelop.app` zipped, plus a
    universal build if simple), Linux x86_64 and arm64 tarballs, Windows
    x86_64 zip. Upload artifacts; write `SHA256SUMS`.
  - On tags: `gh release create vX.Y.Z` with the archives and `SHA256SUMS`,
    notes generated.
  - `homebrew`: update `ack3rs/homebrew-tap` with the new version and
    checksums (same `HOMEBREW_TAP_TOKEN` secret and skip-if-unset behaviour
    as ackyEdit), via a `scripts/homebrew-*.sh` generator.
- **Brew install**: `brew install ack3rs/tap/ackydevelop`.

**Decisions needed:**
- Formula or Cask? ackyEdit is a CLI, so it ships as a Formula. ackyDevelop is
  a GUI `.app`, which Homebrew normally ships as a **Cask** (installs to
  /Applications). A Formula would install only the bare binary on PATH.
  Recommended: Cask for macOS; Linux users use the tarball.
- Signing: the `.app` is ad-hoc signed today, so Gatekeeper will block a
  downloaded copy unless it is notarized (Apple Developer ID, $99/yr) or
  installed with `--no-quarantine`. **Decided (2026-12-12): stay ad-hoc
  signed for now; the repo stays private until the project is more mature,
  and notarization is revisited when it goes public.**
- Windows: build it in CI from day one, or later?

**Done when:** `make release` on a clean `main` produces a GitHub release
with macOS, Linux and Windows builds, and `brew install` (or `brew install
--cask`) of the new version works.

## F8. Native menu bar (standard macOS menus)

A real macOS menu bar, laid out the way Mac users expect (Apple's Human
Interface Guidelines), so every command can be found and its shortcut
learned there. Today the app only has the minimal menu winit provides.

**Menus** (items not built yet are shown disabled until their feature lands):

- **ackyDevelop**: About ackyDevelop · Settings… ⌘, · Services ▸ ·
  Hide ackyDevelop ⌘H · Hide Others ⌥⌘H · Show All · Quit ackyDevelop ⌘Q
- **File**: New File ⌘N · Open… ⌘O · Open Recent ▸ (recent projects,
  Clear Menu) · Close Tab ⌘W · Close Project ⇧⌘W · Save ⌘S ·
  Save As… ⇧⌘S · Save All ⌥⌘S · Revert to Saved · Reveal in Finder
- **Edit**: Undo ⌘Z · Redo ⇧⌘Z · Cut ⌘X · Copy ⌘C · Paste ⌘V ·
  Select All ⌘A · Find ▸ (Find ⌘F, Find Next ⌘G, Find Previous ⇧⌘G,
  Replace ⌥⌘F, Find in Files ⇧⌘F) · Comment Line ⌘/ · Indent ⌘] ·
  Outdent ⌘[ · Duplicate Line ⌘D · Emoji & Symbols (system)
- **View**: Project ⌘1 · Terminal ⌃` · Problems ⌘6 · Git ⌘9 ·
  Show Status Bar · Wrap Lines · Zoom In ⌘+ · Zoom Out ⌘− · Actual Size ⌘0 ·
  Enter Full Screen ⌃⌘F
- **Go**: Search Everywhere ⇧⇧ · Go to File ⇧⌘O · Go to Line ⌘L ·
  Back ⌃− · Forward ⌃⇧− · Next Tab ⇧⌘] · Previous Tab ⇧⌘[
- **Run**: Run ⌃R · Debug ⌃D · Build ⌘B · Stop ⌘. (enabled with run
  configurations, later)
- **Window**: Minimize ⌘M · Zoom · Bring All to Front · list of open
  windows (main, Settings)
- **Help**: Search (system) · ackyDevelop Help · Keyboard Shortcuts ·
  Report an Issue… (opens the GitHub issues page) · Release Notes

**Approach:**
- Use the `muda` crate (the native menu library Tauri uses; works with
  winit). Build the menu once at start-up; menu clicks arrive on
  `MenuEvent::receiver()`, polled each frame and turned into the existing
  `Action`s, so the menu, shortcuts and buttons all run the same code.
- **One place for shortcuts.** On macOS the menu's key equivalents fire
  before the window sees the key, so move ⌘O/⌘S/⌘W/⌘N/⌘,/⌘1 from
  `consume_shortcut` calls in `app.rs` to menu items, keeping one shortcut
  table (also used for the Keyboard Shortcuts help page and tooltips).
- **Keep state in sync.** Enable/disable items each frame from app state
  (Save off with no tab, Close Project off on the welcome screen); rebuild
  Open Recent when the recent list changes; tick View items that are on.
- **Use the system's own items** where they behave correctly (Services,
  Hide, Show All, Minimize, Zoom, Full Screen, Emoji & Symbols).
- **But not for Quit, Cut, Copy, Paste, Undo, Redo, Select All.** The
  system versions bypass the app: Quit would skip the unsaved-changes
  prompt, and Cut/Copy/Paste send Cocoa `copy:`/`paste:` messages that
  winit's view doesn't handle, which would break copy and paste in the
  editor. These are custom items that call our own actions. Check this
  early with a spike.
- **Linux and Windows:** `muda` supports Windows; on Linux it needs GTK,
  which egui doesn't use. Fallback for both: the same menu model drawn as
  an in-window menu bar (or a ☰ button in the title bar).

**Depends on:** some items need other work first (Undo/Redo, Find,
Comment Line, Duplicate Line need the custom editor widget #2; Run needs run
configurations; Terminal needs F4). The menu can ship before them with
those items disabled.

**Done when:** every menu above exists with the standard shortcuts; items
are enabled only when they work; ⌘Q with unsaved changes still asks;
copy/paste and undo still work in the editor; Open Recent lists recent
projects; and the Window menu lists the Settings window when it is open.

## F9. Command palette

One searchable box for every command, so nothing needs a mouse or a
remembered shortcut.

- **Open with ⇧⌘P** (and ⇧⌘A, the JetBrains "Find Action" key). A box
  drops from the top-centre of the window over a dimmed backdrop, styled
  like a Settings group: search field, then a list of results.
- **Type to filter, fuzzy.** "svall" finds "Save All", "tgterm" finds
  "Toggle Terminal". Each row shows the command name, its menu or category
  (File, Edit, View, Go, Git…), and its shortcut on the right, so the
  palette also teaches shortcuts. ↑/↓ to move, Enter to run, Esc to close.
- **Recently used first** when the box is empty, then by match quality.
- **Disabled commands** are shown dimmed with the reason ("No file open"),
  not hidden, so people learn what exists.
- **Modes by prefix** (later, sharing the same box): `>` commands (the
  default from ⇧⌘P), no prefix from ⇧⌘O for files in the project, `:` go to
  line, `@` symbols in the current file (needs F5), `#` symbols in the
  project. ⇧⇧ "Search Everywhere" opens it with everything mixed.
- **Settings too:** typing a setting's name offers "Open Settings ›
  Appearance › Interface font size".

**Approach: one command registry shared with the menu bar (F8).**
- A `commands.rs` module lists every command once: id, title, category,
  default shortcut, an `enabled(&App) -> Result<(), &str>` check, and the
  `Action` it runs.
- The menu bar (F8), keyboard shortcuts, toolbar buttons and the palette
  are all built from that list, so a command added once appears
  everywhere with the same name and shortcut. Custom keybindings later
  just edit this table.
- Fuzzy matching via a small scorer (subsequence with bonuses for word
  starts and consecutive letters), or the `nucleo-matcher` crate if
  needed for the file mode in large projects.
- Recent command ids are remembered in `settings.toml`.

Command mode uses the registry introduced in F8. File mode can use the
project file list from F3b. Symbol modes need the index from F5.

**Done when:** ⇧⌘P lists every command from the menus with shortcuts,
fuzzy search finds them, Enter runs them, disabled ones say why, and
recent commands come first.

## Order

See the [delivery order and dependencies](plan.md#features-in-order) and
[parallel work](plan.md#features-in-order). The feature
numbers in these design notes remain stable when the order changes.

## Open questions

1. Strings `#FF66F0` (pink): intended, or a typo for a yellow like `#FFD866`?
2. Comments `#A9DC76` is a bright green: intended? Comments are usually muted.
3. The second `#AB9DF2` under Parameter has no label: what should it colour
   (constants, numbers, keywords)?
4. "File, Develop Terminal Panel": a menu item under File, a "Develop" menu,
   or something else?
5. ~~OK to use `gopls` for Go completion (F5)?~~ Yes, for Go only (Ackers, 2026-12-13; built in #13).
6. F6: is shelling out to the `git` CLI OK, rather than libgit2/gitoxide?
   It needs `git` installed, but it matches the terminal's behaviour exactly.
7. F6: should Commit be a dialog or live in the Git tool window (GoLand's
   newer "non-modal commit")? The plan above assumes the tool window.
