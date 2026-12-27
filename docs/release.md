# Release document (draft)

Source material for the public launch: the website's top-line features with
a hero picture each, and the full feature list. Drafted 2026-12-15 from all
60 issues, then checked against the code and the docs. Last updated
2026-12-15, with 48 issues closed and 12 open.

**Assumes every open ticket is finished for release.** Anything that isn't
in the app today carries its ticket number, like this: 🔜 #7. If a ticket
slips, remove its lines. The wording is a first draft.

## In one line

> ackyDevelop is a native code editor for Go, HTML and HTMX, written in
> Rust, with Git, a terminal and a debugger built in.

macOS and Linux · licensed under [GPLv3](../LICENSE) · Homebrew and public downloads planned for [#2](https://github.com/ack3rs/ackyDevelop/issues/2)

## Top-line features for the website

In suggested page order. Each has one hero picture.

| # | Feature | Can be photographed |
|---|---|---|
| 0 | Main picture: the whole workspace | Now |
| 1 | Go, HTML and HTMX, understood together | Now |
| 2 | Your Makefile runs the show | Now |
| 3 | All of Git, in the editor | Now |
| 4 | A real terminal, powered by Ghostty | Now |
| 5 | Open to your AI tools, on your terms | Now |
| 6 | Code suggestions from the model you choose | Now |
| 7 | YAML errors in plain English | Now |
| 8 | Any command can be a plugin | Now |

### 0. Main picture

**Picture:** a Go and HTMX project open with the Project panel, two or three
tabs, Git change markers in the gutter, and a terminal tab running below.

### 1. Go, HTML and HTMX, understood together

> Type `hx-get="` and pick from the routes in your Go code. ⌘-click a route,
> a CSS class or a template name to jump to where it's defined.

- Routes from `net/http` (including Go 1.22 patterns), chi, echo and gin
- CSS classes with the file each comes from; Go template names
- Go completions, errors and definitions from gopls

**Picture:** a `.gohtml` file with the `hx-get="` list open, showing several
routes, and the Go file that registers them in the next tab.

### 2. Your Makefile runs the show

> Every target is one click away. `make debug` starts your program in the
> terminal and opens the debugger beside it. There's nothing else to configure.

- The `make ▾` menu runs each target in its own named terminal tab
- `make debug`: breakpoints, call stack, variables and watches
- Offers to add the `debug` target if you don't have one
- Mark a target to fill in its arguments before it runs

**Picture:** stopped at a breakpoint with the line highlighted, the Debug
window showing variables and a watch, and the `make debug` terminal tab. A
second, smaller picture could show the `make ▾` menu open.

### 3. All of Git, in the editor

> Commit, branch, compare, resolve conflicts and manage worktrees without
> leaving your code.

- Commit graph with filters by branch, author, path and text
- Three-pane conflict resolver: theirs, result, yours
- Side-by-side diffs, blame, and change markers with one-click rollback
- Roll back a file or folder, or see its history, from the Project panel

**Picture:** the three-pane conflict resolver part-way through a merge. The
alternative is the commit graph with several branches.

### 4. A real terminal, powered by Ghostty

> Ghostty's terminal engine, built in. Full-screen programs, mouse support
> and searchable scrollback, in your theme's colours.

- As many tabs as you like, each opening in the folder you're working in
- Desktop notification when a long job finishes (macOS)
- Float a tab into its own window

**Picture:** `htop` or `vim` in one tab with a test run's coloured output in
a floating window.

### 5. Open to your AI tools, on your terms

> A built-in MCP server lets your AI assistant work in the editor. It's off
> until you turn it on, and it asks before it edits, saves or runs anything.

- Connects by a local command or local HTTP with a token
- Reading needs no prompt; edits, saves and runs ask first

**Picture:** an assistant in the terminal tab asking for an edit, with the
editor's approval card in front.

### 6. Code suggestions from the model you choose

> Use a model on your own computer or any OpenAI-compatible service.
> Suggestions are off until you turn them on.

- Suggestions appear dimmed at the cursor: Tab accepts, Esc dismisses
- `.env` files and known key and credential files are never sent
- You set how much code is sent, and see the tokens used

**Picture:** a Go function with a dimmed suggestion at the cursor. Use a local
model for the shot, and keep the API key field out of it.

**Wording limit:** don't write "your secrets are never sent". The app blocks
known files and lines that look like secrets, but can't recognise every one.

### 7. YAML errors in plain English

> See what's wrong, why, and the fix, before your deploy fails.

- Checks every YAML file in the project, not only the open ones
- Understands Helm charts and other Go-templated YAML
- Shows each fix before it's applied, and one undo reverses it

**Picture:** a Helm or GitHub Actions file with an underlined line, its
explanation, and the **Fix…** preview showing before and after.

### 8. Any command can be a plugin

> If it runs in a shell, it can be a plugin. Run it on a file, a selection
> or every save.

- gofmt, goimports and prettier are ready as examples
- Share plugins with your team; a project's plugins stay off until you approve them
- Pick an icon and pin it beside the editor

**Picture:** Settings › Plugins with a gofmt plugin, and pinned icons in the
right-hand strip.

### Taking the pictures

- Use one sample Go and HTMX project throughout, with invented names and data.
- Capture only the app window. Check for real paths, email addresses, branch
  names and keys, and use a clean recent-projects list.
- Write alt text for each. The README can reuse pictures 0, 1 and 3.

## Full feature list

### Editor

- Multiple cursors (⌥-click), word and line selection, undo by word
- Comment, duplicate, indent and outdent lines
- Automatic indentation; tab width and spaces or tabs, also set per file
- Code folding with keyboard shortcuts; folds are remembered
- Optional line wrapping and nesting guides
- Outlines other matches of the selected text
- Bookmarks, TODOs and links written as comments, collected in one panel
- Clickable file links in comments
- Warns before overwriting a file that changed on disk; reloads unedited files
- Save All, and a prompt for unsaved changes before closing or quitting
- Accents, emoji, Japanese and Chinese input, in the editor and the terminal; screen-reader support

### Languages

| Language | Colours | Folding | Also |
|---|---|---|---|
| Go | Yes | Yes | Completions, errors, go to definition, debugging |
| Go templates | Yes | Yes | Template names, routes, classes, HTMX |
| HTML | Yes | Yes | CSS classes, routes, HTMX attributes and values |
| CSS | Yes | Yes | Classes offered in HTML |
| JavaScript | Yes | Yes | |
| YAML | Yes | Yes | Explained errors and fixes |
| TOML | Yes | Yes | |
| Markdown | Yes | Yes | |
| `.env` | Yes | | |
| Makefile | Yes | | Run targets from a menu |

### Go, HTML and HTMX

- Go completions ranked by scope and recent use, adding imports for you
- Package suggestions still work without gopls
- Go to Definition by ⌘-click or F12, for Go, routes, CSS classes and templates
- Project-wide errors and warnings, underlined in the editor and counted in the title bar
- CSS classes are also found in SCSS, Less and `<style>` blocks
- An index of functions, types, classes, routes and templates that includes unsaved edits

### Code suggestions

- Any OpenAI-compatible endpoint, including local models
- Automatic after a pause you choose, or only when you press a shortcut
- Model list loaded from the endpoint; token counter
- API keys are kept only in your own settings file, never in a project

### YAML

- Lists up to 20 problems per file, each with an explanation
- Previewed fixes (⌥↩) for tabs, missing colons, quotes and brackets
- Warns about repeated keys
- Checks each `if`/`else` branch of a Helm template separately

### Run and debug

- Make targets from the title bar, each in a named terminal tab
- Creates a starter Makefile if there isn't one
- Edit a target's command before it runs
- Run, debug and build buttons driven by the Makefile's own targets
- Debugger for Go programs and tests: breakpoints, pause, step over, into and
  out, call stack and expandable variables
- `make debug` with output in the terminal
- Watches
- Breakpoints that move with your edits

### Git

- Change markers in the gutter; click to see the old text or roll it back
- Commit ticked files, amend, reuse recent messages, commit and push
- Push with a list of what will go; force push only with lease
- Clone a repository, or start an empty or Go project, from the welcome screen
- Stash your changes, and apply, pop or drop stashes
- Update Project: stashes your changes, pulls (merge or rebase) and restores them
- Branch popup: search, favourites, ahead and behind counts; create, rename,
  delete, merge, rebase and compare
- Check out a tag or any revision
- Side-by-side diffs in a tab, with syntax colours and next/previous change
- Roll back a change from the diff
- Blame beside each line
- Commit graph with filters and commit details
- Three-pane conflict resolver for merges and rebases, with continue and abort
- Worktrees: add, open in a new window, remove safely

### Terminal

- Ghostty's engine, running your own shell
- Tabs, with new ones opening in the current folder
- Mouse support for `vim`, `htop`, `tmux` and others
- Find in the whole scrollback
- Desktop notifications and bell marks on background tabs (notifications: macOS)
- Wide characters and emoji line up
- Restart button and exit code when a shell ends
- Our own zsh, fish and bash integration 🔜 #38

### Find and navigate

- An outline of the file you're in (⌘7), and a list of the session's messages
- Go to a symbol in the file (`@`) or the project (`#`) from the palette
- Recent files (⌘E, then Enter for the previous one)
- Command palette (⇧⌘P) for every command, and Search Everywhere (⇧⇧) for
  commands, files and settings
- Go to File, including `name:line`, and Go to Line
- Find and replace with match case, whole words and regular expressions
- Find and replace across the project, including unsaved files, choosing which files change

### Projects and files

- Welcome screen with recent projects, searchable and grouped by folder
- Problem, pull request, issue and Git counts for each project 🔜 #41
- Projects reopen where you left them: tabs, positions and panels
- Create files from templates, rename, copy, move and delete (Trash or permanent)
- Coloured file icons
- Shared project settings in `.acky/`; personal state in there is ignored by Git

### Plugins

- Shell commands on the file or the selection, from a menu, the palette or a shortcut
- Run on save, with file patterns
- One undo reverses a run; a failed command changes nothing
- Personal plugins and project plugins, with approval for project ones
- Custom icons and pinned shortcuts

### AI tools (MCP)

- Built-in MCP server over a local command or local HTTP
- Off by default; edits, saves and runs ask first

### Appearance and windows

- Themes: duplicate the default and change colours, fonts and spacing, with live reload
- Separate fonts for the interface, editor and terminal
- One tab strip for terminals, search, errors, Git and debugging
- Float any of those tabs in its own window
- Settings with search
- Native macOS menu bar

### Platforms and installing

- macOS on Apple silicon (not Intel Macs); signed and notarised by Apple 🔜 #7 (not notarised
  for now)
- Homebrew Cask: `brew trust ack3rs/tap`, then `brew install --cask ack3rs/tap/ackydevelop`
- Linux packages on x86_64 and arm64, later
- No Windows version
- Uses tools you install yourself: git; gopls (Go errors and definitions);
  Delve (debugging); make; `gh` for pull request and issue counts 🔜 #41

## Gaps

Nothing visible in the app is unbuilt. The plan keeps the list under
[Visible but not built](plan.md#visible-but-not-built).

## Check before publishing

- **Linux:** no recorded test on Linux. The menu bar and desktop notifications
  are macOS only, so Linux users need another way to find the menus' commands
  (the palette lists them all).
- **Hand tests (#5):** dialogs, Japanese input, VoiceOver and others still need
  a person at the Mac. Don't advertise accessibility until VoiceOver is checked.
- **Only one built-in theme.** Say "make your own themes", not "choose from themes".
- **Speed:** nothing has been measured, so no "fast" claims yet.

## Open tickets behind this document

- **Features:** #38, #41
- **Release and launch:** #7, #19
- **Quality, nothing to advertise:** #5
