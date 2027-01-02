# ackyDevelop plan

[GitHub issues](https://github.com/ack3rs/ackyDevelop/issues) track scope and
status. This plan sets the delivery order. Update it when issues open, close
or change priority. F-numbers refer to the [feature designs](2026-12-12-features-plan.md).
On 2026-12-16 the GitHub issue tracker was recreated. The five outstanding
issues were restored. The table below maps their original numbers to the
current issues. Historical issue numbers elsewhere in this plan refer to the
previous tracker.

| Original issue | Current issue |
|---|---|
| #5 | [#1 Hand-test the interactive flows](https://github.com/ack3rs/ackyDevelop/issues/1) |
| #7 | [#2 Releases](https://github.com/ack3rs/ackyDevelop/issues/2) |
| #19 | [#3 Public launch](https://github.com/ack3rs/ackyDevelop/issues/3) |
| #38 | [#4 Own shell integration](https://github.com/ack3rs/ackyDevelop/issues/4) |
| #41 | [#5 Project View](https://github.com/ack3rs/ackyDevelop/issues/5) |

New on the current tracker: [#6 Interface polish](https://github.com/ack3rs/ackyDevelop/issues/6)
tracks cleanup of Git notifications, branch controls and the project tree.

## Done

- #102 Hardening (2027-01-02): git's own look-only calls also switch off the network and signing programs a repository names, and `remote show` looks only with `-n`; a project plugin's file and scripts are read again at Run, so a script changed by a pull a moment before isn't run unapproved; a plugin is stopped with `kill_process_group`, not a `kill` found on PATH; gh runs in its own process group, so a timeout stops everything it started, and it stops past 8 MiB of output.
- #173 Git follow-ups (2027-01-02): a submodule whose git data is gone is reported instead of looking clean; an HTTPS remote that never accepts the connection is given up on after 15 s, not the system's 75 s; and a branch merged and then deleted on the remote is offered **Delete This Branch** (checks out the default branch, updates it, deletes the branch).

- #158 Git hardening, #159–#171 (2027-01-02): status, branches and the gutter no longer wait behind a running action, which can be stopped from the status bar. Remotes that stop answering time out. Update and Sync use git's autostash, so Abort and Continue give uncommitted work back, and they stop to ask about a force-pushed or deleted upstream instead of undoing it. A damaged repository says what's wrong rather than "Not a Git repository" or an endless spinner, and the repository is looked for again when `.git` comes or goes. Also fixed: new repositories before their first commit; a missing remote; stale rebases; Commit during a merge; commits on a detached HEAD; typed names taken as options; names with `/`; busy clicks that did nothing; raw git messages; and the branch popup with thousands of branches (11.7 ms a frame, now 0.7 ms). The popup's options open beside it in every corner. The loose ends went to #173.

- #44 Activity per project, #95 module update follow-ups (2026-12-30): each Activity line records the window's project and, once lines come from more than one, shows it dimmed. The window copies only the rows on screen, not the whole log every frame. Check for Newer Module Versions clears failed updates; the outdated check uses `-mod=readonly`, so `vendor/` no longer stops it; a second update asked for while one runs is said in Activity; a timeout stops `go` and everything it started (a process group); and a failed `go get` never puts go.mod back over a save made while it ran.

- #136 Git info, #135 Close all, #45 Open files follow-ups (2026-12-30): the status bar counts files and lines changed since HEAD, leaving out binary files (git status now runs every 2 s whatever the side panel shows). The Open Files header has a × that closes every file, asking about unsaved ones in turn. Rows and tabs have Close, Close Others, Close All, Close Saved and Reveal in Project. The list takes ↑/↓, Enter, Delete and ⌘W, reorders by dragging (kept in the session), and says "unsaved" to screen readers. With the list out of sight the status bar counts unsaved files. See the [guide](README.md#status-bar).

- #43 Dependency checks (2026-12-30): `make audit` runs cargo-deny against `deny.toml`: RustSec advisories, licences GPLv3 can take, crates only from crates.io, duplicate versions as warnings. `make check` runs it when cargo-deny is installed, and the Build workflow installs it (pinned release binary). The first run found three advisories in zbus and zvariant (D-Bus, Linux accessibility only), fixed by updating the lockfile, and a yanked `field-offset`, also updated. `ttf-parser` is unmaintained with no upgrade, and winit, fontdb and resvg need it too; it's recorded in `deny.toml` with the reason. Dependabot opens weekly pull requests for crates and actions.

- #100 CI on pull requests (2026-12-29): the Build workflow runs `make check` on every pull request and every push to `master`, not only for a release tag; only a tag packages the app. A second job proves Cargo.toml's `rust-version = "1.96"` (the oldest Rust ghostty-vt builds with).

- #94 Newer module versions (2026-12-29): a **!** in the gutter beside each go.mod `require` (dim for indirect ones) and each go.work `use` with a newer version, with **Update**, **Update all** and **Update workspace**. The status bar counts every go.mod in the project. Two `go list` checks are merged so one failing hides nothing; gopls's check_upgrades comes later behind a switch. See the [guide](README.md#newer-module-versions) and the [design](superpowers/specs/2026-12-29-gomod-updates-design.md). Follow-ups: #95. Also found: #96, a release test failing on master since #91.

- Completion benchmark (issue 21 on GitHub, 2026-12-22): `make bench-completion` measures each suggestion model on 600 lines of real Go, Rust and TypeScript, built as the editor builds requests, and writes [suggestion-benchmark.md](suggestion-benchmark.md). On an M2 Max: Qwen 0.5B finishes 47% of lines exactly in 0.12 s, Qwen 1.5B 60% in 0.35 s, Mellum 4B 65% in 1.2 s, Apple Intelligence 2% in 1.0 s. It chose no default: suggestions start with nothing chosen (Decisions). The numbers go into the guide instead. It also found Apple Intelligence inserting an echoed `<CURSOR>` and repeating the word being typed; both are fixed.
- #72 Robot logo and #73 Acknowledgements (2026-12-15): Settings › About shows the app icon, and every open-source project built in with its licence and a link. `make acknowledgements` writes the list from Cargo, and `make check` fails when it's out of date.
- #74 Design polish (2026-12-15): every page uses bold titles, dimmer help, tick boxes, filled buttons and space instead of boxes, after GoLand's settings. [design.md](design.md) describes each page and holds the sizes and shades: change a number there and rebuild. `make gallery` draws every page to a picture.
- #34 Integrated MCP server (2026-12-15): clients such as Claude Code can read the open project, and edit, save and run things once you press Allow. They connect with `ackydevelop --mcp` or over local HTTP with a token. Off until enabled in Settings; the status bar shows which. `.env` files and keys are never given out, and lines that look like secrets are hidden. With it came a test harness that drives the real app without a window (`make mcp-test`). See the [guide](README.md#mcp-server) and [architecture](architecture.md#mcp-server-34).

- #71 Terminal input methods (2026-12-15): Japanese, Chinese and dead-key accents compose at the terminal's cursor, and only finished text reaches the program. Checks by hand are on #5. See the [guide](README.md#terminal).

- #69 Clone and New Project (2026-12-15): the Welcome screen clones a repository with progress and Cancel, and makes empty or Go projects. See the [guide](README.md#starting-a-project).

- #65 Stash (2026-12-15): the Commit tool's **Stash** tab makes, lists, applies, pops and drops stashes, with their files and diffs. See the [guide](README.md#commit-push-and-update).

- #68 Structure and Notifications (2026-12-15): **Structure** (⌘7) outlines the active file and follows the caret; the **bell** lists the session's messages, with a dot for unread ones. See the [guide](README.md#layout).

- #70 Go to symbol (2026-12-15): `@` lists the current file's symbols and `#` searches the project's: Go declarations, routes, templates and CSS classes. See the [guide](README.md#command-palette).

- #66 Project menu Git actions (2026-12-15): **Rollback Changes…** on a file or folder, which lists what will be lost first, and **Show History**. See the [guide](README.md#project-file-operations).

- #64 Recent Files (2026-12-15): **⌘E** lists the files you've had showing in the project, newest first; ⌘E then Enter goes back to the previous one. See the [guide](README.md#command-palette).

- #67 Edit menu line commands (2026-12-15): **Comment Line** (⌘/), **Duplicate Line** (⌘D), **Indent** (⌘]) and **Outdent** (⌘[), on the caret's line or every selected one. See the [guide](README.md#editing-lines).

- #59 Plugin icons and shortcuts (2026-12-15): choose one of 37 icons for a plugin and pin it below Notifications, where it runs by the same rules as the ⋮ menu. The left strip's **…** button, which did nothing, is gone. See the [guide](README.md#plugins).

- #63 Plugins on the Welcome screen (2026-12-15): opens Settings › Plugins.

- #62 Failed update message (2026-12-15): says how to resolve the conflicts in the Commit tool. A test stops messages promising what a ticket will bring.

- #61 Branch popup's Git actions (2026-12-15): **Commit…**, **Push…**, **Update Project…** and **New Worktree…** run from the branch popup, by mouse or keyboard, as they do from the Git menu.

- #58 Clickable links in comments (2026-12-15): the destination in a `LINK:` comment is underlined, and clicking it opens the file, as its row in Bookmarks does. Dragging across it still selects. Examples in strings aren't links. See the [guide](README.md#bookmarks-todos-and-links).

- #57 Float bottom-panel tabs (2026-12-15): right-click a tab › **Float** gives any terminal, Find in Files, Errors, Git or Debug its own window. **Reattach**, ⌘W or the red button puts it back in its old place; nothing running is stopped. Tried in the real app by Ackers. See the [guide](README.md#floating-tabs).

- Debugger fixes (2026-12-15, asked for while using it, no ticket): clicking a line number toggles a breakpoint; **Resume** shows the program as running, so Pause works after it (Delve confirms Resume with a reply, not an event); right-click a variable, in the Debug window or the code, › **Add to Watches**.

- #6 Window drag warning (2026-12-15): the app asked macOS to move the window at the end of the frame, after a quick flick was already over. It now asks at once and only while the button is down, and leaves the top of the bar to macOS, which drags it anyway. Quick flicks low on the title bar now move the window too.

- #55 Makefile syntax colours (2026-12-15): `Makefile`, `makefile`, `GNUmakefile` and `*.mk` have colours for targets, prerequisites, variables, references, functions, directives, strings and comments. See the [guide](README.md).

- #60 `make debug` (2026-12-15): the Makefile is the only configuration. `make debug`, from the menu, 🐞 or typed, runs the program under Delve in a terminal tab and the Debug window attaches to it; output and typing stay in the terminal. ▶ runs the `run` target and ⌘B the `build` target. Missing targets are offered, with the lines shown first; so is installing Delve. New: watches. Run configurations are gone. Changed from the ticket: each debug build has its own name, because with one shared name a second session lost its program (#54). See the [guide](README.md#run-and-debug).

- #56 Edit Makefile commands before running (2026-12-15): `# ackyDevelop: param` directly above a target marks it in the `make ▾` menu; picking it leaves `make <target>` at the prompt of a new tab until you press Enter. The menu now also closes when a target is picked with VoiceOver.

- #46 Flaky Git log test (2026-12-15): a real fault. When HEAD or a filter changed, the log gave way to a spinner until it had reloaded, so it blinked and lost clicks. It now stays up until the new one is ready. Under load the test failed 22 of 416 runs before and none of 416 after.

- #54 Flaky debugger test (2026-12-15): also real. Every debug session built to the same temp file, which dlv deletes when a session ends, so overlapping sessions broke each other. Each now has its own.

- #43 Breakpoints follow edits (2026-12-15): breakpoints stay with their lines through edits, undo, formatting and reloads; discarded edits put them back; a running program keeps its own line numbers and the editor translates. See [architecture](architecture.md#running-and-the-debugger-30-60).

- #52 YAML checking follow-ups (2026-12-15): every problem in a file is listed, not only the first; **Fix…** in the Errors tab or ⌥↩ previews a fix and applies it as one undo step; repeated keys are warnings; YAML files that aren't open are checked in the background; `if/else` branches in Helm charts are checked one at a time. Also fixed: valid files with a closing bracket or quoted text at the key's level were reported as errors, and marks drifted in long files. Compared with libyaml on 8,793 real files: no false errors. See [architecture](architecture.md#yaml-checking-48-52).

- #4 Remove unused panel files (2026-12-15): deleted `toolbar.rs`, `navigator.rs` and `console.rs`, uncompiled leftovers from the first shell.

- #40 Plugin Runner and #26 Reformat (2026-12-14): shell-command plugins on the file or the selection, from the ⋮ menu, the palette or a shortcut; set up in Settings › Plugins (personal, in settings.toml) and `.acky/plugins.toml` (per project, off until approved); save first, one undo step, failures change nothing, timeout and Stop, run on save with file patterns. gofmt, goimports and prettier are the examples that cover #26 (its built-in fallback for tool-less file types wasn't built). See the [README](README.md#plugins).

- #53 Diff: roll back a change (2026-12-15): a Rollback button between the sides for each change against HEAD, applied as one undoable edit in the file's tab; refused, and the diff reloaded, if the file has moved on. Also fixed F7 landing short of changes far down a file.

- #45 Diff as an editor tab and #42 Diff viewer polish (2026-12-14): the Git diff opens as a "Diff: <file>" tab instead of a floating window (reused for the same comparison, ⌘W closes it); both sides have syntax colours and tinted changed lines, scroll across together with a reachable scroll bar, and F7 / ⇧F7 (or ↑ ↓) step through the changes. App tests open the diff, step, scroll across and toggle blame.

- #48 YAML error explanations (2026-12-14): YAML tabs are checked as a whole by a background `yaml-rust2` check; the problem is underlined with a plain-words explanation and a suggested fix on hover, listed in the Errors tab (click to go there) and counted in the title bar, without gopls. Helm templates (`{{ … }}`) are checked around their actions, which fixes the issue's file being underlined on every line. See [architecture](architecture.md#yaml-checking-48-52).

- #39 Palette: find settings (2026-12-14): the palette lists settings by label (and help text) beside commands and files; picking one opens Settings on its pane, scrolls to the row and flashes it.

- Notifications into Activity (2026-12-23): no more corner pop-ups. Every message (Git, plugins, Run/Debug, saving first, AI prompts, code suggestions, settings.toml problems) is an Activity line with its full text on hover and right-click › Copy. A failure opens the Activity window, which closes after 8 seconds unless you point at it or had it open. A code suggestion error is said once, not on every keystroke.

- YAML colours (2026-12-23): keys red, plain values in the text colour, numbers in a new yellow **Numbers** palette colour, `apiVersion`/`kind` values purple, Helm `{{ … }}` coloured as Go templates. Keys and values are also read line by line, since a Helm line can stop the YAML grammar parsing the file.

- Breadcrumbs (2026-12-23): a strip under the title bar with the open file's path; each part lists its folder, folders open beside, files open in a tab; right-click for Reveal in Project, Copy Path, Reveal in Finder; folds the middle into `…` when narrow. Settings › Editor › Show breadcrumbs and View › Breadcrumbs, on by default. App tests click and key through the lists. Design: `superpowers/specs/2026-12-23-breadcrumbs-design.md`.

- #51 Nesting guides. Settings › Editor › Show nesting guides draws lines at indentation stops, including across blank lines within a block. Off by default.

- #49 Bottom panel tabs (2026-12-14): one flat tab strip (every terminal, then Find in Files, Errors, Git and Debug as opened, then +); tabs close with their own ×, switching keeps each tool's state, the last tab closing hides the panel, open tabs are remembered. Problems is now called Errors.

- #47 Space below the end of a file (2026-12-14): scrolling stops with a quarter of the editor's height below the last line (was half); a file that fits doesn't scroll; shrinking a file pulls the view back.

- #50 Reopen a project where you left it (2026-12-14): tabs, carets, scroll positions, the active tab and the side and bottom panels come back, from `.acky/cache/session.toml` (git-ignored).

- #35 Code suggestions (2026-12-14). Configurable chat-completions endpoint, global-only key, debounced ghost text, Tab acceptance, Esc dismissal and request cancellation. See [inline suggestions](suggestions.md).

- #44 Autocomplete tweaks (2026-12-14): the CSS class list shows each class's file on the right (project-relative, `+N` when several files define it) in a wider popup, and opens as soon as you type the opening quote of `class="` (also routes and template names). Also fixed the flaky Git log test, #46.

- #11 Editable themes (2026-12-14): named themes in `settings.toml` (`[themes."Name"]`: palette, interface/editor/terminal fonts and sizes, item spacing, button padding); Settings › Appearance chooses, duplicates, renames and deletes them, opens the file in a tab and reloads it (also automatic when the file changes). Bad values fall back and are listed; older files move into the Default theme, which keeps the locked look. Settings rows now wrap long help beside their controls. See [themes](themes.md).

- #16 Git diff and blame. Side-by-side comparison for commits, the working tree and unsaved buffers, changed-file selection, branch comparisons and per-tab blame. See [Git diff and blame](README.md#git-diff-and-blame).

- #22 Suggestions as I type. Ranked Go completions with matched-letter highlighting, scope and recent acceptance. The clickable index status item tracks Go declarations, CSS classes, routes and templates. See [Completions and highlights](README.md#completions-and-highlights).

- F1 theme and colours, F2 Settings and F3 files, tabs, saving and syntax colours.
- #1 External file changes (F3a). Keep its overwrite protection in every later feature that writes files.
- #2 Custom editor (F3 step 3): all six phases; the only editor. Caret, current-line look and line height 1.10 are signed off and locked.
- #18 IME and screen readers.
- #21 Bookmarks (F3b): Bookmarks, TODOs and Links pane (⌘2), background project scan, and the per-project `.acky/` folder (see [architecture](architecture.md#project-folder-acky)).
- #3 Go template colours: `.gohtml`/`.tmpl`/`.gotmpl` files ("Go Template") get `{{ … }}` actions coloured over HTML/CSS/JS by `src/gotmpl.rs`.
- #27 File icons: `src/file_icons.rs`, Monokai Pro–inspired coloured marks (own artwork) in the Project tree, editor tabs and Bookmarks pane, coloured from the palette.
- #31 Rounded editor edges: outer corners of the pane block rounded; the window clears with the chrome colour so they blend.
- Also done since: font-size steppers and a line-height setting (default 1.10, stepper in 0.05), the Liquid Glass app icon (`assets/ackyDevelop.icon`), every side panel using the editor's background, history rewritten without co-author trailers (no AI attribution in commits from now on).
- #17 Git log, conflicts and worktrees (F6d, 2026-12-13): Git tool log with a lane graph, ref badges, branch/author/path/text filters and commit details (files open their diff); conflict banner and three-pane resolver (theirs | result | yours, labelled per merge/rebase, per-hunk take and edit, Apply marks resolved, Continue/Abort); worktrees (add from the branch popup, open in a new window, remove with the main one protected and uncommitted work confirmed). F6 (first-class Git) complete.
- #24 Top-right bar, stage 2 (2026-12-13): C runs the debugger on the selected configuration and D shows or hides the Debug window (with #30); F was done with #29, H with #13. Icon buttons now carry their tooltip as an accessible label.
- #30 Run configurations and debugger (F11, 2026-12-13): `.acky/run.toml` configurations (go run, go test, make, command; folder, env file, env), default `go run .`, title-bar dropdown and Edit Configurations, Run in named terminal tabs, Stop (Ctrl-C then kill), Build; Delve debugger over DAP with gutter breakpoints, paused-line highlight, Debug tool window (⌘5: step/continue/pause/stop, frames, variables, console); clear message without dlv. Breakpoints following edits split to #43.
- #15 Git commit, push and update (F6b, 2026-12-13): Commit tool (left strip, ⌘0, ⌘K): ticked files committed as on screen with `--only` (decision: whole file; other staged files untouched; unsaved files listed and saved), Amend, recent messages, Commit and Push; Push dialog (⇧⌘K) with outgoing commits and files, set upstream, force-with-lease, no automatic force; Update Project (stash, pull merge/rebase per Settings › Version Control, restore; conflicts named); git results as bottom-right notifications.
- #14 Git status and branches (F6a, 2026-12-13): branch popup (search over branches and actions, Recent with ★ favourites, Local/Remote trees by prefix, ahead/behind, › submenu with checkout, new, rebase, merge, update, push, rename, delete; prompts; keyboard), Git menu and palette commands, status bar items (position, line endings, encoding, per-file indent, type, branch, read-only lock, background work). Checkouts reload clean tabs and guard edited ones; git's refusals are shown.
- #25 Git change colours (2026-12-13), with the start of #14 and #16: `src/git.rs` repository service (git CLI, worker thread, HEAD/branch refresh, files at HEAD), gutter change markers against HEAD (green added, orange modified, grey deleted notch, in #28's change lane), click for the old text and Rollback, title-bar branch follows checkouts.
- #13 Go, HTML and HTMX (F5, 2026-12-13): project index (`src/index.rs`: CSS classes, Go routes incl. Go 1.22/chi/echo/gin, templates; background scanner, `.acky/cache/index.toml`, tabs override disk); `class="…"`, `hx-get="…"`, `{{template "…"`, `hx-*` completions and ⌘-click/F12 definitions; gopls client (`src/lsp.rs`, Ackers approved) for Go completions, definitions and diagnostics; Problems panel; title-bar error count (#24 H).
- #28 Code folding (2026-12-13): fold regions from the syntax trees (Go, HTML, CSS, JS, Markdown, YAML, TOML), GoLand-style `{…}` placeholders, chevrons on gutter hover, ⌥⌘[ / ⌥⌘] / ⇧⌥⌘[ / ⇧⌥⌘], navigation and edits unfold, state in `.acky/cache/folds.toml`. Gutter lanes (numbers · run/breakpoints · folds · changes) laid out for #16/#25/#30; line-number colours unchanged.
- #9 Command palette (F9, 2026-12-13): ⇧⌘P / ⇧⌘A over the #8 registry with fuzzy search (`src/fuzzy.rs`), menu and shortcut per row, disabled rows with reasons, recent commands first (`settings.toml`); ⇧⌘O files (`path:line`), `:` line, ⇧⇧ Search Everywhere. Settings search split to #39; symbol modes still show a hint.
- #37 Terminal find, notifications, Unicode (2026-12-13): ⌘F in a terminal opens #29's find bar over the scrollback (Ghostty search, plain text, older/newer with wrap, highlights); OSC 9/777 desktop notifications via UserNotifications while in the background (setting, bundled app only; never a Dock bounce); draggable scroll bar; wide cells no longer take three columns, glyphs centred and shrunk to fit. bash integration split to #38.
- #10 Markdown colours with block and inline highlighting. Also covers #20, closed as a duplicate.
- #23 YAML, TOML and Env colours with distinct TOML table headings and Env references.
- #32 Project file operations (2026-12-13). [Context menus, templates, inline rename, copy, move, Trash and permanent deletion](README.md#project-file-operations). Project menu Git actions remain separate from the branch popup delivered in #14.
- #29 Find and replace (F10, 2026-12-13): find bar (⌘F, ⌥⌘F, ⌘G/⇧⌘G) with case/word/regex, highlights and scroll-bar ticks, Replace All as one undo; ⌘L go to line; Find in Files (⇧⌘F) on a background thread including unsaved buffers; Replace in Files with per-file ticks, undoable in open files, refusing files changed on disk. Also fills #24's F button.
- #36 Terminal follow-ups (2026-12-13): mouse reporting (SGR etc. via Ghostty), wheel to full-screen programs, ⌃` focus/hide, ⌘T/⌘W, new tabs in the shell's folder (OSC 7 via Ghostty shell integration, `lsof` fallback), scroll indicator, bell. Find, notifications and the Unicode check moved to #37.
- #8 Native menus and command registry (F8, 2026-12-13): macOS menu bar via `muda` built from `src/commands.rs`; one `run(cmd)` path for menu, shortcuts and the palette; availability greys items; Open Recent; edit items forwarded to the focused window. Run/Debug have no ⌃R/⌃D, which belong to the terminal.
- #12 Terminal (F4, 2026-12-13): Ghostty (`libghostty-vt`, statically linked) sessions in the bottom panel via `portable-pty`, started on demand, several tabs, ⌃`, palette colours, selection/copy/paste, `open_session` for #24 and #30. Follow-ups (mouse reporting, focus and tab shortcuts, OSC 7 folders, find) in #36.
- #33 Go package suggestions on dot, stage 1. Aliased imports and module dependencies use cached Go documentation. Semantic Go completion landed in #13. Ranking and index status shipped in #22.

## Features, in order

**Next is #41, Project View stats.** #38 is built, and waits only for a check in fish. #55–#60 were slotted in on
2026-12-15, then #61–#71, which cover everything that was visible in the app
but not built. Quick fixes come first; the earlier tickets keep their
relative order.

| Order | Issue | Deliverable | Prerequisites | Size | Complexity | Claude's time |
|---|---|---|---|---|---|---|
| 1 | [#41 Project View stats](https://github.com/ack3rs/ackyDevelop/issues/5) | Small icons on the Welcome project list: problem count from the last session, open PRs and issues (from the `gh` CLI, no stored tokens; hidden without it), basic Git stats; nothing when Git is off. | #13, #14 (done) | M | Medium | 20–30 min |
| 2 | [#38 Own shell integration](https://github.com/ack3rs/ackyDevelop/issues/4) | Our own zsh, fish and bash scripts (OSC 7 folder, OSC 133 prompt marks) replace Ghostty's GPLv3 scripts; bash gets integration. | — | M | Medium | 20–30 min |
| 3 | [#7 Releases · F7](https://github.com/ack3rs/ackyDevelop/issues/2) | Version/tag automation, CI builds for macOS and Linux (no Windows), notarised macOS app (Developer ID; Xcode 26 for the `.icon`), Ghostty bundled, Homebrew Cask (macOS) and Formula (Linux). | Apple Developer account | L | Medium | 45–60 min, plus CI runs |
| 4 | [#19 Public launch](https://github.com/ack3rs/ackyDevelop/issues/3) | GPLv3 licence, README, screenshots, `.acky/` docs, repository review; downloads available on the day. Content: [release document](release.md). | Owner go-ahead; #7, #38 | M | Low | 30–45 min, plus pictures |

Size (GitHub labels S, M, L, XL): **S** about a session, **M** a few
sessions, **L** a week or more of sessions, **XL** several weeks (worth
splitting). Complexity (labels Low/Medium/High Complexity) guides which
model to use: **Low** well-trodden code paths, **Medium** several parts
of the app or some design, **High** new subsystems, protocols or research.
Ongoing and not in the order: [#5 hand
checks](https://github.com/ack3rs/ackyDevelop/issues/1), Ackers' list of
things to try by hand after each feature.

## Estimates (2026-12-15)

All 17 issues then open were reviewed against the code. #6, #43, #46, #53,
#54–#57 and #60 have been done since.

- **Claude's time** is working time for code, tests and docs, judged from this
  repository's commits: #13, #17 and #30 (2,400–3,200 lines each) landed 14–20
  minutes after the commit before them, and #40 took about 47. It leaves out
  Ackers' checks, decisions and waiting. The sizes' "sessions" and "weeks" are
  much longer than that, so read sizes as relative.
- **Total:** about 1½–2½ hours of working time for the 4 ordered tickets.
- **Changed:** #7 goes from M to L. There's no CI yet, Linux is untested, and it
  needs two Homebrew packages, signing and notarising. #55–#59 have their first
  estimates. The rest keep their labels.
- **Least certain:** #34 (new subsystem) and #7 (outside services).
- **Start early:** the Apple Developer account for #7. No signing identity was
  found on the development Mac and the repository has no secrets set.
- **#38 doesn't remove Ghostty's scripts from the binary**, so Ghostty's licence
  and the GPLv3 text ship with every package, before and after it (done; see
  [third-party licences](third-party-licences.md)).
- **#61–#71** were estimated when they were filed, later the same day.

## Decisions (Ackers)

Made on 2026-12-14 unless dated otherwise, and recorded on each issue.

- **Licence:** GPLv3 (#19). Downloads must exist at launch, so #7 comes first.
- **Shell integration:** our own zsh, fish and bash scripts replace Ghostty's (#38).
- **Releases (#7):** Homebrew Cask and Formula; notarised macOS app; no Windows, ever.
- **No Intel Macs (2026-12-17):** macOS is Apple silicon only, from the first release, because the coming AI features won't run on Intel Macs. Linux packages come later (it builds from source today); CI and releases are macOS only until then.
- **Project View (#41):** GitHub counts from the `gh` CLI; no stored tokens.
- **MCP (#34):** stdio bridge and local HTTP; edits, saves and runs ask; off by default.
- **Code suggestions (#35, #13):** one provider at a time. Nothing is chosen until you choose it: suggestions start off, with no provider and no model, and nothing downloads by itself (2026-12-22). On this Mac embeds llama.cpp with Metal and downloads a pinned, SHA-256-checked model on request; OpenAI-compatible (with Ollama and LM Studio as presets kept on this Mac, 2026-12-23), FIM endpoints, Anthropic and Google are the others. This reverses #35's "no embedded model" (2026-12-22).
- **`make debug` (#60, 2026-12-15):** configured only in the Makefile; program output stays in the terminal; run configurations are removed; the Debug window stays a bottom tab, which #57 can float.
- **Order (2026-12-13):** the public launch (#19) is last and releases (#7) come just before it.
- **Plugin Runner (#40):** save before running on a file; plugins in settings.toml and `.acky/plugins.toml`.

## Where the open tickets stand

| Open issue | Implemented | Remaining |
|---|---|---|
| [#5 Interactive checks](https://github.com/ack3rs/ackyDevelop/issues/1) | Headless tests cover editing, save prompts and other flows. | Record the on-device results for dialogs, IME, VoiceOver, terminal, menus, find, palette, folding, language tooling and Git. The issue comments contain the individual checks. |
| [#41 Project View](https://github.com/ack3rs/ackyDevelop/issues/5) | The workspace has Git branch and status information (#14). | Show last-known code issue counts, PR and issue counts, and basic Git statistics on the project view when Git is enabled. |
| [#38 Own shell integration](https://github.com/ack3rs/ackyDevelop/issues/4) | Our own zsh, bash and fish scripts are in and loaded (2026-12-15). zsh and bash are tested. | Run the fish script in a real fish (3 and 4): `cargo test shell` tests it when `fish` is on the PATH. |
| [#7 Releases](https://github.com/ack3rs/ackyDevelop/issues/2) | `make release` bumps, tags and pushes; the Release workflow checks, signs and notarises the Mac app (Apple silicon only), publishes the release and updates the Homebrew Cask. See the [guide](README.md#releasing-a-version-2). | Unsigned releases for now; set `APPLE_SIGNING` once Apple's agreements are done. Later: Linux packages and the Formula (ready in `scripts/homebrew.sh`). Full licence texts for every crate (see [third-party licences](third-party-licences.md#everything-else)). |
| [#19 Public launch](https://github.com/ack3rs/ackyDevelop/issues/3) | The [release document](release.md) is drafted. The root README, screenshots, GPLv3 licence, contribution and security guides and issue templates are in place. | Complete the release and privacy reviews before launch, then confirm the date and visibility change. |

## Git hardening (#158, 2027-01-02)

Filed after re-testing the Git menu and syncing against corrupted repositories and a real GitHub remote. The method and results are in [#158's comment](https://github.com/ack3rs/ackyDevelop/issues/158#issuecomment-8294982794). Rerun with `cargo test git::torture -- --ignored --nocapture --test-threads=1` (`src/git/torture.rs`) and `cargo test git_menu -- --ignored` (`src/app/tests/git_menu.rs`).

All built (see Done). The table stays as the record of what each ticket was.

| Issue | Deliverable | Size | Complexity |
|---|---|---|---|
| [#159](https://github.com/ack3rs/ackyDevelop/issues/159) | A branch's options open beside the popup, on top, in every corner | S | Low |
| [#160](https://github.com/ack3rs/ackyDevelop/issues/160) | Separate read and action workers; network timeouts; Stop for a running action | L | High |
| [#163](https://github.com/ack3rs/ackyDevelop/issues/163) | Sync and Update never hide work in a stash (autostash; restore on Abort/Continue) | M | Medium |
| [#164](https://github.com/ack3rs/ackyDevelop/issues/164) | Sync stops on a force-pushed or deleted upstream and asks | M | Medium |
| [#161](https://github.com/ack3rs/ackyDevelop/issues/161) | Damaged repositories say what's wrong instead of "Not a Git repository" or a spinner | M | Medium |
| [#165](https://github.com/ack3rs/ackyDevelop/issues/165) | New repositories (no commits) and missing remotes handled | S | Low |
| [#169](https://github.com/ack3rs/ackyDevelop/issues/169) | A refused action says Git is busy | S | Low |
| [#166](https://github.com/ack3rs/ackyDevelop/issues/166) | Quit a stale rebase or merge; Commit Merge during a merge | S | Low |
| [#162](https://github.com/ack3rs/ackyDevelop/issues/162) | Notice `git init` or a removed `.git` while open | S | Low |
| [#168](https://github.com/ack3rs/ackyDevelop/issues/168) | `--end-of-options`; full refnames instead of splitting at `/` | S | Medium |
| [#167](https://github.com/ack3rs/ackyDevelop/issues/167) | Warn about commits on a detached HEAD | S | Low |
| [#171](https://github.com/ack3rs/ackyDevelop/issues/171) | Cache and virtualise the branch popup's rows | S | Medium |
| [#170](https://github.com/ack3rs/ackyDevelop/issues/170) | Short, accurate messages from git's output | S | Low |
| [#173](https://github.com/ack3rs/ackyDevelop/issues/173) | Follow-ups: broken submodules, HTTPS connect timeout, delete a branch deleted on the remote | M | Medium |

## #25 Settings › Appearance redesign

Implemented on 2026-12-19. The theme card has a palette preview, rename and file warning states; grouped swatches have hex editing and per-colour defaults. Reset offers Undo, and Fonts and Spacing have live samples. Settings search and the command palette use the same row definitions.

![Settings › Appearance, redesigned](screenshots/settings-appearance.png)

## Visible but not built

Everything found in the app on 2026-12-15 (#61–#71) has been built or fixed. List
anything new here, with a ticket.

## F4 Ghostty terminal

The bottom panel runs Ghostty terminal sessions (#12). Makefile targets
open named tabs (#24). Mouse reporting, focus and tab shortcuts landed in
#36. Scrollback search, notifications and Unicode fixes landed in #37.
Our own zsh, bash and fish integration is #38. The [user guide](README.md)
describes terminal controls, and #5 tracks the outstanding manual checks.

## #24 Top-right bar actions

All shipped. #60 then moved Run, Debug and Build to the Makefile's targets.

| Action | Behaviour | Stage | Dependency |
|---|---|---|---|
| A | Open the root Makefile; if missing, ask whether to create it. | 1 | File open/save |
| B | Dropdown of Makefile targets (parsed, not run); each run opens a **new** named terminal tab with the output. | 1 | #12, #8 |
| G | Open Settings. | 1 | Existing |
| E | Disabled placeholder. | 1 | — |
| J | Removed. | 1 | — |
| F | Find/replace in file or project. | 2 | #29 |
| C | Run the Makefile's debug target. | 2 | #30, #60 |
| D | Open the debugger window. | 2 | #30 |
| H | Problem count for the file, coloured by severity; click for details. | 2 | #13 (can start with syntax errors) |

## Outstanding decisions

- **#19** — launch date.
- **F1** — are pink strings (`#FF66F0`) and bright green comments (`#A9DC76`) intentional?
