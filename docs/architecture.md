# ackyDevelop architecture

How the app is put together today (checked 2026-12-15), and the rules the code
follows. See the [current plan](plan.md), [visual design](2026-12-12-look-and-feel.md)
and [custom editor design](2026-12-12-editor-widget-design.md).

## Repository layout

Keep all shared documentation under `docs/`. Use [the index](README.md) as
the entry point and [the plan](plan.md) for issue order. Update the relevant
documents when behaviour or decisions change. The dated feature and shell
designs preserve the original proposals.

Keep agent rules, memory, handoffs and working notes under `_ai/` at the
repository root. Git ignores that directory. Document decisions that other
contributors need in `docs/` so a fresh clone is self-contained.

## Approach

- **One small Rust desktop app.** egui/eframe draws the UI via wgpu.
  The [terminal](plan.md#f4-ghostty-terminal) uses Rust bindings to
  the native `libghostty-vt` library for emulation. egui draws its grid.
  Keep the app free of web views and loadable plugins: the
  [Plugin Runner](#plugin-runner-40) only runs shell commands.
- **Plan first, then build in steps that each work on their own.** Each
  feature has acceptance criteria in its issue or design notes. Each step ends
  with `make check` (clippy with warnings as errors, rustfmt, tests), a look
  at the running app, a commit and a push.
- **Problems become GitHub issues.** Anything found and not fixed straight
  away gets an issue and an entry in `docs/plan.md`. Fixing
  commits say `Fixes #n`.
- **Test the logic, look at the UI.** Anything that isn't drawing
  (file I/O, settings, highlighting, project grouping, disk checks) has
  unit tests. UI is checked by running the app and capturing its window.
  Flows that need clicking are listed in issue #5 until hand-tested.

## Stack

| Concern | Crate | Notes |
|---|---|---|
| Window, UI, rendering | `eframe` / `egui` 0.38 | wgpu backend; immediate mode |
| Icons | `egui-phosphor` | Icon font, mixed into text |
| Native file dialogs | `rfd` | Run off the frame; see "Dialogs" |
| Settings file | `serde` + `toml` | `settings.toml` |
| Editor buffer | `ropey` | Text storage and line lookup |
| Syntax colouring | `tree-sitter` + `tree-sitter-highlight` + grammars | Markdown, Go, HTML, CSS, JavaScript, YAML and TOML. Dedicated tokenizers for Go template actions, Env and Makefiles |
| Line diffs | `similar` | Git change markers and the diff tab |
| YAML checking | `yaml-rust2` | Event parser only |
| HTTP (code suggestions) | `reqwest` + `tokio` | On its own thread |
| macOS menu bar | `muda` | See "Commands and the menu bar" |
| Installed fonts | `fontdb` + `ttf-parser` | Themes |
| Terminal | `ghostty-vt` 0.9 (libghostty-vt 1.0.1, static) + `portable-pty` | See "Terminal"; licences in [third-party-licences.md](third-party-licences.md) |

Background work is a plain thread plus a channel. The one exception is code
suggestions, whose HTTP client runs on a Tokio runtime on its own thread.

## Module map

```
src/
  main.rs            window options (fullsize content view, icon), CLI arg
  app.rs             AckyDevelop and Workspace: the types, their state and
                     constructors; the screens, tools and layout (#46)
  app/               app's areas, each a child module working on that state:
                     workspace.rs (session, gopls, problems, file operations,
                     disk watching), targets.rs (build, run, debug,
                     breakpoints), git_ops.rs (branches, commit, stash,
                     update, rollback, pull requests and their overlays),
                     actions.rs (Action, commands, shortcuts, settings file),
                     windows.rs (windows, dialogs, leaving, quitting,
                     palette, MCP routing), frame.rs (one frame of a window),
                     draw.rs (the side, editor and bottom islands),
                     app_window.rs (one window's own state), bottom.rs,
                     plugin_host.rs
  app/tests.rs       whole-app headless tests: the Harness (prompts pressed
                     via AccessKit); the tests by feature in app/tests/
                     (editor, project, git, run, plugins, settings, layout,
                     mcp, floating)
  activity.rs        the Activity log: what the editor did, one line each;
                     in memory only, shared by every window
  commands.rs        command registry: id, title, shortcut, availability
  menu.rs            native macOS menu bar (muda) built from the registry
  fuzzy.rs           fuzzy scorer for the command palette (#9)
  find.rs            find/replace matching rules (#29)
  search.rs          Find in Files thread and replace on disk (#29)
  makefile.rs        root Makefile, targets, adding run and debug (#24, #60)
  index.rs           project index: CSS classes, Go routes, templates (#13)
  yaml_check.rs      YAML problems, explanations and fixes (#48, #52)
  yaml_check/        template.rs (Go template actions), project.rs (closed files)
  suggestions.rs     inline code suggestions: HTTP client, never-send rules (#35)
  plugins.rs         Plugin Runner core: plugins, running, trust (#40)
  mcp/               MCP server (#34): protocol, server (socket, HTTP), bridge
                     (`--mcp`), host (in the app), tools, secrets
  headless.rs        the app without a window, for tests/ (debug builds only)
  session.rs         reopening a project where you left it (#50)
  lsp.rs             gopls client: completion, definition, diagnostics (#13)
  git.rs             Git repository: HEAD, branch, files at HEAD (#14)
  git/               work.rs (commit, push, update), review.rs (diff, blame),
                     history.rs (log graph), conflict.rs, worktree.rs,
                     stash.rs, rollback.rs, clone.rs
  dap.rs             Debug Adapter Protocol client for Delve (#30, #60)
  outline.rs         what's in a file, for Structure (#68)
  notify.rs          desktop notifications (UserNotifications, #37)
  acknowledgements.rs  open-source projects for Settings › About (#73)
  design.rs          the numbers in docs/design.md, read at build time (#74)
  theme.rs           theme → Colours, fonts, Visuals, spacing, shared
                     frames, workspace corner rounding
  fonts.rs           installed fonts (fontdb): monospaced list, load (#11)
  settings.rs        Settings (serde), themes, load/save, config folder
  projects.rs        recent projects list, git branch, initials, ~ paths
  project_dir.rs     the per-project `.acky/` folder and its cache files
  recent_files.rs    files shown lately, for ⌘E (#64)
  project_files.rs   project walker (skip rules, stamps); shared by scanners
  godoc.rs           Go package documentation worker and per-project cache
  gomod.rs           newer module versions (#94): parse go.mod/go.work, Go
                     version order, two `go list` sources merged, a
                     per-workspace service (cache, rounds, updates);
                     app/modules.rs turns it into editor marks,
                     editor/view/modules.rs draws the "!" and popup
  bookmarks.rs       BOOKMARK/TODO/LINK parsing, index, background scanner
  terminal/          Terminal panel: session (PTY + Ghostty), input, mouse, view, tabs
  new_project.rs     Clone Repository and New Project jobs (#69)
  file_ops.rs        file templates, path checks and filesystem operations
  highlight.rs       Lang detection, grammars, capture → colour mapping
  highlight/         Markdown and TOML queries, the Env and Makefile tokenizers
  gotmpl.rs          Go template `{{ … }}` tokenizer and span overlay
  file_icons.rs      file/folder icon per name, coloured from the palette
  icon.rs            app icon (window/Dock and welcome screen)
  widgets.rs         icon buttons, pills, badges, tick boxes, sections,
                     nav rows, search,
  window_drag.rs     moving the window by the title bar (#6)
                     − value + stepper
  editor/            the editor (issue #2)
    mod.rs           EditorCore: commands over buffer + selections + undo
    buffer.rs        rope text, edits, line/column, tab and wide-char cells
    selection.rs     cursors, selections, macOS-style movement
    history.rs       undo/redo with word grouping and save point
    layout.rs        visual rows and soft wrapping
    syntax.rs        incremental tree-sitter, injections, template overlay
    completion.rs    completion popup state and the local provider
    decorations.rs   selection matches and syntax-error ranges
    folding.rs       fold regions from syntax trees, fold state (#28)
    lines.rs         Comment Line, Duplicate Line, Indent (#67)
    inline.rs        ghost text for code suggestions (#35)
    breakpoints.rs   breakpoints that follow edits (#43)
    markup.rs        HTML/template completions and definitions (#13)
    changes.rs       line hunks against HEAD, rollback (#16, #25)
    view.rs          drawing and input; caret look constants (locked)
    view/popup.rs    completion popup drawing and keys
    view/composition.rs  IME composition (preedit) state
    view/a11y.rs     AccessKit text runs, selection, actions
    tests.rs         editor command tests
  panels/
    welcome.rs       welcome screen (sidebar + grouped project list)
    new_project.rs   its Clone Repository and New Project dialogs (#69)
    title_bar.rs     custom title bar (drag, project menu, run controls)
    tool_strip.rs    left/right icon strips
    side_panel.rs    left panel: Project, Bookmarks (Commit and Structure: app/draw.rs)
    file_tree.rs     listing (read off the UI thread, #48), expansion, pending Project operation
    open_files.rs    List mode: the open files atop the Project panel
    file_tree/menu.rs context menu, clipboard, inline names and deletion prompt
    bookmarks.rs     Bookmarks/TODOs/Links pane
    editor.rs        Doc + EditorState (tabs, save, disk state, open_at)
                     and the editor area (tab bar, bars, text, prompts)
    bottom_panel.rs  the terminal body (find bar, session), docked or floating
    bottom_tabs.rs   the bottom panel's tab strip (#49)
    find_bar.rs      find bar for the editor and terminal (#29, #37)
    search_panel.rs  Find in Files panel (#29)
    palette.rs       command palette, files, lines, ⇧⇧ (#9)
    problems.rs      Errors tab: gopls and YAML problems (#13, #48)
    branches.rs      branch popup, submenus, prompts (#14)
    commit.rs        Commit tool and Push dialog (#15)
    debug.rs         Debug tool window (#30)
    target_offer.rs  offers to add a target and to install Delve (#60)
    git_tool.rs      Git tool window: log graph, details, worktrees (#17)
    merge.rs         three-pane conflict resolver (#17)
    rollback.rs      the Rollback Changes question (#66)
    diff.rs          Git diff tab, with Rollback (#45, #53)
    yaml_fix.rs      preview of a YAML fix (#52)
    plugin_icons.rs  icons plugins can have, and their picker (#59)
    plugin_settings.rs  Settings › Plugins (#40)
    structure.rs     the Structure panel (#68)
    stash.rs         the Commit tool's Stash tab (#65)
    notices.rs       messages for the Activity log; a failure opens it
    activity.rs      the floating Activity window: the log, newest first
    status_bar.rs    status bar items (position, indent, branch, tasks) (#14)
    settings_window.rs  Settings window (its own OS window)
assets/              ackyDevelop.icon (Icon Composer source), PNGs, icon.svg
docs/                README, plan, architecture and designs
_ai/                 local agent rules and handoff (ignored by Git)
```

## State ownership

All state lives in one tree owned by the eframe app; nothing is global
except the current colours (see "Theme").

```
AckyDevelop
├── screen: Screen
│   ├── Welcome(WelcomeState)          search text
│   └── Workspace(Box<Workspace>)
│       ├── project: Project           path, name, branch
│       ├── layout: Layout             which side/bottom panel is open
│       ├── editor: EditorState        Vec<Doc>, active tab, prompts, error
│       ├── file_tree: FileTree        expanded folders, listing cache
│       ├── bookmarks: BookmarksPanel  index, scanner thread, collapsed sections
│       ├── terminal, search           bottom panel: terminal tabs, Find in Files
│       ├── index, yaml, gopls         project index, YAML scanner, gopls client
│       ├── git, git_tool, branch_popup, commit, merge
│       ├── breakpoints, watches, debug   the debugger; run and debug tabs
│       ├── plugins, toasts            Plugin Runner, notifications
│       └── last_disk_check, was_focused
├── recent: RecentProjects
├── settings: Settings / saved_settings
├── settings_ui: SettingsUi            open?, pane, search
├── dialog: Option<(Receiver, DialogFor)>
├── leaving: Option<Leave>             waiting on "unsaved changes"
├── allow_close, persist               quit confirmed; save settings (off in tests)
├── menu, palette, queued              menu bar, command palette, commands to run
└── icon, sidebar_icon: TextureHandle
```

A `Doc` holds its file path, the text (a `String` mirror of the editor,
used for saving and disk checks) and the text as last saved (to tell
"dirty"), the file's modified time and size as last seen (`DiskStamp`), any
outside change waiting on the user (`External`), its `Lang`, its
`EditorCore` (rope, selections, undo, layout, syntax) and `ViewState`
(scroll caches, popup, IME composition, line height), the cursor
line/column, and a `revision` counter bumped on every text change.

## The frame

egui redraws the whole UI each frame, only when something happens (input,
a repaint request, a timer). `eframe::App::ui` calls `AckyDevelop::frame`
once per frame:

0. Paint the chrome colour under everything (and `clear_color` returns it),
   so the rounded pane corners blend in.
1. Pick up a finished file dialog (`poll_dialog`).
2. Global input: quit request with unsaved changes (cancel the close, ask),
   ⌘O, ⌘, , dropped files and folders.
3. Draw the current screen. In the workspace: check the disk if due (and
   ask the bookmark scanner for a rescan), handle ⌘N/⌘S/⌘W/⌘1/⌘2, sync open
   tabs into the bookmark index, then the panels in egui's required order (outer panels
   first, central panel last): title bar, status bar, left and right
   strips, bottom panel, side panel, editor.
4. Apply the `Action`s collected while drawing.
5. Unsaved-changes prompt, if leaving.
6. Settings window (if open), then save and re-apply settings if they
   changed this frame.

**Actions, not callbacks.** Panels don't mutate app-level state directly.
They return an `Action` (open folder, open project, close project, save as,
settings…) or an `EditorAction`, and the app applies them after drawing.
This keeps borrowing simple and puts every app-level change in one
`handle` function.

## Theme

The chosen theme (`settings.theme()`, #11; see [themes](themes.md)) holds
the palette, three fonts with sizes, and spacing. Its palette (nine
colours) → `Colours::from_palette` derives every UI shade (sidebar, hover,
pressed, hairline, dim text, accent fill) → stored in a
`static RwLock<Option<Colours>>` → read anywhere with `theme::c()`.
`theme::apply` also rebuilds egui's `Visuals`, text sizes and spacing. It
runs at start-up and whenever settings change, so a change restyles
everything on the next frame. Fonts are rebuilt only when a family
changes (remembered per egui context): the interface font is
`Proportional`, the editor font `Monospace`, the terminal font
`theme::terminal_font()`, each falling back to the bundled Hack, then
Phosphor icons and emoji. `theme::bundled_mono()` is always Hack (file
icon letters). `theme::display()` and `theme::display_semibold()` are the
bundled Inter, used for names and headings on the Welcome screen whatever the
interface font is, so they stand apart from the monospaced paths and branches.
Inter has glyphs of its own where Phosphor's icons sit, so icons beside Inter
text are drawn in `theme::icons()` (Phosphor alone). `src/fonts.rs` reads installed fonts with `fontdb` (family names from the
files; `monospace_families()` lists monospaced ones, by flag or equal
`i`/`m`/`W`/`.` widths, scanned in the background for the Settings
dropdowns) and loads a family or a font file; fonts
that can't load are listed by `theme::font_problems()`.

Every side panel (Project, Commit, Structure, Bookmarks), the editor and the
bottom panel use `theme::content()`, so their backgrounds match exactly in
every palette and switching side tools never changes the colour (Ackers'
rule, tested by `every_side_panel_has_the_editors_background`).
`theme::workspace_corners` rounds only the outer corners of that pane block.
`theme::chrome()` draws the title bar, strips and status bar. `theme::group()` draws
a plugin's box. Shared widgets live in `widgets.rs`.

### The design document (#74)

`src/design.rs` reads the tables in [design.md](design.md) with `const` functions, so a
changed number needs only a rebuild and a bad one stops the build. `theme.rs` turns the
fades into `Colours::{label, help, control, control_hover, control_edge}`. egui's text
colour is `label`; code, the terminal and `theme::title` ask for `text`. Titles use the
`bold` font family: the interface font's own bold, or Hack Bold. `widgets::outlined` gives
dropdowns and fields an edge, and `widgets::plain` takes it off again for buttons.
On macOS every family ends with Apple Symbols, for ⌘ and ⋮.

## Settings

`Settings` is a serde struct with `#[serde(default)]` everywhere, so a
missing or partial file still loads. `Settings::from_toml` reads it:
themes are read key by key, so a bad value becomes the default and a line
in `settings.problems` instead of losing the file, and files from before
themes move their palette and font sizes into the Default theme. The app
watches `settings.toml` (once a second) and reloads it when something else
saves it; Settings › Appearance has Edit in settings.toml and Reload
(`settings_window::Request`). The app keeps `settings` and
`saved_settings`; if they differ at the end of a frame, it applies the theme,
writes `settings.toml` and copies the new value across. There is no "Save"
button by design. Number settings use `widgets::stepper` (− value +):
font sizes by 1 pt, `editor.line_height` (row height as a multiple of the
font's, default 1.10) by 0.05. Old files with removed keys (such as
`editor.new_editor`) still load.

Files (macOS): `~/Library/Application Support/ackyDevelop/settings.toml`
and `recent-projects.txt` (a project's path a line, then a tab and when it
was last opened, in seconds since 1970). Elsewhere: `$XDG_CONFIG_HOME/ackydevelop/`.

The Settings window is an egui *immediate viewport*: a real second OS
window drawn during the main window's frame. Its rows are built as boxed
closures, each holding a `&mut` to one settings field, so the same row list
serves both the per-pane view and search.

## Dialogs

Native dialogs (Open Folder, Save As) run their own modal event loop on
macOS. Started from inside a frame, they let winit receive events
re-entrantly, which aborts the app (it crashed this way when the window was
moved). So `start_dialog` runs the dialog from a thread; rfd hands it to the
main queue, outside any event handler, and the result comes back on a
channel that `poll_dialog` checks each frame. One dialog at a time.

## Commands and the menu bar (#8)

`src/commands.rs` lists every command once (`Cmd`, stable id, title,
shortcut such as `"Cmd+Shift+S"`) and `available(cmd, &State)`, which says
whether it can run now or why not (the palette, #9, shows the reason).
`menu::LAYOUT` places commands in File, Edit, View, Go and Run; the app
menu, Window and Help are added around them. `AckyDevelop::run(cmd)` is the
one code path for menu picks, shortcuts and `queue(cmd)` (palette, tests).

On macOS the menu takes ⌘ keys before the window does (winit's view doesn't
claim key equivalents), so an enabled item's shortcut runs once, through the
menu; a disabled item's key falls through to egui. Each frame the app also
consumes the shortcuts of available commands from egui input
(`commands::egui_shortcut`), which covers tests, other platforms and those
fall-through keys. Undo, Redo, Cut, Copy, Paste and Select All are custom
items: from the menu they become the egui events the key would have made
(`Event::Copy`, `Event::Paste` with the clipboard text, ⌘Z/⌘A key events),
pushed into whichever window has focus (Settings gets them through
`SettingsUi::inject`); their keys are never consumed as app shortcuts. Quit
is custom so it keeps the unsaved-changes prompt. Menu events arrive on a
channel whose handler requests a repaint. `MenuBar::sync` enables items,
ticks the View toggles and rebuilds Open Recent only when something changed.
No menu bar is built off macOS yet; shortcuts still work there.

## Go, HTML and HTMX (#13)

**Project index** (`src/index.rs`): the bookmarks pattern (#21) again. A
`Scanner` thread walks the project with `project_files::walk`, reads only
new or changed `.css/.scss/.less/.go/.html/.gohtml/.tmpl/.tpl` files,
reports deletions, and saves `.acky/cache/index.toml` (stamps + symbols;
`CACHE_VERSION` to invalidate). Symbols are CSS classes (selectors only:
comments and strings blanked, `@` rules skipped, `0.5` ruled out), Go
routes (`.HandleFunc/Handle/Get/GET…("…"`, Go 1.22 method prefixes become
`detail`) and template names (`{{define}}`, `{{block}}`), with lines. The
workspace's `ProjectIndex` shares an `Arc<RwLock<Index>>` with the editor;
`Workspace::sync_bookmarks` also feeds open tabs into it (tab text wins
over disk) and the 2-second disk check requests rescans.

**Outline** (#68, `src/outline.rs`): `outline(lang, text)` gives Structure its
entries with their depth and line range. Go and pages come from
`index::scan_text` (what `@` lists); CSS, YAML, TOML and Markdown from their
Tree-sitter grammars; Makefiles from `makefile::rules`. The panel makes it again
only when the tab's `revision` changes, and not for files over
`MAX_HIGHLIGHT_BYTES`.

For #22 the scanner also reads top-level Go declarations with Tree-sitter.
Cache version 2 rebuilds older indexes. The editor merges same-directory,
same-package functions and types with gopls candidates and ranks them
using the palette fuzzy matcher. Methods are counted in the index and
offered by gopls on their receiver. Completion import edits and the name
replacement form a single undo step. The status item caches counts until
the effective index changes and shows scan activity.

**Markup completions** (`src/editor/markup.rs`): pure functions over the
rope around the caret. `context` walks back to the nearest quote: `name="`
means an attribute value, `{{template "` a template name; otherwise an
attribute name inside a tag. `complete` returns `Suggestions` whose
fragment is just the token being typed (class), the whole value (URLs) or
the name; `definition` finds the token under a ⌘-click and looks it up
(routes also match `{param}` / `:param` patterns). `view/popup.rs` asks it
first in HTML and templates, with the options from Settings › Languages
copied into `ViewState::markup` each frame.

**gopls** (`src/lsp.rs`): one process per workspace, started by
`Workspace::sync_gopls` when a Go tab is open and `use_gopls` is on
(found via the setting, PATH, `$GOPATH/bin`, `~/go/bin`, Homebrew; started
with a PATH that includes Go's usual folders, since Dock-launched apps get
a bare one). JSON-RPC with Content-Length framing; a reader thread parses
messages into shared state (answers server requests with `null`), the UI
never blocks. Full-text `didOpen`/`didChange` keyed by the buffer version,
`didSave` when a tab goes from dirty to clean, `didClose` for closed tabs.
Positions are UTF-16 (`lsp::position` / `lsp::offset`). Completion is
cached per (path, version, offset): `Answer::Waiting` makes the popup a
`Popup::waiting` (the last list, filtered; invisible when empty, and keys
pass through) that `popup::refresh` reopens each frame. Definitions are
tickets polled by `EditorState::poll_definition`. `publishDiagnostics`
lands in a map with a version; `EditorState` converts the active tab's to
char ranges for squiggles and hover messages, the workspace copies the map
for the Problems panel (`panels/problems.rs`) and the title bar's count
(#24 H). The harness turns gopls off; `lsp::tests` and the app test run the
real one when it's installed.

## Git (#14, #15, #16, #17, #25)

`src/git.rs`: `Repo`, one per workspace, runs the `git` CLI (PATH, then
`/usr/bin`, Homebrew) with `GIT_OPTIONAL_LOCKS=0` and `LC_ALL=C`, on two
threads (#160): reads (refresh, status, branches, bases, `read` jobs) on
one, actions (`run`, one at a time; a second is refused with why, #169) on
the other, so a slow hook or remote never holds up the status bar. A read
that began before an action finished is dropped (`State::finished`), not
written over the action's fresh state. On the action thread git runs in its
own process group, so `Repo::stop` ends it and what it started (TERM, then
KILL). Fetch, pull and push get `http.lowSpeedLimit`/`lowSpeedTime`, an SSH
connect and keep-alive timeout unless the user set their own ssh,
`SSH_ASKPASS_REQUIRE=force` (no terminal prompts) and a 10-minute deadline.
Action errors pass through `tidy` (short messages, #170) and `with_hint`
(what to do about a damaged repository, #161); the full text rides along in
`Outcome::raw` for the Activity log. Calls that only look (`git/locked.rs::only_looks`:
status, diff, log, blame, cat-file…) are locked down (#38): `lock_down` sets,
through `GIT_CONFIG_COUNT`, `core.fsmonitor=false`, `core.hooksPath=/dev/null`,
no external diff or signature checks, and makes every filter and diff driver the
repository's own config defines do nothing (found with `git config --show-scope`;
yours, such as git-lfs, are left). Git's own look-only calls also empty the
network and signing programs (`core.sshCommand`, `core.gitProxy`,
`credential.helper`, `core.askPass`, `gpg.program`, #102), and `remote show`
counts as looking only with `-n`. gh, which runs git, gets the rest but keeps
your network programs, since `gh pr checkout` fetches. gh runs in its own
process group: a timeout stops everything it started, and output past 8 MiB
stops it as a failure. Actions you ask for are not locked down. A new automatic git call must be one `only_looks`
knows. It finds the top folder (`rev-parse --show-toplevel`; when that
fails but a `.git` exists up the tree, the repository is `damaged`, with
git's message, #161), and on `refresh` (the 2-second disk check and window
focus) looks again if there's none or its `.git` has gone (#162), then
reads HEAD and the branch (`symbolic-ref --short`, else a short hash and
`detached`, #167); a new HEAD clears the cached bases. Status and branch
listing failures are kept (`status_error`, `branches_error`) for the
Commit tool, popup and status bar to show. Update and Sync pull with
`--autostash` (#163), after `check_upstream` has fetched and stopped for a
force-pushed or deleted upstream (#164). `base(path)` answers `Loading` the first time and asks
git: untracked → `Untracked` (no markers), tracked but not in HEAD → `New`
(all added), else `Text` from `cat-file blob HEAD:path`. `version()`
changes with any of it.

For diff and blame (#16), `Repo::read` schedules read-only work on that
worker. Each viewer request owns its response channel, so a late response
cannot replace a newer selection. `src/git/review.rs` resolves branch tips
once per comparison, lists changed paths with NUL delimiters, and loads
only the selected file. The viewer (now a tab, see
[Git diff tab](#git-diff-tab-45-42-53)) aligns old and new line ranges and
shares a vertical scroll position. Open, edited tabs supply the working
side. The gutter reads Git’s line-porcelain blame at HEAD, then maps
unchanged logical lines through the existing hunks as the buffer changes.

Branches (#14): `load_branches` reads `for-each-ref` (local and remote,
`%(HEAD)`, `%(upstream:short)`, `%(upstream:track)` → ahead/behind/gone),
`load_recent` the reflog's `checkout: moving from … to …` lines. They load
on `Repo::load_branches` (the popup opening) and again whenever HEAD moves
while a list is shown. `Repo::run(Action)` runs one action at a time on
the worker (`switch`, `switch --track` for remote branches, `switch
--detach` for revisions, `branch -m/-d/-D`, `merge --no-edit`, `rebase`,
`fetch --all --prune`, `pull --ff-only` or `fetch remote b:b` for another
branch, `push [-u] origin b`), then reloads HEAD, branch, list and recent
and leaves an `Outcome` with git's message. `GIT_TERMINAL_PROMPT=0` and a
null stdin keep a credential prompt from hanging the worker. Under
`cfg(test)`, every call ignores the user's global and system config.
`Workspace::branches` draws `panels/branches.rs` and handles outcomes:
success → `check_disk` (clean tabs reload, edited ones get the conflict
bar), file tree and index rescans; failure → the editor's error bar (or the
force-delete prompt for "not fully merged"). The popup's rows are pure
(`BranchPopup::rows`: actions, Recent, Local/Remote trees by `/` prefix,
flat fuzzy results when searching) and tested; favourites live in
`.acky/cache/branches.toml`. Branch rows reserve separate clipped columns
for the name, upstream, counts and submenu arrow. Single-row text layouts
elide long labels, and hover text retains the full branch details. The status bar is a list of `status_bar::Item`
built each frame (so #22's index summary is one more item); per-file indent
is `Doc::indent`, read-only is checked with the disk.

Commit, push and update (#15): `src/git/work.rs`. `status` parses
`status --porcelain=v1 -z --untracked-files=all` into `Change`s (staged,
unstaged, untracked, conflicted, renamed). `commit` adds ticked untracked
files, then `commit --only -m … -- paths` (whole files as on disk; other
staged paths untouched), and resets the added ones if the commit fails.
`push` runs `push --porcelain [--force-with-lease] [-u] remote branch`;
`outgoing[_current]` lists `upstream..branch` (or `branch --not
--remotes`) with `--name-status`. `update` stashes (`--include-untracked`)
only if dirty, pulls (`--rebase`/`--no-rebase`), pops with `--index`, and
reports conflicted files and the stash on failure. They run as `Action`s
on the worker (`Commit`, `PushWith`, `Update`), which re-reads status
afterwards; git errors now carry stdout too (conflicts and hooks print
there). `Workspace::changes` adds open files with unsaved edits;
`start_commit` takes the ticked paths, then `EditorState::save_files`.
Outcomes go to `panels/toasts.rs` (all git actions now; the editor's
error bar is no longer used for git). The commit tool's tick defaults
(changes ticked, new files not; your choices kept across refreshes) are
`CommitPanel::sync`. Recent messages: `.acky/cache/commit.toml`. Setting:
`settings.git.rebase_on_update` (Settings › Version Control).

Log, conflicts and worktrees (#17): `src/git/history.rs` runs `git log
--topo-order --decorate=full` with the filters (branch or `--all`,
`--author`, `--grep` fixed-string case-insensitive, a path; a hex word is
a hash prefix) and `graph()` assigns lanes (each lane waits for a hash;
a commit takes the first lane waiting for it, gives it to its first
parent and opens lanes for the others; rows carry incoming lanes and
outgoing edges for painting). `details()` is `show --first-parent -m
--name-status`. `src/git/conflict.rs`: the operation from `rev-parse
--git-path` files (rebase-merge/-apply, MERGE_HEAD, CHERRY_PICK_HEAD,
REVERT_HEAD), side labels (merge: your branch vs MERGE_MSG's; rebase:
`rebase-merge/onto` vs REBASE_HEAD and head-name), `parse()` of the
conflict markers (diff3 bases kept), `resolve()` (write + add),
`continue_op()` (`GIT_EDITOR=true` via `git_env`) and `abort()`.
`src/git/worktree.rs`: `worktree list --porcelain`, `add [-b]`,
`remove [--force]` (never the main one), `dirty()`, and `open_window()`
(spawns the current executable on the folder). They run as `Action`s
(`Resolve`, `Continue`, `Abort`, `AddWorktree`, `RemoveWorktree`); the
worker records `operation` with each status. `panels/git_tool.rs` is
the Git bottom tool (log via `Repo::read`, reloaded when the filter or
HEAD changes; worktrees tab with prompts); `panels/merge.rs` the resolver
window (`MergeTool`: segments, a result per conflict, `content()` only
when all are resolved). After any outcome, an operation in progress opens
the Commit tool.

`src/editor/changes.rs`: `hunks(head, text)` diffs lines (`similar`,
Myers, 80 ms deadline; CRLF = LF) into `Hunk { new, old, old_text,
old_total }` (kind from which side is empty); `rollback` gives the edit
that restores a hunk, including the end-of-file cases (round-trip tested).
`EditorState` (`refresh_changes`) diffs the active tab when the repo
version or text version changes and puts the hunks in `ViewState::changes`.
`view.rs` paints them in the gutter's change lane (`Gutter::change`):
consecutive rows of one hunk merge into a rounded bar (green added, orange
modified), deletions are a grey notch at the top of the following line,
and a folded header shows a bar for changes it hides. A click between the
fold chevrons and the text opens an `Area` with the old text and Rollback
(`replace_ranges`, one undo step). Comparing against HEAD rather than the
index is GoLand's behaviour; staging doesn't change the markers.

## Running and the debugger (#30, #60)

The Makefile is the only configuration. `Workspace::start_running` (▶),
`start_debugging` (🐞) and `build` (⌘B) find their target and call
`run_target`, which types `make <target>` into a new shell. `run_tab` and
`debug_tab` hold the tabs until they're idle (`Session::busy`), which is what
■ acts on; `start_next` is a target waiting for the one before it to end.
`TerminalPanel::stop` sends Ctrl-C, and `pump` kills the foreground process
group (not the shell) if it's still busy after `STOP_GRACE` (3 s).

**Starting a session.** Delve runs headless in the terminal and prints
`API server listening at: 127.0.0.1:<port>`. `Session::watch_for_delve` reads
every output line, whoever started the command, and keeps the address in
`Session::delve` until `TerminalPanel::pump` collects it. It isn't an
`Effect`, because drawing a terminal also reads its output and would lose
it. `dap::address` accepts loopback addresses only. `Workspace::watch_for_delve`
connects with `Debugger::attach` (DAP `attach`, mode `remote`), ends any
session before it and shows the Debug window. Output that only looks like an
address is ignored: nothing answers.

**Ending one.** Delve deletes its build when it exits, and `make` waits for
Delve, so:

- On DAP `terminated` we send `disconnect`. Without it `make` never returns
  after Ctrl-C.
- Closing a terminal sends SIGHUP, which kills Delve before it tidies up. A
  closed tab that ran Delve is kept in `TerminalPanel::closing` until it's
  idle (3 s at most). `Drop for Workspace` waits up to `DEBUG_GRACE` (2 s)
  when the project or the app closes.
- `DEBUG_BIN` has the shell's process id in it (`$$$$`). With a shared name, a
  session that's ending deletes the next one's program (#54).

Stopping in the moment between the build finishing and Delve being ready can
leave the build in the temp folder.

**Delve.** `find_dlv` looks in the setting, PATH, then Go's folders. Shells
get it as `DLV` (`TerminalPanel::delve_env`), because an app opened from the
Finder has a short PATH. `makefile::needs_delve` skips targets that bring
their own.

**Adding a target.** `panels/target_offer.rs` shows what
`makefile::debug_addition` or `run_addition` would append. The text is worked
out again from the Makefile as it is when you accept, then added through its
tab (`EditorState::append`: one undo step, then saved).

**`src/dap.rs`** speaks DAP over TCP (Content-Length framing). `initialize` →
`attach` → on `initialized`: `setBreakpoints` per file, `configurationDone`,
which starts the program, so breakpoints in start-up code are hit.
`stopped` → `stackTrace` (+ `threads`) → `scopes` → `variables` (locals), and
`evaluate` for each watch; children load on `expand`. A reader thread updates
shared state. Watches starting with `call` or `dlv` are refused before they're
sent: Delve would run code or commands at every stop. They're saved in
`.acky/cache/watches.toml`.

`Workspace::sync_debug` (each frame, before drawing) applies gutter toggles
(`EditorState::breakpoint_toggle`, from a click in `Gutter::run`), saves
`.acky/cache/breakpoints.toml`, sends changed files to a live session, opens
the stopped frame's file once per stop, and gives every tab its breakpoint
lines and paused line (`EditorCore::breakpoints`, `ViewState::exec_line`,
painted in the run lane and as an orange band). The session belongs to the
workspace (`DebugSession`), not to the window that shows it.

Breakpoints follow edits (#43): while a tab is open its
`EditorCore::breakpoints` (`src/editor/breakpoints.rs`) owns the lines.
`apply_edit` moves them by arithmetic, or by a line diff of the touched
lines when an edit replaces lines with lines; `set_text` (reload) diffs the
whole text. `sync_debug` copies moved lines back to
`Workspace::breakpoints`. The file in `.acky/cache/` always holds lines of
the text **on disk** (`Doc::saved_breakpoints`), so unsaved or discarded
edits don't leave them wrong. A live session gets lines of the text it was
**built from** (`Workspace::debug_sources`, `program_breakpoints`), and its
paused line is translated the other way (`editor_line`). Files changed
while they aren't open in a tab aren't tracked.

`panels/debug.rs` is the Debug bottom tool. The debugger tests run the real
`make` and Delve in real terminals; without Delve installed they skip.

## Command palette (#9)

`src/panels/palette.rs` draws the palette as two areas: a dimmed backdrop
(`Order::Foreground`, click closes) and the box one layer up
(`Order::Tooltip`), so it sits above panels and modals. The app draws it
right after running commands at the start of the frame, before the
panels, and it consumes ↑/↓/Enter/Esc itself. Rows come from
`Palette::items`: `>` commands from `commands::COMMANDS` (title from
`commands::palette_title`, menu from `commands::category`, availability
from `commands::available`, so they match the menu bar exactly); `:`
lines; `@` and `#` symbols (#70, from `Index::in_file`, which Structure can use
too, and `Index::in_project`; `#` results are kept until the text or
`Index::version` changes); otherwise files (`project_files::walk` on a thread at each open,
relative paths, a match in the file name scores higher) or, in Search
Everywhere, both. Settings (#39) join commands once text is typed:
`settings_window::index()` lists every row's pane, label and help (built
once from `groups()` on default settings, without drawing), matched by
label (fuzzy) or help (plain substring, 3+ letters); picking one is
`PaletteAction::OpenSetting(pane, label)`, which `SettingsUi::reveal`
turns into a pane switch, a scroll to the row and a fading flash behind
it. Scoring is `src/fuzzy.rs`: an in-order subsequence
with bonuses for word starts (after punctuation, `/`, or a lower→upper
case change) and runs, solved by a linear-per-letter DP that also
returns the matched positions for highlighting. Picking a command
records its id in `settings.palette.recent` (newest first, 20 kept,
unknown ids ignored) and queues it for the next frame, after focus has
gone back to where it was, so Undo or Copy act on the right widget.
Opening remembers `memory.focused()`; closing restores it. ⇧⌘A is in
`commands::EXTRA_SHORTCUTS` (menus show one shortcut per item). ⇧⇧ is
`palette::DoubleTap`, fed each frame with Shift's state (from
`ModifiersChanged`) and whether any key, text or click arrived. Rows carry
AccessKit labels (title, plus the reason when disabled).

## Find and replace (#29)

`src/find.rs` holds the matching rules: `Query` (text, match case, whole
word, regex) compiles to a `regex::Regex` (plain text escaped; case folding
unless Match case; multi-line anchors). Whole word is a check on the
characters either side, so queries that start or end with punctuation
work. Zero-width matches are dropped; at most 10,000 per text. Hits carry
byte ranges (to slice and expand `$1` replacements) and char ranges (for
the editor).

`src/panels/find_bar.rs` caches matches per (tab, buffer version, query),
selects the current one with `Doc::select_and_show` (scrolls without taking
focus from the field), and hands the ranges to the view
(`ViewState::find_marks`), which paints them per visible row and as ticks
beside the scroll bar. Replace uses `EditorCore::replace_ranges`: all edits
in one transaction, so Replace All is one ⌘Z.

`src/search.rs` runs Find in Files on a thread over `project_files::walk`,
sorted by path, streaming `FileHits` (per-line previews with match marks)
over a channel; dropping the `Search` cancels it. Dirty open docs are
searched from their text (no stamp). `src/panels/search_panel.rs` shows
the results (`BottomTool::Find`); `Workspace::replace_in_files` uses the
query the results came from: open docs get `replace_ranges`, closed files
go through `search::replace_on_disk`, which refuses a file whose stamp
changed since the search (#1).

## Makefiles (#24)

`src/makefile.rs` finds the root Makefile by exact name (the disk may be
case-insensitive), lists explicit targets without running Make (skipping
recipes, continuations, assignments, special and pattern targets, and
directives; `## text` after a rule is its help), and holds the starter
template. `recipes` splits each recipe into its commands; `debug_targets`,
`go_run`, `debug_addition` and `run_addition` build on it (#60). The title bar's `make ▾` menu re-reads targets each time it
opens. A `# ackyDevelop: param` line directly above a rule sets
`Target::edit` (#56). `Action::RunMakeTarget` goes to `Workspace::run_target`,
as ▶, 🐞 and ⌘B do: for a marked target it types `make <target> ` with no
return (`TerminalPanel::type_command`), else `TerminalPanel::run_typed`
opens an interactive shell and queues `make <target>\r` with
`Session::type_when_ready`: it is written once the shell has printed and
then been quiet for 250 ms, because zsh discards typing that arrives before
its prompt. `is_makefile` turns off `insert_spaces` for Makefiles in the
editor.

## Terminal (#12, #36, #37)

`src/terminal/`: `session.rs` starts a login shell (or `shell -l -c
command`) in a pseudoterminal with `portable-pty` and keeps the screen in a
Ghostty `Terminal` (`ghostty-vt`, statically linked, so nothing to bundle).
Ghostty handles are `!Send`, so the terminal lives on the UI thread; a
reader thread only forwards PTY bytes over a channel. `Session::pump`
(every frame, for every tab, shown or not) feeds them to Ghostty, writes
its replies (`Event::PtyWrite`) back to the shell, and after end-of-output
reaps the child and records its exit code. `input.rs` encodes special
keys and Ctrl combinations with Ghostty's key encoder (modes set by the
program apply); text is written as typed; ⌘ shortcuts stay with the app.
`mouse.rs` reports clicks, drags, motion and the wheel through Ghostty's
mouse encoder when the program tracks the mouse (⇧ keeps app selection);
on the alternate screen without tracking the wheel sends arrow keys;
otherwise it scrolls our scrollback. New tabs (+, ⌘T) open in
`Session::cwd()`: the OSC 7 report (`Terminal::pwd`) if any, else the shell
process's folder (`lsof`, `/proc` on Linux). With Settings › Terminal ›
Shell integration on, `shell.rs` writes our scripts (`assets/shell/`, #38) to the
cache folder and points the shell at them: `ZDOTDIR` for zsh, `PROMPT_COMMAND`
for bash (it stays a login shell and works in macOS's 3.2), `XDG_DATA_DIRS` for
fish. Each puts its variable back before anything else runs. They send OSC 7
(percent-encoded, so a folder's name can't send terminal codes) and OSC 133.
bash's marks are inside `PS1`: `A;redraw=0`, since bash doesn't redraw a whole
prompt on resize, and `I`, which ends input at Enter without a DEBUG trap. fish 4
marks its own prompts. Ghostty's scripts are no longer loaded, only embedded by
the crate ([third-party-licences.md](third-party-licences.md)). ⌃`, ⌘T and ⌘W go
through the command registry; `TerminalPanel::focus` waits for the first
tab when the panel starts its shell on demand. Tests give every shell an
empty `HOME` (and `HISTFILE`), so they never run the user's dotfiles or
write their history.
`view.rs` draws the render-state grid (runs of plain text per colour, wide
and non-ASCII cells on their own, centred in their cells and shrunk when
the glyph is wider; a wide cell is followed by Ghostty's spacer cell,
which supplies its second column), the program's cursor style, an
app-side drag selection, find highlights and a draggable scroll bar
(`ScrollViewport::Row`, registered after the grid so it wins drags that
start on it); it resizes Ghostty and the PTY to the panel.
Find (#37): `TerminalPanel.find` is a `FindBar` (#29) drawn by
`find_bar::show_terminal`, which shares the bar's drawing with the editor
(`find_bar::draw`) but hides the options and replace row. `Session::find`
drives a `ghostty_vt::search::Search` (plain text, ASCII case-folding)
in bounded feed/tick steps each `pump`, so a long scrollback never stalls a
frame and new output keeps being searched; `find_go` selects the next
older/newer match (Ghostty scrolls to it) and `find_marks` turns
`viewport_matches` into per-row cell ranges for `view.rs`. When the bar's
field has focus, `TerminalPanel::has_focus` is still true, so ⌘G, ⌘W and
⌃` act on the terminal. Notifications (#37): Ghostty's
`Event::DesktopNotification` (OSC 9, OSC 777) becomes
`Effect::Notify`; when Settings › Terminal › Notifications is on and the
window isn't focused, `src/notify.rs` posts it through
UserNotifications (`objc2-user-notifications`). That framework needs a
bundle identifier, so an unbundled build (`cargo run`, tests) returns
false and nothing is shown. The app never requests user attention
(no Dock bounce, by the owner's rule; a test checks the source).
Input methods (#71): `view.rs` keeps the editor's `Preedit`, lays it out over the
grid from the cursor with `compose`, and writes only `ImeEvent::Commit` to the
program. Keys and text are ignored while composing. `main::repeat_held_keys` sets
macOS's press-and-hold default off, since input methods would otherwise stop a
held key repeating. `screen_cells` gives a wide character's second cell as empty,
so copied text has no gaps.
`mod.rs` holds the tabs and `TerminalPanel::open_session(name, cwd,
command)`, the base for Makefile targets (#24) and ⌘B's `go build`.
`Session::busy` says whether something is running: for an interactive shell,
whether the terminal's foreground process group isn't the shell's own (#60). Shells start on demand (first show of the panel); dropping a
session kills its process. Colours: defaults and the 16 ANSI colours from
the palette (`session::ansi_colours`). Env: `TERM=xterm-ghostty` with
Ghostty's terminfo, `COLORTERM=truecolor`, `TERM_PROGRAM=ackyDevelop`.

## Project folder (`.acky/`)

Each project gets a `.acky/` folder at its root, created on first need
(`src/project_dir.rs`), like `.idea/` or `.vscode/`. Shared project files
(`plugins.toml`) live directly in it; anything that can be rebuilt goes in
`.acky/cache/`, which `.acky/.gitignore` keeps out of git. That file
ignores itself too, so opening a project gives git nothing new; `.acky/`
only shows up once it holds a shared file (#67). It's written once and
never overwritten, except that the one earlier versions wrote (which
didn't ignore itself) is brought up to date if unedited. Writes are atomic
(temp file + rename). Project scans
skip dot-folders, so `.acky/` is never indexed.

**Keys never go in `.acky/`** (Ackers, 2026-12-14). API keys, tokens and
passwords live only in the user's own `settings.toml`, because `.acky/` may
be committed. Shared files are written with `project_dir::write_shared`,
which refuses any key named like a secret (`api_key`, `GITHUB_TOKEN`,
`password`…, at any depth, plurals included) and names it in the error.
Settings › About says so too ("Keys and tokens"). `plugins.toml` (#40) uses
it, and any new shared file must.

The bookmark scanner stores its index in `cache/bookmarks.toml` (#21). The Go
completion worker stores exported package members in `cache/godoc.toml` (#33).

**Reopening where you left off (#50).** `src/session.rs` keeps
`cache/session.toml`: the file tabs in order (project-relative path,
caret line and column, scroll offset), the active tab, and the side and
bottom panels by name. `Workspace::save_session` writes it when it has
changed, at most once a second (scrolling changes it every frame), and
always when leaving the project or closing the window;
`Workspace::restore_session` runs when a project opens.
`EditorState::session_tabs` / `restore_tabs` capture and reopen tabs (gone
files are skipped); `ViewState::scroll` records each tab's offset and
`restore_scroll` applies it the next time the tab is drawn. Untitled tabs
and terminals aren't restored.

`src/recent_files.rs` keeps the files shown lately (#64) in
`cache/recent.toml`. The workspace tells it which file is showing once a
frame (it writes only when that changes) and of moves in the Project panel.
The palette lists them in `Scope::Recent`.

## Bookmarks, TODOs and links (#21)

`src/bookmarks.rs` parses `// BOOKMARK: name`, `// TODO: name, description`
and `// LINK: path` comments (also `#`, `/*`, `<!--`; only at the start of
a line, so strings and trailing comments don't count). A `Scanner` thread
walks the project (`src/project_files.rs`, also used by the #13 language index) when
asked, re-reading only files whose modified time or size changed, and
reports changes over a channel. It starts from the saved index in
`.acky/cache/` so markers show at once, and saves after each change. The
workspace asks for a rescan on its 2 s disk check and focus regain.
`Index` merges disk results with open tabs (keyed by `Doc.revision`), so
unsaved edits show immediately without duplicates. `src/panels/bookmarks.rs`
draws the three collapsible sections; clicking returns a `Nav` and the
workspace calls `EditorState::open_at` (reuses the tab, keeps unsaved
edits, moves the caret and scrolls it into view). Links resolve from the
project root, then the source file's folder, and must stay inside the
project; otherwise the editor shows why. `resolve_link` gives paths under the
root as it was opened, so they match the open tabs' even through a symbolic
link.

Links are clickable in the editor too (#58): `bookmarks::link_span` finds the
destination in a line of the buffer and `view::link_on` rejects ones coloured
as strings. `layout_row` underlines it on every wrapped row. A click (not a
drag, and not with ⇧ or ⌥) becomes `EditorState::link`, which goes through the
pane's own `navigate` and `Workspace::go`.

## Project file operations (#32)

The [Project tree](README.md#project-file-operations) owns a workspace-local
clipboard, name field and confirmation prompt. Rows have path-based IDs so
refreshing the directory cannot retarget an open menu to another row.
The workspace applies the queued operation after drawing the frame.

Folders are read off the UI thread (#48): a network drive or a folder of
online-only files can take seconds to list. Each frame starts a thread for
each open folder not yet read (or refreshed), then waits up to 8 ms for
them, so a local folder shows in the same frame and a slow one shows a
spinner row until it's in. A refresh keeps each folder's old listing on
screen until the new one arrives. Tests inject a lister
(`FileTree::set_lister`) and wait longer, so a loaded machine doesn't make
a folder look slow. The breadcrumb popups still list a folder on the UI
thread when one is opened.

`src/file_ops.rs` validates single names and confines mutations to the
project. It rejects the root, linked parent directories, collisions and
recursive destinations. Files use exclusive creation. A copy is staged in
a temporary directory on the destination volume. On macOS and Linux,
`rustix` supplies no-replace renames for both moves and completed copies.
Trash uses the system service through the `trash` crate and NSFileManager
on macOS. Only the separate confirmed action permanently removes items.

`Workspace::apply_file_operation` also checks for tabs already using the
destination. Moves remap paths by whole components without reloading editor
buffers or resetting their previous disk stamps. Removed tabs keep their
text and use the existing deleted-file indicator. The tree drops cached
listings, known bookmark and index paths change immediately, open buffers
override disk markers, and the bookmark, index and YAML scanners get an
immediate refresh request. Find in Files results aren't updated; search again.

Run `cargo test file_ops` for template and filesystem tests and
`cargo test app::tests::project_` for menu, keyboard, tab and bookmark
interactions. Automated deletion tests use temporary projects.

## Files on disk

- **Reading:** UTF-8 only, 20 MB limit; other files get an error message.
- **Saving:** `Doc::save` refuses if the file changed on disk since it was
  loaded or saved (modified time or size differs) and the editor asks
  Overwrite / Reload / Cancel. `Doc::write` writes without checking (Save As,
  where the OS dialog already asked, and Overwrite).
- **Watching:** every 2 s and when the window regains focus, the workspace
  calls `EditorState::check_disk` and refreshes the file tree. Clean tabs
  reload quietly; edited tabs get a "changed on disk" bar; deleted files are
  marked. This is polling; a real file watcher could replace it, but isn't
  planned.

## Syntax colouring

Markdown uses the block and inline grammars from `tree-sitter-md`.
Only inline nodes get a child tree. Fenced blocks stay opaque to emphasis
and links. Queries in `src/highlight/*.scm` map source ranges to palette
roles. Include children in the inline injection so delimiters reach both
the incremental parser and the whole-file test highlighter. The block
parser sees a virtual final newline so a heading at EOF works without
changing the saved text. Offscreen paragraph trees are discarded.

YAML uses the bundled `tree-sitter-yaml` query. The TOML query in
`src/highlight/toml.scm` distinguishes table names from assignment keys
in `tree-sitter-toml-ng`. Env uses `src/highlight/env.rs` to scan just the
logical lines containing visible rows. It emits byte ranges for the same
palette mapping, preserving quote context across soft wraps. No process
environment lookup or variable expansion is involved.

Makefiles (#55) use `src/highlight/make.rs`. A line's meaning depends on the
lines above it (is it a recipe, is it inside `define`), so it scans the whole
file once per buffer version and the view takes the visible part. Roles are
painted over each other per byte: value, then references, then comments. A
`#` inside `$(…)` isn't a comment, as in GNU Make 4.3 and later. Older
versions, including the 3.81 that macOS has, treat it as one.
`makefile::is_makefile` (real tabs) uses the same file detection.

Grammars, queries and the capture → palette mapping live in
`src/highlight.rs`. The queries omit catch-all `(identifier) @variable`
patterns so more specific captures survive. Colours are resolved at draw
time; buffers over 2 MiB are left uncoloured.

`highlight::spans` (tests only) highlights a whole buffer from scratch and
is the reference the incremental results are compared with.

Each `EditorCore` owns a parser, query cursor and syntax
trees in `src/editor/syntax.rs`. All mutations go through `apply_edit`,
including multi-cursor edits, indentation, undo and redo. The parser reads
rope chunks directly. The view converts visible row boundaries to byte
offsets and queries that range. Scrolling reuses the document tree.
Embedded HTML script and style regions get separate trees when first
visible. See the [phase 4 design](2026-12-12-editor-widget-design.md#syntax-colouring-phase-4).

## File icons (#27)

`src/file_icons.rs` decides one icon per file or folder name (whole names
like `Makefile`, `go.mod`, `.env*` first, then extensions): a Phosphor
glyph or a short letter mark (`GO`, `M`), coloured from a palette role so
themes restyle them. `file_icons::paint` draws it in the Project tree,
editor tabs, Bookmarks, Commit, Find in Files, Errors and the palette.

## Go templates (#3)

`Lang::GoTemplate` files are parsed with the HTML grammar (so CSS and
JavaScript injections still work); `src/gotmpl.rs` tokenizes the
`{{ … }}` actions (a small hand-written scanner: there is no Go-template
grammar on crates.io) and `gotmpl::overlay` lays them over the HTML spans.
The editor caches the tokens per buffer version in `editor/syntax.rs` and
drops HTML syntax errors that only come from actions inside markup.

## Editor

`src/panels/editor.rs` draws tabs, errors and disk-change prompts; every
tab's text area is the custom editor (`src/editor/`, issue #2; egui's
`TextEdit` was retired in phase 6). `EditorCore` owns a rope buffer,
selections and undo history; `src/editor/view.rs` handles drawing and
input. Edits are copied back into `Doc.text`, which saving and the
changed-on-disk checks use. The caret and current-line look is locked:
see the look-and-feel doc and the `look_and_feel_is_locked` test.
Rows are `editor.line_height` × the font's line height; text, gutter
numbers and the caret (which keeps the font's text height) are centred in
each row. IME composition is drawn inline at the caret and kept out of the
document until commit; the editor publishes its text, selection and actions
to AccessKit for VoiceOver (#18).

With `editor.wrap_lines` enabled, `src/editor/layout.rs` records where each
continuation row starts. The view derives the available columns from the
viewport, gutter and font metrics. Painting, mouse input, keyboard movement
and IME cursor placement use the same mapping. File offsets and status-bar
positions remain logical. A single edit updates the affected lines and
shifts later breaks. A resize that changes the column count, a tab-width
change, a disk reload or multiple edits between layouts rebuild the map.
See [layout and wrapping](2026-12-12-editor-widget-design.md#layout-and-wrapping).

Each tab keeps its [completion list](2026-12-12-editor-widget-design.md#completion-phase-5)
in `ViewState`. The sample provider in `src/editor/completion.rs` reads
nearby words and small language lists synchronously. `view/popup.rs`
positions the list from the caret rectangle and handles navigation before
ordinary editing keys. Accepting an item uses the usual edit and undo path.
For Go selectors the editor resolves import specs in the file's Go syntax
tree. Each workspace owns a background worker in `src/godoc.rs`. It runs
`go doc -short` from the source directory and expands abbreviated groups
with `go doc -all`. Results carry a kind, name and signature. The worker
wakes the UI on completion. The active tab rechecks its caret, buffer
version and popup before displaying the result. Closing the popup cancels
the display while the worker can still populate the cache.

The worker shares in-memory results across tabs in the same directory.
Its disk cache in `.acky/cache/godoc.toml` keys on the import path, Go
version, target OS and architecture, and module and workspace manifests.
Open a fresh workspace to pick up manifest changes. To refresh changed
exports from a locally replaced dependency with the same manifests,
delete the cache and reopen the project.

Line commands (#67): `src/editor/lines.rs` works on the lines the selections
touch (`touched_lines`, which Tab and ⇧Tab share). `toggle_comment` gets each
line's marks from its language, or inside a page's scripts and styles from
`Syntax::embedded`, and escapes comment ends already in a line so that
commenting can always be undone by uncommenting. The menu goes through
`Doc::edit_lines`.

Folding (#28): `src/editor/folding.rs` turns the syntax tree into
`Region`s (header line, hidden lines, and whether the hidden closing line
is drawn after the `…` placeholder), per language node kinds; the outermost
region per header line wins and a closing line that opens another region
(`} else {`) stays visible. `Syntax::fold_regions` caches them per buffer
version (parsing only if the view hasn't). `EditorCore.folds` holds the
folded regions: `apply_edit`, the one path for every edit, undo and redo,
moves folds below an edit and drops any whose hidden lines (or header, when
lines change) the edit touches. `Layout::set_hidden` turns hidden lines
into hidden layout rows, and the layout's public `len`, `row` and
`row_index` count visible rows only, so movement, painting, hit testing
and AccessKit skip folds without knowing about them. `move_cursors` steps
over folded text; `select`/`set_cursor` (find, go to line, bookmarks,
VoiceOver) unfold what hides their target. `EditorState` saves header
lines per relative path to `.acky/cache/folds.toml` when fold versions
change, and restores them when a file opens.

The gutter's lanes are `editor::view::Gutter`, measured in cells after the
line numbers: run icons and breakpoints (#30), fold chevrons, change
markers (#16, #25), then the text. New gutter marks go in their lane.

`src/editor/decorations.rs` finds literal matches of the selection and
extracts syntax errors from the existing trees. Painting clips both kinds
of ranges to visual rows. Decorations are transient and leave the saved
text and dirty flag alone.

## Platform notes

- macOS: the title bar is merged into the window
  (`with_fullsize_content_view`); content starts 78px in to clear the
  traffic lights, and empty title-bar space drags the window. The system's
  own (transparent) title bar still drags the top 32 points by itself.
  Below that, `src/window_drag.rs` asks for the move at once, and only while
  the button is down (#6). egui's `StartDrag` asks at the end of the frame,
  too late for a quick flick: macOS ignored it and logged "Window move
  completed without beginning". A press shorter than about 20 ms can still
  do that. Linux uses `StartDrag`.
- `make app` builds `dist/ackyDevelop.app`, ad-hoc signed, with the app
  icon compiled from `assets/ackyDevelop.icon` by Xcode's `actool`
  (Liquid Glass `Assets.car` plus `.icns`); `make icons` re-renders the
  in-app PNGs from it. Releases and notarising are #7.
- Linux builds should work but aren't tested yet (#7). There will be no
  Windows version (Ackers, 2026-12-14).

## Testing

`make check` runs clippy (warnings as errors), the format check, all
tests (446 on 2026-12-15) and, when cargo-deny is installed (CI installs
it), `make audit` against `deny.toml` (#43). Dependabot opens weekly pull
requests for crates and actions. Whole-app tests in `src/app/tests.rs` and `src/app/tests/` drive
`AckyDevelop::frame` headlessly in a temporary project
(`AckyDevelop::for_tests` never touches the user's settings or recent
projects) and press prompt buttons through AccessKit. The look lock
(`look_and_feel_is_locked`) must keep passing; never edit its expected
values without Ackers' agreement.

Unit tests sit next to the code they test:
settings round-trip and defaults, palette shades, project grouping and
initials, git branch reading, highlighting per language, file tree listing,
line/column maths, editor save/close/dirty rules, and the disk-change cases
(clean reload, refused overwrite, keep mine, reload, deleted file). Tests
that touch files use a fresh folder under the system temp directory.

The editor tests cover row boundaries, tabs, wide characters, CRLF,
movement, selection, edits, undo and reloads. A headless egui test checks
gutter labels and the cursor rectangle after clicks, movement and resizing.
Run `cargo test preview_reflows` for that test alone.

`cargo test editor::syntax` compares the editor's output with fresh highlights
after edits and undo. `cargo test preview_queries` checks that the view
clips a long wrapped comment to the visible rows.

`cargo test completion` checks character offsets, undo and stale results.
`cargo test imported_dot` checks Go member filtering and insertion.
`cargo test local_module_dependency` exercises module lookup and disk caching.
`cargo test popup` covers keyboard and mouse controls, focus and placement.
`cargo test decorations` covers wrapped matches, missing tokens and
embedded syntax errors. See the [manual checks](2026-12-12-editor-widget-design.md#verification).

## Inline suggestions (#35)

The [suggestion guide](suggestions.md#implementation-and-verification) covers
request cancellation, context bounds and per-tab state. `src/suggestions.rs`
uses reqwest with rustls and a Tokio runtime on a background thread.
`src/editor/inline.rs` handles debounce, reply identity and undoable acceptance.
The synchronous editor path never waits for HTTP. Settings own the endpoint,
model, enabled flag and API key in the global file.

Suggestion integration options include `delay_ms` (default 650, maximum
10,000) and an optional `trigger_shortcut` parsed by the shared command
shortcut parser. Model discovery uses the authenticated `/models` route
on a background thread. Settings retains one discovery request per
endpoint/key pair. Configuration and network errors use the toast component.
Per-tab error delivery suppresses repeated identical failures until success
or configuration changes.

## MCP server (#34)

Both ways in lead to the same place:

```
client ── stdio ── ackydevelop --mcp ── unix socket ─┐
client ── HTTP, 127.0.0.1, token ────────────────────┤ server.rs (threads)
                                                     └─ channel ─ host.rs (UI thread) ─ tools.rs
```

- **`protocol.rs`** is JSON-RPC and the tool list, with no idea of the editor. The
  bridge answers everything but tool calls itself, and looks for an editor at each
  call, so either end can restart.
- **`server.rs`** has a socket per window in `<config folder>/mcp/` (folder 0700,
  socket 0600) and one small HTTP server. HTTP needs the token, and refuses a `Host`
  or `Origin` that isn't this computer, so a web page can't use it. A window that
  can't have the port tries again every 5 seconds.
- **`host.rs`** answers calls in `AckyDevelop::poll_mcp`, called from `frame` and from
  eframe's `logic`, which also runs while the window is hidden. Slow reads go to a
  thread. A call whose client has cancelled or gone is dropped, with its question.
- **`tools.rs`**: anything that changes something becomes a `Question`. After **Allow**
  it's worked out again from the start, because the file may have changed meanwhile.
  The card can't be answered for its first 0.6 seconds, in case a click was meant for
  something else, and writes out control and invisible characters.
- **`secrets.rs`** is the never-send rule for clients. Files go through
  `suggestions::never_send`; every answer goes through `hide`. Lines are judged whole,
  in the whole file, so a search, a selection or a guess at `old_text` can't find out
  what a hidden line holds. New tools must keep to this. `Hidden` is the same check
  for code sent to a model (#37): each secret line becomes a numbered marker, put
  back in the answer by `restore`. `suggestions::complete` and `ask` use it for every
  provider off this Mac (`Provider::on_this_mac`). `never_send` is `NEVER_SEND`
  plus your own patterns (#41), set from settings by `use_never_send`.

### Testing it

`make mcp-test` runs `tests/mcp.rs`: the real program, driven as a client would.
`tests/editor` is the harness, and is as useful for testing the rest of the app:

```rust
let mut editor = Editor::start(&[("a.txt", "one\n")], true); // own HOME and project
let mut client = editor.bridge();                            // or editor.http()
let edit = json!({"path": "a.txt", "old_text": "one", "new_text": "two"});
client.tool_then(&mut editor, "edit_file", edit, "Allow").unwrap(); // presses the button
editor.press("Cmd+S");
assert!(editor.look().has_button("MCP on"));
```

It starts `ackydevelop --headless <project>`, which takes `look`, `click`, `type`,
`press`, `run` (a command's id) and `shot` as lines of JSON on stdin (`src/headless.rs`).
Release builds don't have it.

`shot` (`editor.picture(path)`) draws the window off-screen with wgpu and saves a PNG; it
needs a graphics card. `make gallery` uses it to picture every page in
[design.md](design.md). Settings opens inside the window there, not in one of its own.

## Bottom panel tabs (#49)

`Layout.bottom` is the tool shown (`None` hides the panel) and
`Layout.tools` the tool tabs open, in the order opened; terminal sessions
are tabs too, from `TerminalPanel.tabs`, so Terminal is never in `tools`.
Everything that opens a bottom tool goes through `Layout::show_bottom`
(adds the tab once, selects it); the left strip and View menu toggles use
`toggle_bottom` (hide when it's showing; tabs stay). `close_tool` selects
the right-hand neighbour, else the left, else a terminal, else hides;
`terminals_gone` does the same when the last terminal closes.
`panels/bottom_tabs::strip` draws the row (pills with their own ×, then
+) above the shown tool and returns a `StripAction`; each tool's body
keeps its controls but no longer its own title. `BottomTool::Problems`
is shown as **Errors**, with the error count. Open tool tabs are saved
with the session (`bottom_tabs`, #50).

### Floating tabs (#57)

`src/app/bottom.rs`, a child of `app`, draws what each tab contains
(`tab_contents`) and the windows tabs can float in (`floating_windows`).
`Layout.floating` lists the windows. A floating tab stays in `Layout.tools`,
or in `TerminalPanel.tabs` with `Tab::floating` set, so its state doesn't
move, its place is kept and a saved session has it docked. The strip draws
what's left (`docked_tools`), and `TerminalPanel::current` is the active
terminal only if it's docked.

Each window is an immediate viewport, like Settings, with an id from its tab.
egui keeps keyboard focus per viewport, so a terminal is focused from inside
its own window's closure. Things a window leads to outside it come back as an
`Outcome` and run afterwards, in the main window's context.

- `Layout::show_bottom` raises a floating tool's window instead of opening a
  tab, so every existing caller does the right thing. The exception is a new
  debug session, which leaves the keyboard with the program.
- The menu bar takes shortcuts whichever window is in front, so
  `Workspace::floating_command` sees each command first: text commands go to
  the window as events, ⌘W reattaches, and ⌘F searches that terminal.
  Commands that show something in the main window bring it forward
  (`raise_main`).
- The app tests give each window its own input and focus with
  `set_immediate_viewport_renderer` (`src/app/tests/floating.rs`).

## YAML checking (#48, #52)

`yaml_check::check` takes a whole YAML text and returns its problems as
`Finding`s: severity, a char range to underline, a message whose first
line is what's wrong and whose optional second line is the fix in words,
and an optional `Fix` (a label and edits). Files over 1 MB aren't checked.

**Templates** (`yaml_check/template.rs`). `Template::parse` finds the Go
template actions and the blocks they make. `render(variant)` gives a
`Work`: the chars to parse, each with its offset in the file and whether
it's hidden. An action that outputs something becomes letters; one that
doesn't is hidden, as are lines with nothing but actions, `define` bodies,
and all but one branch of each block. Variant *n* keeps the *n*th branch
(or the last); there are as many as the longest `if … else if …`, at most
4. `${{ … }}` (GitHub, Azure) always counts as output.

**Parsing.** `parse` reads `yaml-rust2`'s events one at a time with its own
stack of open mappings and lists (the crate's `load` recurses, so deep
nesting could overflow the stack) and collects repeated keys. Two things
in the crate are worked around: it rejects a closing bracket, or later
lines of quoted text, that aren't indented past the enclosing block, which
libyaml accepts, so those lines are indented and the text parsed again;
and its char index drifts in long files, so positions come from line and
column.

**Several problems.** The parser stops at the first error. `explain` turns
its message into a `Problem` by pattern; then `hide` removes the line at
fault and everything under it (for wrong indentation, its later
neighbours too) and the text is parsed again, up to 20 times. A problem is
dropped if it's on or before the last one's line, is an alias whose anchor
was hidden, or goes away when template blocks it isn't in are left out
(`certain`). The rule is to miss a problem rather than invent one.

**Fixes** only insert text, apart from tabs, so template actions survive.
A fix is kept only if the text with it parses past the problem's line. For
tabs, the widths 2, 4, 8 and 1 are tried and the one that gets furthest
wins. `panels/yaml_fix.rs` previews a fix; applying it is one
`Doc::replace_ranges`. A preview is for one text version and closes if the
text changes.

**In the editor**, `refresh_yaml` (`panels/editor.rs`) runs per shown YAML
tab: the first check is immediate, later ones 0.3 s after the last edit,
on a thread; only the answer for the current text version is used. The
result goes into `view.diagnostics` (the squiggle and hover, the path
gopls' messages already take, cleared on every edit so a mark never sits
on the wrong text), `Doc.yaml.findings` (for fixes) and
`Doc.yaml.problems` (`lsp::Diagnostic`, source "YAML").

**Unopened files.** `yaml_check::project::Scanner` checks the project's
YAML on a thread, asked at the same times as the index scanner and reading
only files whose stamp changed. `Workspace::yaml_problems` merges the two:
a tab that has been checked replaces what's known about its file on disk.
`problems::show` lists them with gopls' and `problem_counts` adds them to
the title bar and the Errors tab.

The syntax tree's own error marks are turned off for YAML (`syntax.rs`):
they had no explanation and, on templates, covered whole files.

To check the checker after changing it, run it over a lot of real YAML (the
Go module cache has thousands of files) and compare with libyaml, for
example `Psych.parse_stream` in Ruby: it shouldn't object to anything
libyaml accepts, repeated keys aside.

## Git diff tab (#45, #42, #53)

The diff is an editor tab, not a window: `Doc.diff: Option<Box<diff::Viewer>>`
makes a tab with no text (`Doc::is_diff`; `EditorState::open_diff` adds one
or reuses the tab comparing the same two things). `EditorState::active_doc`
returns None while one is showing, so commands, the status bar and the like
see "no file"; `active_tab_id` and `commands::State::has_tab` keep ⌘W
working. `editor::show` takes the viewer out of the doc, draws it with
`&mut EditorState` (it reads unsaved buffers for the "Open buffer" side, and
Rollback edits the file's tab) and puts it back. `diff::Viewer` loads the file list and the diff on the git
worker as before; when a diff arrives it computes syntax colours for each
side once (`editor::highlight_spans`, a whole-text parse) and where each
change starts. `paint` draws the visible rows itself: line numbers fixed,
text offset by one shared `across` (shift+wheel, a swipe, or its own scroll
bar under the rows), changed rows tinted. F7 / ⇧F7 and the ↑ ↓ buttons
scroll to the next or previous change (`View::step`), keeping two rows of
context.

**Clone and New Project (#69).** `new_project::Job` runs a `Plan` on its own
thread. It builds in a hidden `.acky-new-*` folder beside the destination, then
renames it without replacing, so failing or cancelling leaves nothing. Dropping
the job (Cancel, closing the window, opening something else) kills git's process
group and waits for the clean-up. `git/clone.rs` reads progress from stderr and
keeps the other lines as the error. Git never prompts: `GIT_TERMINAL_PROMPT=0`,
and `SSH_ASKPASS_REQUIRE=force` keeps ssh off a terminal we were started from.

**Stashes (#65).** `git/stash.rs` knows a stash by its commit hash, since
`stash@{n}` moves. `save` refuses during a merge or rebase, because
`git stash` resets the tree and would end it. `apply` checks every file first:
git restores a stash's unversioned files even when it refuses the rest. It tries
`--index`, then without. Conflicts with no operation in progress are labelled
"Stashed changes" by `conflict::sides`. Unversioned files live in the stash's
third parent, compared against `review::NO_FILE`.

**Rollback Changes (#66).** `git/rollback.rs` has `plan`, which lists what
would happen to each file and which the question shows, and `run`, which plans
again and does nothing unless it gets the same answer (paths, sizes and times).
Restoring could make git delete an unversioned file or folder that has taken a
name, so `plan` refuses that, and anything during a merge or rebase. Tabs then
take the old text with `Doc::adopt_disk_edit`; `Workspace::rolling_back` keeps
the disk check from reloading them first, which would drop their undo history.

**Rollback (#53).** `Diff::changes` groups the changed rows and
`Diff::rollback` turns one into a char-range edit from the diff's own lines,
so line endings and a missing final newline come back exactly.
`EditorState::roll_back` applies it to the file's tab (opening one behind the
diff) through `Doc::replace_ranges`, one undo step, and only if the tab's text
is still the text the diff was made from; otherwise nothing changes and the
diff reloads. Offered only for HEAD against the working tree with the file on
both sides. Rows are laid out with no item spacing, because `show_rows` adds
it to each row's height and F7 would land short.

## Plugin Runner (#40)

`src/plugins.rs` is the UI-free core: `Plugin` (name, `Mode::File` or
`Selection`, command, shortcut, `files` globs, `on_save`, `insert` for a
selection plugin that inserts its output at the caret), the project file
(`load_project`, and `save_project`, which writes through
`project_dir::write_shared` and refuses a command that `sets_a_secret`),
`run` (a thread running `sh -c` in its own process group, with stdin fed
and both outputs read on threads, a timeout and `Running::stop`, killing the
whole group), `environment`, `selection_result` and `minimal_edit` (the
smallest single edit between two texts). `src/app/plugin_host.rs`, a child of
`app`, is the workspace side: `PluginState` (the project's plugins and the
file's text, the current run, the queue of run-on-save runs),
`plugin_rows` (every plugin with why it can't run now, for the ⋮ menu, the
palette and the shortcuts), `run_plugin`/`start` (save first, build the
environment, spawn), `plugin_tick` (once a frame: pick up a finished run,
start queued ones after saves, reread `.acky/plugins.toml` every 2 s, write
edits made in Settings) and `finish_plugin`, which applies the result as one
undo step (`Doc::replace_ranges` for a selection, only if the text is
unchanged; `Doc::adopt_disk_edit` for a file, only if the tab wasn't edited
meanwhile). `Doc::take_just_saved` lets saves trigger run-on-save plugins
(a plugin's own save-first doesn't).

**Trust.** A project's plugins run only if `settings.approved_plugins`
holds exactly the file's current text for that project folder
(`Workspace::plugins_approved`); a changed file is unapproved again, and
editing one plugin of an unapproved file in Settings does not approve it.
The approval also records the project files the commands run (#49):
`plugins::scripts` finds them (paths a command names inside the project,
files with a script extension, and the file a runner reads: Makefile,
justfile, package.json, Taskfile), and `settings.approved_plugin_scripts`
keeps a SHA-256 of each. They're hashed again on the 2-second check of the
plugin file; any difference unapproves, and the notice and banner say
which file changed. A project plugin reads the file and its scripts once
more as it starts (#102), so one changed between two checks (a pull just
before Run) doesn't run unapproved. An approval from before #49 recorded none,
so plugins that run a project script ask once more.
`panels/plugin_settings.rs` draws Settings › Plugins (cards, a shortcut
recorder, shortcut-clash warnings, the approval banner); the ⋮ menu is in
`title_bar.rs`; palette rows are `Item::Plugin`.

**Icons and pins (#59).** `Plugin::icon` is a name from
`panels/plugin_icons.rs` (the list, the glyphs and the picker); an unknown one
draws the generic icon and is kept in the file. `Plugin::pinned` puts it in
`tool_strip::show_right`, which uses the same `plugin_rows` as the ⋮ menu, so
what can't run there can't run from the strip. Neither is written unless set,
so files from before don't change (a changed project file needs approving
again).

