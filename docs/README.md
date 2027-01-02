# ackyDevelop

A small Rust code editor with a layout borrowed from Xcode and IntelliJ IDEA.
Successor to ackyEdit (Go, command line).

## Run

    cargo run --release

See the [project README](../README.md#quick-start) for toolchain and platform dependencies.

## Starting a project

On the welcome screen:

- **Open** (⌘O) opens a folder you have.
- **Clone Repository** asks for an address and a folder, shows Git's progress, and
  opens the project when it's done. The name is the repository's unless you type
  another. Git signs in as it does in a terminal, with your SSH keys or credential
  helper; ackyDevelop never asks for a password, and refuses an address with one in
  it, because Git would save it in the project.
- **New Project** makes an empty folder, or a **Go module** with `go.mod`, `main.go`,
  a Makefile and `.gitignore`. Either can be a Git repository.

The project's folder must be new, so nothing is ever overwritten. If it fails or you
press **Cancel**, nothing is left behind.

## Layout

Opens on a welcome screen of recent projects, grouped by folder. Pick one,
press ⌘O, or drop a folder on the window. `cargo run -- <folder>` opens a
folder directly.

Each project on the welcome screen has small badges on the right (#5):
errors (red) and warnings (orange) from when it was last open, files not
committed, commits ahead (↑) and behind (↓) its upstream as of the last
fetch, and open pull requests and issues on GitHub. Hover a badge for what
it means; a count of zero isn't shown. The Git figures are worked out in
the background, one project at a time. The GitHub counts come from the
[GitHub CLI](https://cli.github.com) (`gh`), at most every 15 minutes per
project, and are kept in the settings folder; ackyDevelop keeps no token.
When `gh` is missing or signed out, a line under the header says what to do.

The workspace has a title bar, icon strips down both sides and flush panels
whose outer corners are rounded. Every side panel (Project, Commit,
Structure, Bookmarks) shares the editor's background in every theme.
The bottom panel has one row of tabs (#49): a tab for every terminal,
then Find in Files, Errors, Git (log and worktrees) and Debug in the
order you opened them, then **+** for a new terminal. Opening a tool that
already has a tab selects it. Each tab's × closes it: on a terminal it
ends the shell; on a tool it closes the tab, which keeps its state
(search results, Git filters) for when it's opened again. Closing the
last tab hides the panel; the icons at the bottom of the left strip show
or hide it without closing tabs. Open tabs are remembered with the
project.

Open files show as **tabs** above the editor, or as a **list**: Settings ›
Editor › **Open files**. In List mode there are no tabs; the open files are
listed at the top of the Project panel, under **Open Files**, each with its
folder dimmed after the name. Names take the same Git colours as the
Project view, and a dot marks unsaved changes. Click a file to show it; its
× (on hover) or a middle click closes it, and the × in the **Open Files**
header closes them all, asking about each unsaved one (Cancel stops there).
Right-click a file for **Close**, **Close Others**, **Close All**, **Close
Saved** and **Reveal in Project**, then the same menu as in the Project
view: Reveal in Finder, Copy Path, Rename…, Git and the rest. A tab's
right-click has the same close items, Reveal in Project and Copy Path.

A clicked file keeps the keyboard in the list: **↑/↓** move through it,
**Enter** shows that file and goes to it, **Delete** or **⌘W** closes it, and
typing goes on into the file. Drag a file up or down to reorder the list;
the order is kept with the project, as tabs' is. When the list is out of
sight (another tool in the side panel, or no panel), the status bar counts
the unsaved files; click it to see them. **Show the open files list** turns
the list off as well, for no tabs and no list at all: switch files with
Recent Files (⌘E) or Go to File (⇧⌘O).

**← and →** beside the branch go back and forward through the files you've
had showing, like a browser, each to the line you left it on (⌥⌘← and
⌥⌘→, or Go › Back and Forward). Hover one to see which file it goes to.
Going back then opening another file drops the way forward, and files
closed since are skipped.

**Structure** (⌘7) outlines the file you're in: Go declarations and routes,
Markdown headings, YAML and TOML keys, CSS rules, Makefile targets, and the
templates and classes in a page. Click an entry to go to it. The one the caret is
in is highlighted, and the list follows you as you type and move. JavaScript,
Env and plain text files have no outline.
The two icons under the title collapse and expand just the functions (Go
and JavaScript): every function and method body folds or unfolds, and
imports, types, blocks and closures stay as they are, as do your own folds.

### Floating tabs

Right-click a tab in the bottom panel and choose **Float** to move it to a
window of its own, which you can put on another screen. Any number of tabs can
float: terminals, Find in Files, Errors, Git and Debug. Nothing is restarted
or lost.

- **Reattach** in the window's title bar, ⌘W or the red button puts the tab
  back where it was. None of them ends a terminal's program.
- Opening a tool that's floating (⇧⌘F, ⌘5, its icon in the left strip) brings
  its window forward. ⌃` does the same when every terminal is floating, and
  from a floating terminal it goes back to the editor.
- ⌘F in a floating terminal searches that terminal. ⌘C and ⌘V work in the
  window you're in.
- Opening a search result, an error or a diff shows it in the main window.
- Windows close with their project, and their tabs are back in the panel when
  you open it again.

### The title bar and shortcuts

The title bar's right side (#24), left to right: the hammer (open or create
the root Makefile) · **make ▾** (run a target in a new terminal tab) ·
▶ Run and 🐞 Debug (C), which run the Makefile's `run` and debug targets ·
■ Stop while either runs · the beetle (D: show or hide the Debug window, ⌘5) · ⋮
(the Plugin Runner, #40) · the error count from gopls and the YAML checker (H) · 🔍
find and replace (F) · ⚙ Settings (G).

Click a file in the Project panel to open it in a tab. A line runs down from
each open folder's arrow to the last thing in it. Files and tabs show
coloured file-type icons. The macOS menu bar (File, Edit, View, Go, Run,
Window, Help) lists every command with its shortcut; items that can't run
yet are greyed out. ⌘S save, ⇧⌘S save as, ⌥⌘S save all, ⌘W close tab,
⇧⌘W close window, ⌘N new buffer, ⌘1 the Project panel, ⌘2 Bookmarks,
⌃` Terminal, ⌘= / ⌘- zoom the editor text, ⇧⌘] / ⇧⌘[ next and previous
tab, ⇧⌘P the command palette, ⇧⌘O go to file. File › Open Recent lists recent projects. The editor colours Go, Go templates,
HTML, CSS, JavaScript, Markdown, YAML, TOML, Env files and Makefiles. `cargo run -- path/to/file.go` opens the
file's folder with the file in a tab.

**Several windows.** Each project has a window of its own, all in one app
with one Dock icon. Open Recent or Open… from a project's window opens the
project in a new window; from the Welcome screen it opens in that window. A
project that's already open isn't opened twice: its window comes to the
front. File › New Window (⇧⌘N) opens a Welcome window. The Window menu lists
every window, and ⌘\` moves to the next one. File › Close Window (⇧⌘W) or the
red button closes one window, asking first about its unsaved changes;
closing the last one leaves the app running with its menu bar, so New
Window, Open… and Open Recent bring a window back (on macOS; with no menu
bar elsewhere, closing the last window quits). So does clicking the Dock
icon, which opens a Welcome window. The Dock icon's menu has **Open…** at
the top, then **Recent Projects**. Quit (⌘Q) closes every
window: each with unsaved changes asks in turn, and Cancel in any of them
stops the quit. Close Project (File menu) turns a window back into the
Welcome screen.

A project reopens where you left it: the same tabs in the same order,
each at its caret and scroll position, the same active tab, and the same
side and bottom panels. Files deleted since are skipped. This is kept per
project in `.acky/cache/session.toml`, which git ignores.

Settings (⌘,) use a macOS System Settings layout and save to
`~/Library/Application Support/ackyDevelop/settings.toml` as you change
them. **Appearance** chooses a theme: duplicate one to make your own,
with its colours, interface, editor and terminal fonts, and spacing (see
[themes](themes.md)). Font sizes and the editor's **Line height** (a scale, default 1.10,
0.05 per click) use − / + steppers. The caret and current-line look is
signed off: see the [visual design](2026-12-12-look-and-feel.md). Every page's layout, and the sizes and shades
the app is built from, are in [design.md](design.md).

## Breadcrumbs

A strip under the title bar shows where the open file is: the project,
each folder, then the file. Click a part to list that folder (folders
first, the file you're in highlighted, ignored files dimmed). Point at or
click a folder in the list to open it beside; click a file to open it.
↑ ↓ move, → or Enter opens, ← goes back, Esc closes. In a narrow window
the middle folders fold into `…`, which lists them. A file from outside
the project shows from `~`. Right-click a part for **Reveal in Project**,
**Copy Path** and **Reveal in Finder**.

![The breadcrumbs with the templates folder listed](screenshots/breadcrumbs.png)

Switch it off with **Settings › Editor › Show breadcrumbs** or
**View › Breadcrumbs**.

## Project file operations

Right-click a file or folder in **Project**. Choose **Open**, **Reveal in
Finder**, **Copy Path** or **Copy Relative Path**. Relative paths start
at the project root.

- **New** appears on folders, including the project root. Pick Go File,
  Go Test File, Go Template, HTML, CSS, JavaScript, Markdown, YAML
  (`.yml`, or `.yaml` if you type it), Makefile, .env, Plain File or New
  Folder. Type a name over the selected suggestion
  and press Enter. New files open in a tab. For example, creating a Go file
  called `invoice` inside `internal/orders` gives you `invoice.go` with
  `package orders`.
- **Rename** edits the name in the tree. Press Enter to apply or Esc to
  cancel. F2 and Shift+F6 also work while the row has focus. Renaming or
  moving a folder updates all its open tabs, including unsaved changes.
- **Cut** and **Copy** use a clipboard inside the current project. Paste
  into a folder or beside a file. Copying `main.go` in place creates
  `main copy.go`, then `main copy 2.go`. If the name exists in a different
  destination, review the proposed name and press Enter or Esc. Copy uses
  the saved version on disk.
- **Move to Trash** (⌘⌫ on a focused row) sends the item to the system
  Trash. **Delete Permanently** asks for confirmation and bypasses Trash.
  Open tabs keep their text. ⌘S recreates the file and missing parent
  folders.

The project root stays in place.

In a repository, the menu's **Git** submenu has:

- **Compare with HEAD** opens a file's side-by-side comparison.
- **Rollback Changes…** puts a file or folder back as it was at the last
  commit, staged changes included. It asks first, listing by name the files
  that lose changes and the deleted ones that come back. A file that's open
  goes back as one edit, unsaved changes and all, so ⌘Z in its tab undoes it;
  for the others it can't be undone. Files that aren't in the last commit are
  never deleted: one you'd added to Git stays, unversioned. For a deleted
  file, use its folder. If it's greyed out, hover over it to see why (the file
  isn't in Git, nothing has changed, or a merge is in progress).
- **Show History** opens the Git tool's log for that file or folder.

## Syntax colouring

Highlighting is incremental: the editor reuses the syntax tree as you edit
and colours the visible rows, including CSS and JavaScript inside HTML.
This works with wrapping on or off. Files over 2 MiB are left uncoloured.

Go templates (`.gohtml`, `.tmpl`, `.gotmpl`; status bar "Go Template")
are coloured as HTML with the `{{ … }}` actions on top: delimiters,
keywords, built-in functions, `.Fields` and `$vars`, strings and comments.

Markdown (`.md`, `.markdown`, including uppercase extensions) shows headings,
emphasis, links, list and quote markers, inline code and fenced blocks in
the active palette. All source delimiters stay visible. Fenced code uses
one colour and preserves literal Markdown characters.

Configuration files use the active palette. With the default colours,
TOML keys are cyan, YAML keys red, strings pink, comments grey and
separators dimmed.

| Status bar | Files | Additional highlighting |
|---|---|---|
| YAML | `.yaml`, `.yml` | Keys red, plain values in the text colour, quoted text pink, numbers yellow (the **Numbers** colour), booleans and `apiVersion`/`kind` values purple; Helm's `{{ … }}` with braces and fields in the text colour, functions lilac and `|` red, and the rest of the file keeps its colours around them |
| TOML | `.toml`, `Cargo.lock` | Purple `[table]` and `[[array]]` headers, numbers, booleans and dates |
| Env | `.env`, `.env.*`, `*.env` | Optional `export`, quoted values, comments and `${VAR}` references |
| Makefile | `Makefile`, `makefile`, `GNUmakefile`, `*.mk` | See below |

Env highlighting reads one line at a time. A quoted `#` stays part of the
value. Single quotes keep references literal. The editor never expands
variables or runs the file.

In Makefiles, targets are cyan and what they depend on is orange. Variables
and references such as `$(NAME)`, `$@` and `$$HOME` are purple, values pink,
and directives (`include`, `ifeq`, `export`…) and special targets such as
`.PHONY` red. Recipe commands stay plain, with their strings, references and
comments coloured.

## Completions and highlights

In a Go file, type
`fmt.Pr` and choose `Println`, then press Enter. If the
caret is just before `(message)`, the result is `fmt.Println(message)`.
Press ⌘Z once to restore `fmt.Pr` and the original caret position.

- Type two characters of a word for suggestions, or press **Ctrl+Space**
  to open the list immediately. Use a single caret with no selection.
- Use ↑ and ↓ to choose an item. Press Enter or Tab, or click the item,
  to accept. Esc closes the list without changing the text.
- Select a short piece of text on one line to outline other visible
  matches. Red wavy lines mark syntax errors found by the parser.

In a Go file that imports `strings`, type `strings.` to browse the package's
exported functions, types, constants and variables. Type `Rep` to filter
for prefix matches such as `Repeat` and fuzzy matches such as `NewReplacer`. Each row shows a kind
icon and signature. Hover for the full signature in a narrow window.
An alias such as `str "strings"` works the same way with `str.`.

In Go files, suggestions combine functions, types, variables and constants from the current
package with gopls results for variables, methods, fields, packages and
keywords. Try `RH` for a project function named `ReadHeader`. Exact prefixes
rank first, then matches at word starts, then other letters in order.
Within each group the editor favours local scope and recently accepted
names in the current tab. Matched letters are highlighted. A completion
that adds an import can be undone together with the inserted name.

Without gopls, same-package declarations remain available. For imported
packages the editor uses `go doc` and caches results in
`.acky/cache/godoc.toml`.

Click **Index** in the bottom status bar for counts of Go functions
(including methods), Go types, CSS class definitions, routes and templates.
The spinner indicates a scan in progress. Open tabs contribute unsaved declarations, and the
workspace checks for external changes every two seconds.

## Inline code suggestions

Turn on Settings › Code Suggestions for dim previews after a pause in
typing, or on an optional shortcut. A preview can finish the line or go
on for a few lines, pushing the code below down while it shows. Tab
accepts all of it as one undo step, and Esc dismisses.
Suggestions start with nothing chosen and nothing downloaded. Choose the
**Profile** they use: one of your [AI profiles](#ai-profiles), set up
once in Settings › AI Profiles. A small model on this Mac suits them best
([how the models compare](suggestion-benchmark.md)).

**Secrets never go to a cloud provider.** Env files, keys, credentials,
kubeconfig and Terraform state are never sent at all; Settings › About lists
them, and you can add your own (`*.secret, private/*`). In anything else, a
line that looks like it holds a secret (`apiKey = "sk-…"`, `password: …`) is
replaced with a marker before the code goes, and put back in the answer, so a
suggestion or a rewrite never loses it. Activity says when lines were hidden.
Nothing is hidden from a model on this Mac, as nothing leaves it.

## AI profiles

A profile is one model and how to reach it. Set them up once in
**Settings › AI Profiles**; they're shared by every project and kept only
in your own settings.toml, keys included. Code Suggestions uses one, and
each AI prompt chooses its own, so a small model on this Mac can comment a
function while a bigger cloud model looks for bugs ([the details](suggestions.md)).

The list groups profiles by where your code goes: **Local · stays on this
Mac** and **Cloud · sends your code**. **New Profile**, **Duplicate** and
**Delete** manage them (a profile in use can't be deleted: hover to see
what uses it). Each profile **runs on** one of:

- **On this Mac**: a coding model ackyDevelop runs itself on the GPU,
  downloaded once and checked against its SHA-256. Each model is marked
  for what it can do: **SUGGESTIONS ONLY** (the fast models that complete
  code) or **AI PROMPTS TOO** (the Instruct models, Quick and Better, which
  follow instructions). A profile on a completion-only model says
  **Suggestions only** in the list.
- **Apple Intelligence**: Apple's on-device model, through the `fm` tool
  macOS ships.
- **OpenAI-compatible**: any endpoint, with **Ollama** and **LM Studio**
  a click away and kept on this Mac, or a cloud one such as Grok or OpenAI.
- **FIM endpoint**, **Anthropic** or **Google**, with your own key.

A profile in the cloud sends nothing until you agree to send your code to
its host. Then a banner says where code goes (**Code you edit is sent to
api.x.ai**); close it with its × and it stays closed for that host.

**Test**, at the top of a profile, sends it a one-line request (never your
code) and says how long the answer took, or the provider's own reason it
failed, such as "HTTP 400: Incorrect API key provided". Every error from a
provider now carries that reason, not only its HTTP status.

Activity logs what happens to your profiles: one added, copied or deleted,
what it runs on, its model on this Mac, leave given to send code to a
cloud host, each model download as it starts and ends, and a model
removed.

![Settings › AI Profiles: two profiles on this Mac, Ollama, Grok and Claude, and the models on this Mac marked Suggestions only or AI prompts too](screenshots/settings-ai-profiles.png)

## MCP server

ackyDevelop can be an MCP server, so a client such as Claude Code can work in the
editor you have open. It's off until you turn it on in **Settings › MCP Server**,
or by clicking **MCP off** in the status bar. That page shows how to connect:

- **With a command**, for clients that start one: `ackydevelop --mcp`. It finds the
  open window whose project the client is working in. Nothing else to set up.
- **With a URL**, on this computer only: `http://127.0.0.1:47600/mcp?project=<name>`,
  sending the token as `Authorization: Bearer <token>`. `<name>` is the project's
  folder name as ackyDevelop shows it, never its path; Settings shows the URL for the
  project you're in. Add one entry to your client for each project.

There is one server for the whole app. It runs whenever it's turned on, even with no
windows open, and sends each call to the window with that project open. A call for a
project that isn't open, or with no project named, is refused; ackyDevelop never
opens a project for a client.

A client can read without asking: files as they are in the editor, with your unsaved
edits; your tabs, cursor and selection; search, errors and symbols. It can also show
you a file.

It has to ask before it **edits**, **saves** or **runs** anything. A card shows exactly
what it wants to do, with **Deny**, **Always for this session** and **Allow**. "Always"
covers that one kind (edits, saves or commands) from any client, until you close the
project or turn the server off. Edits go in the file's tab as one undo step, unsaved.
Commands run in a terminal tab you can watch.

**Secrets.** A client's model sees what the client reads. `.env` files, private keys,
credential files and `.git` are never given out, and lines that look like they set a
key or password are replaced with a note, also in search results and command output.
That can't catch every secret. A command you allow can read anything you can.

The token is kept only in your own `settings.toml`, never in `.acky/`.

## Go, HTML and HTMX

### The right-click menu

Right-click anywhere in the editor: on the code, past the end of a line, or
on the line numbers. Outside a selection, the caret moves to where you
clicked first. The menu has:

- **Add Bookmark** and **Add TODO**: a `BOOKMARK:` or `TODO:` comment on a
  new line above, in the file's own comment style, with the caret ready for
  its name. It shows in **Bookmarks**.
- **Cut**, **Copy** (greyed out with nothing selected) and **Paste**.
- **Go To ›**: **Definition** and **Usages** for the name clicked, then the
  file's functions and types, as in **Structure**. Choose one to go there.
- **AI ›**: your AI prompts (below).
- **Select Function**, and **Add to Watches** while debugging.

![The right-click menu with Go To open](screenshots/code-menu.png)

**Go (gopls).** When you open a Go file, ackyDevelop starts
[gopls](https://pkg.go.dev/golang.org/x/tools/gopls) for the project
(Settings › Go, HTML & HTMX › **Use gopls**, on by default; set **gopls path** if
it isn't on your PATH or in `~/go/bin`). It gives:

- Completions as above.
- **Go to Definition**: right-click a name and choose **Go To ›
  Definition**,
  **⌘-click** it, or press **⌘I** (Go menu, palette). It opens the file at
  the definition.
- **Usages** (Go): right-click a name and open **Go To › Usages** to see every
  place in the project that uses it, as `file:line` and the code there.
  Choose one to go to it. On the definition itself, **Definition** is greyed
  out.
- **Select Function**: right-click inside a function (Go, JavaScript,
  Python, shell) to select the whole function and copy it to the clipboard.
- **AI prompts**: right-click › **AI** lists your prompts, set up in
  Settings › **AI Prompts**, each with the profile it runs on beside it
  (**profile: Grok**). A prompt is greyed out, with the reason on hover,
  until it has a profile that can follow prompts. Each prompt has
  a title, a description shown on hover, and the prompt itself, and says:
  - which **profile** answers it: one of your [AI profiles](#ai-profiles).
    Its list offers only profiles that follow prompts; those that only
    complete code aren't shown. A cloud profile says where the prompt's
    code goes (**Code this prompt sends goes to api.x.ai**);
  - what it **works on**: the function you clicked in, the selection, or
    the whole file;
  - what else is **sent**: lines before and after it, the file's imports
    (Go, JavaScript, Python), or the whole file (up to 200 KB);
  - what happens to **the answer**: shown in the **AI Answers** tab of the
    bottom panel (with Copy, Insert below and Ask again), put in place of
    the code it was sent, inserted on the lines below it, or copied to the
    clipboard. Replace and Insert are one undo (⌘Z) each, and are refused
    if the code changed while the answer was written. Activity says what
    each one did, in lines: **Rewrite: +5 lines -2 lines**.

  Drag prompts to reorder the menu; **New Prompt**, **Duplicate** and
  **Delete** manage them, and the page shows what would be sent for the
  file in front of you. Prompts live only in your own settings.toml, as
  `[[ai.prompts]]`. Everything sent has the same checks as suggestions:
  never `.env` or key files, and lines that hold a key or password are
  hidden from a cloud provider and put back in the answer. The page's note
  saying so has an ×: close it and it stays closed.

  **AI Comments** is the built-in prompt: it adds a comment above the
  function's signature and short comments in its body, and nothing else.
  Its answer is used only if every line of your code comes back, in order,
  and every new line is a comment. Small models often re-indent, leave
  trailing spaces, add blank lines or put a comment at the end of a line;
  none of that stops it. Your own lines are what's written back, each new
  comment indented like the code below it, an end-of-line comment moved
  above its line, and added blank lines dropped. An answer that rewrites
  code is refused with the line it changed ("Not applied: the model rewrote
  a line of code (return b + a) instead of only adding comments. Your code
  is as it was"). Activity says what it added: **AI Comments: +3 lines**.
  You can change the prompt; **Restore Original** puts it back.

  ![Right-click › AI: AI Comments and Tidy Selection on Ollama, Explain and Find Bugs on Grok](screenshots/ai-menu.png)

  ![Settings › AI Prompts with Explain chosen, on Grok](screenshots/settings-ai-prompts.png)

  ![A prompt's Profile list: only profiles that follow prompts, on this Mac and in the cloud](screenshots/settings-ai-prompt-profile.png)
- **Errors**: errors and warnings for the whole project in the Errors
  tab (grouped by file, errors first; click one to go there), wavy
  underlines in the editor (red errors, orange warnings; hover for the
  message), and a count in the title bar (red ⊗ for errors, orange ⚠ for
  warnings, a green tick when clean). Click the count to open Errors.

If gopls isn't installed, Errors says how to install it:
`go install golang.org/x/tools/gopls@latest`.

**YAML errors, explained** (#48, #52). A YAML tab is checked as a whole file
a moment after you stop typing (and when you first open it), with no
gopls needed. A problem is underlined; hover for what's wrong and how to
fix it ("There's a second ':' on this line… Put the value in quotes"),
and it appears in the Errors tab with its position (click to go there)
and in the title bar's count. It recognises tabs for indentation, a
missing `:`, over-indented lines, unclosed quotes and brackets, list
items at the wrong level, characters that need quoting and undefined
aliases; anything else shows the parser's own message. Every problem in
a file is listed, up to 20. One that might only be a consequence of
another shows up once that's fixed.

*Fixes.* Where there's a sure way to fix a problem (tabs, a missing `:`,
an unclosed quote or bracket, a value that needs quotes), **Fix…** beside
it in the Errors tab, or ⌥↩ (Edit › Fix Problem…) with the caret on or
above it, shows the lines before and after. **Apply Fix** (or Enter) makes
the change as one undo step; Esc leaves the file alone.

*Repeated keys.* The same key twice in one mapping is a warning: it's
allowed by most tools, but only one of the values counts.

*Files that aren't open.* Every `.yaml` and `.yml` file in the project is
checked in the background, including `.github` and `.circleci`, and its
problems are in the Errors tab too. `node_modules`, `vendor`, build
folders, other hidden folders and `testdata` are skipped; files there are
checked when you open them.

Helm charts and other YAML with Go template actions (`{{ .Values.x }}`,
`{{- range … }}`) aren't flagged for the template syntax: the actions are
blanked out and the YAML around them is checked. The branches of an
`if … else …` are checked one at a time, so they can have different
indentation or the same keys. What a template produces, and the text
inside a `define`, isn't checked.

**HTML and Go templates.** ackyDevelop keeps an index of the project (in
the background, saved to `.acky/cache/index.toml`, kept up to date as files
change, including unsaved tabs):

| Where | Suggestions | ⌘-click / ⌘I goes to |
| --- | --- | --- |
| `class="wide bt…"` | CSS classes from `.css`/`.scss`/`.less` files and `<style>` blocks, each with the file it comes from on the right (`site.css +1` when more files define it) | the rule |
| `hx-get="/…"` (and post, put, patch, delete) | routes registered in Go: `http.HandleFunc`, `ServeMux` (including Go 1.22 `"GET /orders/{id}"`), chi, echo, gin | the registration (`/orders/12` finds `/orders/{id}`) |
| `{{template "…"` / `{{block "…"` | template names from `{{define}}` and `{{block}}` | the definition |
| `hx-…` attribute names, `hx-swap`, `hx-trigger`, `hx-target`… values | the HTMX attributes and keywords | — |

Lists open as you type (or with Ctrl+Space) and replace only the word being
typed, so other classes and the quotes stay put. The opening quote is
enough: `class="` lists every class straight away, and `hx-get="` every
route. Settings › Go, HTML & HTMX turns
**HTMX completions** and **Index CSS classes** on or off separately.

### Newer module versions

In a **go.mod**, a small **!** in the gutter marks each `require` whose
module has a newer version: orange for direct dependencies, dim for
`// indirect` ones. A faint `→ v0.31.0` follows the line. Click the **!**
for what changes (MINOR or PATCH, when it was released) and **Update** or
**Update all**. Only versions in the same major version are offered (v5 to
v5.x, never v6). Modules with a `replace`, and modules of the same go.work
workspace, are never marked.

In a **go.work**, each `use` line with updates gets a **!** and a count;
its popup lists them, with **Update ./api**, **Update workspace** and
**Open go.mod**.

The status bar's **↑ 7 updates** counts every go.mod in the project,
whatever file is open. Hover for each go.mod's count; click to open one,
update them all, or check again. The same commands are on the right-click
menu, the Run menu and the palette: **Update Module**, **Update All
Modules** and **Check for Newer Module Versions**.

Updating runs `go get path@version` for each module, then `go mod tidy`
(and `go work sync` for a workspace). If a `go get` fails, go.mod and
go.sum are put back and that line keeps its **!** with Go's message, until
**Check for Newer Module Versions** clears it. A go.mod you save while
`go get` runs is never put back over: Activity says it was left as you
saved it. The open go.mod takes the new text as one edit, so ⌘Z undoes it.
Save go.mod first: Update is greyed out while it has unsaved edits. One
update runs at a time; asking for another meanwhile says so in Activity. A
`go` that takes too long is stopped with everything it started (git, with
`GOPROXY=direct`).

Two checks run in the background, `go list -m path@latest` and
`go list -mod=readonly -m -u all` (so a `vendor/` folder doesn't stop it), and the newest version either finds is shown, so one
failing (a private module, no network) hides nothing. They ask your Go
module proxy, as `go get` does, and respect `GOPROXY`, `GOPRIVATE` and
`GOFLAGS`. Results are kept for an hour and checked again when you save.
Settings › Go › **Check go.mod for newer versions** turns it off.

## Git change markers

In a Git repository, the gutter marks lines that differ from the last
commit (HEAD), GoLand style: a **green** bar beside added lines, an
**orange** bar beside changed ones, and a small **grey** notch where lines
were deleted. They follow your typing (unsaved edits count), and a folded
block shows a bar if anything inside it changed. Untracked files have no
markers; a newly added file is all green.

In the **Project** tree, files are coloured by their Git status as in
the Commit tool (#7): changed files cyan, new and untracked ones green,
renamed purple and conflicted red. A folder takes the colour of what's
changed inside it, and ignored files and folders are dimmed.

Click a marker to see the lines as they were at the last commit, with
**Rollback** to put them back (one ⌘Z undoes the rollback). Esc or a click
elsewhere closes it.

The title bar's branch follows checkouts made outside the app. Markers
refresh when HEAD moves (a commit or checkout), checked on focus and every
two seconds.

**Opening a folder never runs its programs.** A repository's own
`.git/config` can name programs git runs by itself (an fsmonitor, filters,
diff drivers, hooks), and a folder from a zip, a shared drive or someone
else's machine brings its config with it. The git ackyDevelop runs by itself
(status, diffs, blame, log and the Welcome screen's figures) runs with all of
those switched off. What you ask for (commit, pull, switch branch) runs as
git does in a terminal, hooks and filters included.

## Git diff and blame

Choose **Git › Show Git Diff…** to compare the active file with HEAD. The
diff opens as a **tab** in the editor ("Diff: plugins/Plugin.ToString.go",
with the two branches or commits for a comparison); it closes like any tab
(⌘W), asking the same comparison again reuses it, and its text is read-only. In the
Commit sidebar, **Show Changed Files…** opens the same viewer with a file
selector that includes added and deleted files. The right side uses the
saved working tree or a snapshot of an unsaved tab, as labelled. **Refresh**
reloads the comparison. A missing file has an empty side, and binary files
show an explanation. Comparing or rolling back a gutter hunk leaves the
staged index untouched.

Both sides have syntax colours, and changed lines are tinted (red on the
old side, green on the new; a gap where the other side has no line). Long
lines don't wrap: **both sides scroll across together**, with the scroll bar
under them, shift+wheel or a sideways swipe. **↑ ↓** (or **⇧F7** / **F7**)
jump to the previous and next change, with how many there are beside them.

When comparing the working tree with HEAD, each change has a **Rollback**
button (↺) between the two sides. Hovering it outlines the lines and says
what will happen; clicking puts them back exactly as they were at the last
commit. It's **one undoable edit in the file's own tab** (opened behind the
diff if it has none): nothing is written until you save, and ⌘Z in that tab
brings the change back. If the file has changed since the diff was made,
nothing is rolled back and the diff reloads. Comparisons with a branch or
another commit, and files added or deleted since HEAD, have no Rollback.

Choose **Git › Toggle Git Blame** in a file tab to show the short commit ID
and author beside each logical line. New and edited lines show
**Uncommitted**. Wrapped continuations share the first row’s attribution.
Toggle the command again to hide the annotations for that tab.

## Branches

Click the branch in the title bar or the status bar (or Git › Branches…,
⌃⇧\`) for the branch popup, as in GoLand:

- **Search** at the top filters branches and actions together (letters in
  order, like the palette). **↻** fetches every remote.
- **Actions**: New Branch… (⌥⌘N), Checkout Tag or Revision… (detached).
  Update Project, Commit, Push and New Worktree do what they do in the Git
  menu.
- Long branch and upstream names are shortened with an ellipsis in separate
  columns. Hover over a row for the full names and ahead/behind counts.
- **Recent**: the current branch, your ★ favourites (click the star; saved
  per project) and recently checked-out branches.
- **Local** and **Remote**: trees grouped by prefix (`feat/`, `fix/`);
  click a folder to fold it. Each branch shows its upstream and ↓incoming
  ↑outgoing commits.
- **›** on a branch (or →): Checkout, New Branch from…, Checkout and
  Rebase onto Current, Rebase Current onto…, Merge into Current, Update,
  Push, Rename…, Delete. **Compare with** compares the selected branch to the
  current commit. **Show Diff with Working Tree** includes local changes.
- Keyboard: ↑/↓, Enter checks out (or runs), → opens the submenu, Esc
  closes.

Checking out a remote branch creates a local branch tracking it. After a
checkout, merge or rebase, unchanged tabs reload and tabs with unsaved
edits offer the usual Keep/Reload choice. When git refuses (local changes
in the way, a branch not merged), its reason appears above the editor and
nothing changes; deleting an unmerged branch asks before forcing it.

## Run and debug

The Makefile is the only configuration. Everything runs in a terminal tab
named after its target, so output, prompts and typing work as they do in any
terminal, and the shell stays open afterwards.

- **▶ Run** runs the `run` target. Running it again stops the first one.
- **🐞 Debug** runs the target that starts the debugger: `debug`, or else the
  first one that runs `dlv … --headless`. Edited files are saved first.
- **■ Stop** (⌘.) ends what ▶ or 🐞 started. A program still going three
  seconds after Ctrl-C is killed.
- **Build** (⌘B) runs the `build` target, or `go build ./...` without one.

In a Go project with no `run` or debug target, ▶ and 🐞 offer to add one (so
does **Add “debug” target…** in `make ▾`). They show the lines first and add
them as one edit that ⌘Z undoes. The package, arguments and flags come from
the Makefile's own `go run` or `gow run`. With neither, and several programs,
it asks which. With no Makefile it offers to create one.

### `make debug`

This is what gets added:

```makefile
# Debugging: `make debug` in ackyDevelop opens the Debug window.
DEBUG_PKG   ?= .
DEBUG_ARGS  ?=
DEBUG_FLAGS ?=
DEBUG_BIN   ?= $(or $(TMPDIR),/tmp)/myapp-debug-$$$$
DLV         ?= dlv
DLV_LISTEN  ?= 127.0.0.1:0

.PHONY: debug
debug: ## Run under the debugger
	$(DLV) debug $(DEBUG_PKG) --headless --listen=$(DLV_LISTEN) --output="$(DEBUG_BIN)" --build-flags="$(DEBUG_FLAGS)" -- $(DEBUG_ARGS)
```

| Variable | What it sets | Example |
| --- | --- | --- |
| `DEBUG_PKG` | The package to debug | `./cmd/api` |
| `DEBUG_ARGS` | The program's arguments | `--port 8080` |
| `DEBUG_FLAGS` | Go build flags | `-tags=integration` |
| `DEBUG_BIN` | Where the debug build goes; Delve deletes it at the end | |
| `DLV` | Which Delve to use | |
| `DLV_LISTEN` | Delve's address; port 0 means any free port | |

Change one for a single run with `make debug DEBUG_ARGS="--port 9090"`.

You can start it from `make ▾`, with 🐞, or by typing it in any ackyDevelop
terminal. When Delve says it's ready, the Debug window opens. A target you
write yourself works under any name if it runs `dlv` with `--headless`.
Don't add `--accept-multiclient`: Delve would keep running after Stop. Only a
Delve on this Mac (127.0.0.1) is connected to, and one session runs at a
time: starting another ends the first.

| To set | In the Makefile |
| --- | --- |
| Arguments | `DEBUG_ARGS`, or the `run` recipe |
| Environment variables | `export LOG_LEVEL = debug` |
| A `.env` file | `include .env` and `export` on its own line. Simple `KEY=value` lines only: Make keeps quotes as part of the value |
| Something to do first | `debug: generate` |
| Debugging tests | A target such as `debug-test` that runs `$(DLV) test ./mypackage --headless --listen=127.0.0.1:0` |

Debugging needs [Delve](https://github.com/go-delve/delve) (`dlv`). If it
isn't found, 🐞 offers to install it in a terminal. ackyDevelop looks on your
PATH and in `~/go/bin`, or use Settings › Go, HTML & HTMX › Delve path. Its
terminals get the one it found as `DLV`, unless you've set that yourself.

### The Debug window

- **Breakpoints**: click a line number, or the gutter just right of it, in a
  Go file for a red dot; click again to remove it. Ones in start-up code such
  as `init` work too. They're saved per project. A breakpoint stays with its
  line as you edit above it, undo, or the file changes on disk while it's
  open; deleting the line removes it. If you edit while debugging, the
  program still running is the old one: it keeps stopping at the same code,
  and the editor shows where that code is now. A breakpoint on a line you've
  added works from the next Debug.
- When the program stops, the editor shows the file with the line
  highlighted, and the **Debug** window (⌘5) shows Resume, Pause, Step Over,
  Step Into, Step Out and Stop, the call stack (click a frame to see its
  variables and line) and the variables (expand structs, slices and maps).
  Long values are cut to fit; hover to see all of one.
- **Output in “debug”** goes to the terminal the program is running in.
- **Watches**: type an expression such as `user.Name` or `len(items)` to see
  its value at every stop. One that isn't in the current function says so.
  Watches can't call functions. They're kept per project. To add one without
  typing, right-click a variable under **Variables** and choose **Add to
  Watches**, or, while debugging, right-click it in the code. In the code,
  `user.Name` is added whole from `Name`; select something longer, such as
  `len(items)`, to add exactly that.

## Commit, push and update

**Commit** (the Commit tool in the left strip, ⌘0; ⌘K starts a commit
with the cursor in the message): changed files under **Changes**
(ticked) and **Unversioned Files** (not ticked), with tick boxes for each
file and each group. Files you've edited but not saved are listed too.
What you tick is committed exactly as it is on screen: open files are
saved first, other staged files stay staged, and a file with both staged
and unstaged edits goes in whole. Click a file to open it, double-click
for its diff. **Amend** rewrites the last commit (filling in its message);
the clock button offers recent messages. **Commit** (⌘Enter in the
message) or **Commit and Push**. If a hook or anything else stops the
commit, your message and ticks stay for another go, and nothing is pushed.

**Push** (⇧⌘K, Git › Push…): the commits the current branch would push,
each with its files. A branch never pushed before offers **Set upstream**
(ticked); **Force push (with lease)** only overwrites the remote if nobody
else pushed since your last fetch. A rejected push shows git's message; it
is never retried with force.

**Update Project** (Git menu, the Commit tool's ⤓, or the branch popup):
saves open files, then pulls with a merge (or a rebase: Settings › Version
Control › **Rebase when updating**), with git's own autostash: uncommitted
changes are put aside and come back when it's done. New files you haven't
added are left where they are. It says what it brought in.

- If the update stops with conflicts, the notification names the files and
  says how to resolve them. Your uncommitted changes come back after
  **Continue** or **Abort**. It's described under
  [conflicts](#git-log-conflicts-and-worktrees).
- If the update works but your uncommitted changes clash with what came in,
  the Commit tool opens on the conflict. Once it's resolved it offers to drop
  the copy git kept in the stash.
- If someone force-pushed the branch to take out commits you still have, it
  stops, names them and asks: **Rebase Mine onto Theirs** (leaves them out),
  **Merge Anyway** or **Cancel**. If the branch was deleted on the remote
  (a merged pull request), it says so. When its work is all in the default
  branch, **Delete This Branch** checks that out, brings it up to date and
  deletes this one.

One Git action runs at a time. The status bar shows it, with how long it has
run after a few seconds; click it to stop it, with everything it started.
Asking for another meanwhile says Git is busy. Status, branches and the
gutter keep answering while it runs. A remote that stops answering is given
up on (SSH after 15 s to connect or a minute of silence; HTTPS after 15 s
to connect, unless you use a proxy, or below 1 KB/s for 30 s).

A submodule whose git data has gone missing is named in the status bar and
the Commit tool, with `git submodule update --init` as the fix.

**Sync** (⌥⌘K, Git › Sync, or the Commit tool's ⇅) does the whole round trip
in one go: it commits what's ticked in the Commit tool with its message,
runs Update Project, then pushes. It's the safe version of a `make commit`
target that runs `git commit`, `git pull` and `git push`, which breaks when
the branches have diverged.

- With nothing ticked it just updates and pushes. With files ticked and no
  message it opens the Commit tool for one, and does nothing else. Sync never
  amends.
- A branch that's never been pushed is pushed and its upstream set. This
  works in a new repository before its first commit too. With no remote it
  says so, and how to add one.
- If the update stops with conflicts, nothing is pushed and your commit is
  safe: resolve them as for Update Project, then Sync again.
- A force-pushed or deleted upstream stops it before anything is pushed,
  as for Update Project. It never pushes back what someone took out, or a
  branch deleted on the remote (that's offered as **Push as a New
  Branch**).

**Stash** (the Commit tool's other tab) puts your changes aside and lists every
stash in the repository, newest first, with its branch and age.

- **Stash Changes** takes every change, staged or not, with a message if you type
  one. Tick **Include unversioned files** to take those too. Files you've edited
  but not saved are named and saved first.
- Pick a stash to see its files; click one for its diff.
- **Apply** puts the changes back and keeps the stash, **Pop** puts them back and
  deletes it, and **Drop…** deletes it, after asking.
- If a stash would overwrite files you've changed since, nothing is applied and the
  message names them. If it conflicts with newer commits, the files go to
  [the resolver](#git-log-conflicts-and-worktrees) and the stash is kept, even with
  Pop.
- You can't stash or apply during a merge or rebase.

Git's results go to the [Activity window](#activity). A failure opens it;
point at the line for git's full output, or right-click it to copy.

## Git log, conflicts and worktrees

**Log** (the Git tool, ⌘9): every commit as a graph, newest first, with
branch and tag badges (green local, purple remote, orange tags) and hollow
circles for merges. Filter by branch, author, path and text (or a hash
prefix); **Clear** resets them. Select a commit for its message, author,
date, parents and files; click a file for its diff against the commit's
first parent.

**Conflicts**: when a merge, rebase or update stops with conflicts, the
Commit tool opens with a banner ("A merge is in progress") and the files
under **Merge Conflicts**. Click one (or **Resolve…**) for the resolver:
**theirs | result | yours**, labelled with the real sides (during a merge
your branch and theirs; during a rebase the upstream and your commit being
replayed). For each conflict take theirs, yours or both, then edit the
result if needed. **Apply** saves the file and marks it resolved (only
once every conflict has a result); **Cancel** or closing leaves the file
untouched and still in conflict. **Continue merge/rebase** is offered once
nothing is left in conflict; **Abort** goes back to before it.

**Worktrees** (the Git tool's Worktrees tab, or **New Worktree…** in the
Git menu): a folder per extra checkout. Add one on a new
or existing branch (in a folder beside the project by default), **Open in
New Window**, or **Remove…**: the main worktree and the one this window is
using can't be removed, and one with uncommitted changes asks before
deleting them.

## Status bar

Along the bottom, right to left as in GoLand: the [Activity](#activity) icon ·
background work (a spinner:
a running git action, gopls starting) · the lock (click to make the file
read-only or writable) · the branch (click for the popup) · the file type ·
the indent (click to choose
Tab or 2/4/8 spaces for this file) · line endings · encoding · `line:col`
(click for Go to Line) · whether the [MCP server](#mcp-server) is on (click for
its settings) · the project index (click for counts).

At the left end, after the bookmark and GitHub counts, the **Git** icon
counts what changed since the last commit: files, then lines added and
removed (**3 · +45 −12**), staged or not, new files included. Binary files
aren't counted. Click it for the Commit tool. Unsaved edits count once
they're saved.

The lock is open for a file you can write and closed, in orange, for a
read-only one. Clicking it changes the file's permission on disk, so Git, other
editors and the terminal see the same thing; locking saves unsaved changes first.
**Toggle Read-Only** in the command palette, or **File › Toggle Read-Only**, does the
same.

## Activity

The pulse icon at the far right of the status bar opens the **Activity**
window: a log of what the editor did, so a file that changed under you or a
tool that failed quietly can always be traced. Each line is a time, an icon
and a description, newest first:

- saves, reloads, and files changed or deleted outside the editor
- plugin runs, including those on save: how many lines a plugin rewrote,
  and whether only the spacing changed. A plugin that worked is only
  logged here, since its change shows for itself; one that failed opens
  the window
- git actions, gopls starting and stopping, AI prompts, YAML fixes
- MCP calls: the client, the tool and the file or command it named, never
  what was read or written
- every message the editor has for you: nothing pops up in a corner. Code
  suggestions that need setting up, Run or Debug with no target, a file
  that couldn't be saved first, AI prompts starting, finishing or failing

The window floats over the editor and can stay open while you work: drag it
anywhere, and drag its edges to resize it. **Clear** empties the log,
**Collapse** shrinks it to its title bar with the newest line, and **×** closes
it. The lines use the panel font and size (Settings › Appearance). When
something worth a look is logged while the window is closed, the icon turns
orange, or red for a failure, until you open it. With more than one project
open, each line says which project it came from, dimmed at its end.

**A failure opens the window by itself** and it closes again after
8 seconds, unless you point at it (then it stays until you close it). If
you had it open already, it stays open. A line with more to say than fits,
such as git's output or a plugin's error, shows all of it when you point
at it; right-click a line and **Copy** to copy all of it.

The log is kept in memory only, for all open projects together, and is gone
when the app quits.

![The Activity window over the editor](screenshots/activity.png)

## Code folding

Hover over the gutter to see a chevron (⌄) beside every block that folds;
click it to fold the block into one line, GoLand style: `func main() {…}`,
`import (…)`. A folded line keeps its › chevron; click it, or the `…`, to
unfold. From the keyboard: **⌥⌘[** folds the block around the cursor,
**⌥⌘]** unfolds it, **⇧⌥⌘[** folds everything and **⇧⌥⌘]** unfolds
everything (also in View and the command palette).

What folds: Go function bodies, `import (…)`, structs, interfaces,
composite literals, `var`/`const`/`type (…)` groups, `switch`/`select`
bodies, raw strings and multi-line comments; HTML elements; CSS blocks;
JavaScript blocks, objects, arrays and classes; Markdown sections and code
blocks; YAML and TOML blocks. `} else {` lines stay visible.

The cursor steps over folded lines. Anything that takes you into a folded
block (find, go to line, bookmarks, selecting with VoiceOver) unfolds it,
and so does editing inside it. Folds are remembered per file in
`.acky/cache/folds.toml`.

The gutter has GoLand's lanes: line numbers, breakpoints (#30), the fold
chevrons, and a thin lane for change markers (#25).

## Nesting guides

Turn on **Show nesting guides** under **Settings › Editor** to mark indentation
levels. The switch applies immediately and is off by default.

## Wrap long lines

In **Settings › Editor**, enable **Wrap long lines** (off by default). Long lines now fit the editor width.
Resizing the window or Project pane changes the wrapping without adding
line breaks to your file.

The editor numbers the first row of each file line. Continuation rows have
a blank gutter. ↑ and ↓ move one display row and Shift extends a selection.
The status bar always shows the position in the file. Turn off wrapping
to scroll horizontally.

## Editing lines

These work on the caret's line, or on every line a selection touches, with
several carets too. Each is one undo step, and they're in the Edit menu.

- **Comment Line** (⌘/) comments the lines out, or back in if they all are. It
  uses the language's own marks: `//` for Go and JavaScript, `#` for YAML,
  TOML, Env files and Makefiles, `/* */` for CSS, `<!-- -->` for HTML and
  Markdown, and `{{/* */}}` for Go templates, so the actions in the line don't
  run. Scripts and styles in an HTML page get `//` and `/* */`. A comment
  already on the line is kept: its end is written `*\/` or `--\>` until you
  uncomment the line.
- **Duplicate Line** (⌘D) copies the lines below themselves and moves to the
  copy. A folded block is copied whole.
- **Indent** (⌘]) and **Outdent** (⌘[) move the lines by the file's own indent.
  Tab and ⇧Tab do the same to a selection of several lines.

They're greyed out while the terminal has the keyboard and in files you can't
write to, and Comment Line is in plain text, which has no comments.

## Find and replace

⌘F opens a find bar above the editor; ⌥⌘F adds the replace row. A
one-line selection becomes the search text. Matches are selected as you
type, counted (`3 of 12`), highlighted in the text and marked beside the
scroll bar. Enter / ⇧Enter or ⌘G / ⇧⌘G move between them, wrapping round;
Esc returns to the text with the match selected. **Aa** matches case, **W**
whole words, **.\*** regular expressions (errors show in the bar; `$1` in
the replacement inserts a group). **Replace All** is one undo step. ⌘L goes
to a line.

⇧⌘F opens **Find in Files** in the bottom area: results grouped by file
with the matches highlighted; click a line to open it there. Open files
with unsaved edits are searched as they are in the editor. Hidden folders
(`.git`, `.acky`), `node_modules`, `vendor`, `target` and binary files are
skipped. **Replace** shows a replace field and a tick per file; after you
confirm, open files change in the editor (⌘Z undoes) and other files are
written, except any changed on disk since the search, which are listed as
skipped. The magnifying glass at the top right offers all three.

## Plugins

A **plugin** is a script that runs on the current file or the selected
text (#40). Reformatting is one: **gofmt**, **goimports** and
**prettier** are offered as examples.

![The Plugin Editor](screenshots/plugin-editor.png)

**The Plugin Editor** (#12) is where they're made and changed: it's
**Settings › Plugins**. Open it there, or with **Run › Plugin Editor…**,
**Plugin Editor…** in the **⋮** menu, the command palette, or **Plugins** on
the Welcome screen. It shows your plugins and those of the project window
you came from (none from the Welcome screen). Each plugin has a **Time
limit** (30 seconds unless you change it), after which its command is
stopped, so a stuck one can't hang; it's saved as `timeout = 90`.

- **The list** on the left has **Yours** (kept in `settings.toml`, for
  every project) and the open project's (kept in its `.acky/plugins.toml`,
  shared with the project's people). Each row says what it works on, its
  file patterns, shortcut and whether it runs on save; type in **Search
  plugins** to narrow it. Below: **+** for a new plugin (or one of the
  examples), duplicate, delete, and **⋯** to import plugins from a TOML
  file (they arrive switched off, for you to read first) or move one between
  your list and the project's (not one with a key in its script, and not an
  unapproved project's).
- **The header** has the plugin's tile, its name (click to rename) and an
  **Enabled** switch. A plugin that's switched off stays listed but
  doesn't run, on save or otherwise. Click the tile to choose its
  **colour** and **icon** (hover an icon for its name; the card under it
  reminds you); the tool strip button uses both.
- **The card** under it: **Runs on** File or Selection, a **Shortcut**
  (click it and press the keys), **Only for** file patterns (`*.go`; click
  **+**, type, press Enter; × removes one; none means any file), **Run on
  save** and **Tool strip button**.
- **The script** is edited in the real code editor, coloured for its
  language. Changes are saved as you type. **$ Variables** lists what a
  script gets, with their values right now, and inserts one at the caret.
  The corner button gives the script the whole page.

**`#!` picks the interpreter.** A script that starts with a `#!` line runs
with that program, any program: `#!/usr/bin/env python3`, `#!/bin/bash`,
`#!/usr/bin/env node`, `#!/usr/bin/env ruby`. The badge beside **Script**
says which (green), or that it isn't installed (red, and the plugin can't
run). Without a `#!` line it runs with `sh -c`, as a one-line command
does. Plugins find what Homebrew installs (`/opt/homebrew/bin`,
`/usr/local/bin`) even when ackyDevelop was opened from the Dock.

**Run one** from the **⋮** menu at the top right, the command palette
(⇧⌘P, by name; "Plugin" rows), its shortcut, or by right-clicking the
text: **Plugins** lists them all, runs a selection plugin on what you've
selected (or, with **Insert output**, at the caret), and greys out file
plugins, which work on the whole file; **Plugin Editor…** is at its foot. Switch on **Tool strip button** to have a button for it,
in its colour, in the right-hand strip as well; if there are more than fit,
scroll them. One that can't run now is greyed out and says why
("Select some text first", "Only for *.go").

- **On the file**, it's saved first (so the command sees what's on screen),
  `$FILE` is its path, the command edits it, and the tab takes the result as
  **one undo step** (only the changed lines, so your caret and folds stay).
  With **Run on save** it runs after every save of a matching file.
- **On the selection**, the text is on stdin and in `$SELECTION` (up to
  64 KB; stdin always has all of it), and what the command prints replaces
  it, selected, as one undo step. One trailing newline is dropped if your
  selection didn't end with one, so `echo PREFIX; cat; echo POSTFIX` wraps
  text without adding a blank line.
- **Insert output** (a switch for selection plugins) runs one without a
  selection and gives the command none of your text: what it prints goes in
  at the caret, without its last newline, as one undo step, with the caret
  after it. Anything selected is replaced, as typing would. A plugin running
  `openssl rand -hex 32` this way puts a fresh hash wherever you are.
- Commands run in the project folder with `$FILE`, `$PROJECT`, `$LINE`
  (the caret's) and `$SELECTION`, one at a time. If one fails (non-zero
  exit, or it prints nothing usable), you get a message with its error
  output (a long one opens a bigger box, to read it) and **nothing changes**. A command is ended after its plugin's
  **Time limit** (30 s unless you change it), or with **Stop** in the ⋮ menu.

**Projects' plugins stay off until you approve them.** A project's
`.acky/plugins.toml` can come from someone else's repository, and plugins
run shell commands (some on save). So they're listed but disabled until you
read them in the Plugin Editor (their tiles are dashed until then) and press
**Approve these plugins**, and
they're disabled again if the file changes. The approval covers the
project files the plugins run as well: a script a command names
(`./scripts/format.sh`, `python tools/fix.py`), the Makefile for `make`,
`package.json` for npm. The banner lists them, and if one changes (a pull
can change a script and not the plugin file) they're off again, with a
notice naming the file. A plugin you edit yourself in
an approved file stays approved. A plugin in the project with the same name
as one of yours is shown as "name (project)". Keys and passwords never go
in `.acky/plugins.toml`: saving refuses a command that sets one
(`API_KEY=…`); read secrets from the environment instead.

## Command palette

**⇧⌘P** (or **⇧⌘A**) opens a box at the top of the window that runs any
command by name. Letters only need to appear in order: `svall` finds
**Save All**, `tgterm` **Toggle Terminal**. Each row shows the menu it
lives in and its shortcut, so the palette also teaches shortcuts.
Commands that can't run now stay in the list, dimmed, with the reason on
the right ("No file open"); Enter on one does nothing. ↑/↓ choose, Enter
runs, Esc closes and puts the cursor back where it was. With nothing
typed, recently run commands come first (remembered in `settings.toml`).

The same box has other modes, picked by the first character:

| Typed | Shows |
| --- | --- |
| `>` | Commands (⇧⌘P starts with it), and settings once you've typed something |
| `:12` | Line 12 of the current file |
| anything else | Files in the project (**⇧⌘O**); `server:40` opens at line 40 |
| anything, after **⌘E** | **Recent files**: the ones you've had showing in this project, newest first |
| `@save` | Symbols in the current file, in file order until you type |
| `#save` | Symbols in the whole project, each with its kind and file |

**Symbols** are Go functions, methods, types, variables and constants, HTTP
routes, Go templates and CSS classes. Enter goes to the line. A method is listed
with its type (`Store.Get`) and a route with its verb (`GET /orders`). Unsaved
edits count. `#` shows the best 50, so type more to narrow it down. Other
languages don't have symbols yet.

**⌘E then Enter goes back to the previous file**, and again to return: the
file you're in isn't listed. Type to filter. Files you've closed are there too;
ones that no longer exist aren't. Up to 50 are kept per project, in
`.acky/cache/recent.toml`, which git ignores. It's also Go › Recent Files.

Press **Shift twice** quickly for **Search Everywhere**: commands, files
and settings together.

**Settings are found by name** (#39): type `terminal font` and the row
"Terminal font · Settings › Appearance" appears (the gear icon). A match
in a setting's help text counts too (`gofmt` finds *Insert spaces for
tabs*), though lower in the list; commands win close calls. Enter opens
Settings on that pane, scrolls to the row and flashes it. Nothing shows
until you type, so `>` alone stays the plain command list.

## Makefiles

The hammer at the top right opens the project's root Makefile
(`GNUmakefile`, `makefile` or `Makefile`); if there isn't one it offers to
create one, with `build`, `run`, `test`, `vet`, `tidy` and `debug` targets
for a Go module. **make ▾** next to it lists the Makefile's targets (a `## comment`
after a target shows as its tooltip). Picking one opens a **new** terminal
tab named after the target and types `make <target>` at its prompt, so the
shell stays open afterwards for you to rerun or inspect.

For a target that needs arguments, put this comment on the line directly
above it:

```makefile
# ackyDevelop: param
commit: ## Commit everything, with M="message"
	git commit -am "$(M)"
```

The menu then shows **✓ Edit before running** beside it. Picking it leaves
`make commit` at the prompt of its new tab, so you can add `M="…"` and press
Enter. Make ignores the comment.

Run › Open Makefile does the same as the hammer. In Makefiles the Tab key always
inserts a real tab, whatever Settings › Editor says.

## Terminal

The bottom panel's **Terminal** (⌃`, or the terminal icon at the bottom
of the left strip) runs your login shell in the project folder, using
Ghostty's terminal engine. The first shell starts when you first show the
panel. **+** opens another tab; **×** closes one and ends its process.
Hiding the panel keeps shells running; closing the project ends them.

Colours follow your palette. Drag to select, ⌘C to copy, ⌘V to paste,
the trackpad scrolls back through the output, and typing jumps back to the
bottom. The scroll bar on the right shows where you are; drag it (or click
its track) to move through the history. When a shell exits, the tab
shows its exit code and a **Restart** button.

⌃` shows the terminal and puts the cursor in it; pressed in the terminal,
it hides the panel and returns to the editor. ⌘T opens a new terminal tab
in the folder your shell is in; ⌘W in a terminal closes that tab (not the
editor's). Programs that use the mouse (`vim` with `set mouse=a`, `htop`,
`tmux`) get clicks, drags and the wheel; hold ⇧ to select text instead.
Full-screen programs without mouse support (`less`, `man`) scroll with the
wheel. The bell flashes the panel's edge and marks background tabs with
a bell. The app never bounces its Dock icon.

Settings › Terminal sets the shell (empty means `$SHELL`) and
**Shell integration** (on by default); the font comes from the
[theme](themes.md). With integration on, zsh, bash and fish load a small script of
ours that reports the shell's folder and marks its prompts, so a new tab opens where
you are. Programs run with `sudo` recognise the terminal too. Your own start-up files
run as usual. With it off, or in another shell, the app asks the shell process where
it is. bash needs `PROMPT_COMMAND` for this: if your `.bash_profile` sets it, keep
what was there (`PROMPT_COMMAND="yours; $PROMPT_COMMAND"`), or bash is treated as
another shell.

**Links**: hold ⌘ over a file reference in the output and it's
underlined; ⌘-click opens it in the editor. That covers what `grep -n`,
`go vet`, compilers and `go test` print (`./app/crud.go:144:`,
`main.go:12:7:`), and bare paths. A relative path is looked for in the
shell's folder, then in the folder the terminal started in, and is a link
only if the file is there. Web addresses open in your browser, and so do
links a program marks itself (OSC 8, such as `ls --hyperlink` or
`rg --hyperlink-format=default`); a `file://` one opens in the editor.
⌘-click works in programs that use the mouse too.

**Find** (⌘F in a terminal) opens the same find bar as the editor, over
the tab's whole scrollback. It matches plain text, ignoring case for
ASCII letters, so the match-case, whole-word and regex options aren't
shown. Typing selects the newest match; Enter or ⌘G goes up to older
output, ⇧Enter or ⇧⌘G back down, wrapping round. Matches on screen are
highlighted and the view scrolls to the selected one. Esc closes the bar
and returns to the shell.

**Notifications**: a program can post a desktop notification with OSC 9
or OSC 777, e.g. at the end of a long test run:

```sh
go test ./... ; printf '\e]9;Tests finished\a'
printf '\e]777;notify;Build;Done\a'   # with a title
```

They appear only while ackyDevelop is in the background, and only from
the packaged app (`make app`); macOS asks once for permission. A
`cargo run` build shows nothing (it never bounces the Dock icon). Turn them off in
Settings › Terminal › **Notifications**.

**Japanese, Chinese and accents**: what you're composing is underlined at the
cursor, with the candidates beside it. Only finished text goes to the program: Esc
cancels, and Enter, the arrows and other keys stay with the input method until you're
done. Clicking elsewhere or changing tabs drops it.

Holding a key repeats it, here and in the editor, instead of offering accents. To
have the accents back:
`defaults write -g ApplePressAndHoldEnabled -bool true`, then restart the app.

Wide characters (CJK, emoji) take two cells and glyphs that are too wide
for their cells are shrunk, so columns line up. Emoji joined with ZWJ
(👨‍👩‍👧) take two cells as the terminal expects, but egui draws them as
one glyph or as their parts, since it has no text shaping.

## Bookmarks, TODOs and links

Add comments like these to any file in the project (also with `#`, `/*`
or `<!--`, at the start of a line):

    // BOOKMARK: Order submission
    // TODO: Validate totals, Check tax, discounts and rounding
    // LINK: templates/orders.gohtml

Press ⌘2 (or the bookmark icon in the left strip) for the Bookmarks pane:
three collapsible sections, each entry with its file and line. Click to
jump there; links open the file they name (from the project root, or next
to the file the link is in). Closed files are found too, and unsaved edits
show at once. The index is cached in the project's `.acky/` folder.

In the code, a link's destination is underlined: click it to open the file.
Drag across it to select it as usual. One inside a string (an example, say)
is ordinary text.

## Project folder `.acky/`

Opening a project creates `.acky/` at its root (like `.idea/` or
`.vscode/`). `.acky/cache/` holds personal state and anything that can be
rebuilt: bookmark and language indexes, cached Go package suggestions, open
tabs, folds, breakpoints, watches, and branch and commit-message history. Git ignores
it through `.acky/.gitignore`. Files meant to be shared sit directly in
`.acky/`: for now that's `plugins.toml` (the project's plugins). A `run.toml`
left over from run configurations is no longer read; you can delete it.

## Documentation

- [Contributing](CONTRIBUTING.md) and [security reporting](SECURITY.md)

Keep all project documentation in `docs/`, including this README, plans,
design notes and contributor guidance. Link new documents from this index
using relative paths. Agent instructions, memory and handoffs belong in
the Git-ignored `_ai/` directory at the repository root.

- [Issue status and delivery order](plan.md)
- [Release document](release.md): website features, hero pictures and the full feature list (draft)
- [Inline code suggestions](suggestions.md)
- [Architecture and development workflow](architecture.md)
- [Third-party licences](third-party-licences.md), including Ghostty and its GPLv3 shell scripts
- [Visual design](2026-12-12-look-and-feel.md)
- [Themes](themes.md): making your own, a complete example, fonts
- [Custom editor design and progress](2026-12-12-editor-widget-design.md)
- [Original feature designs](2026-12-12-features-plan.md)
- [Original shell design](2026-12-12-shell-design.md)

## Make targets

    make run          # debug build and run
    make test         # tests
    make mcp-test     # drive the real app, without a window, as an MCP client
    make gallery      # pictures of every page, in dist/gallery
    make screenshots  # the README's pictures and animations (needs ffmpeg)
    make check        # clippy (warnings as errors), format check, tests; audit if cargo-deny is installed
    make audit        # dependencies: RustSec advisories, licences, sources (deny.toml; needs cargo-deny)
    make app          # macOS: dist/ackyDevelop.app (icon compiled with Xcode's actool)
    make dist         # macOS: dist/ackyDevelop.app plus a zip; elsewhere: a tarball
    make install      # macOS: copy the app to /Applications
    make icons        # re-render assets/icon-*.png from assets/ackyDevelop.icon
    make clean        # remove target/ and dist/
    make release      # publish a new version (see below)

`make help` lists everything. A local `make app` is ad-hoc signed, so it runs
only on the Mac that built it. Released apps are ad-hoc signed too until
Apple's agreements are sorted (see step 2 below).

### Releasing a version (#2)

    make release              # 0.1.0 → 0.1.1
    make release PART=minor   # 0.1.0 → 0.2.0
    make release PART=major   # 0.1.0 → 1.0.0

`master` takes changes only through pull requests, so it bumps the version in
`Cargo.toml` and `Cargo.lock` on a branch `release/vX.Y.Z`, commits "Release
vX.Y.Z", opens a pull request and merges it as you (with `gh`), then tags the
merged commit and pushes the tag. If the merge doesn't go through, the pull
request is left open and nothing is tagged: merge it on GitHub, then tag it as
the message says. It refuses, before changing anything, on a branch other than
`master`, with uncommitted changes, when `master` isn't the same as GitHub's,
or when the tag or the release branch exists. Building (`make app`, `make dist`,
`make install`) never bumps, tags or pushes.

`make release` is the only way anything is built, released or sent to
Homebrew: GitHub Actions runs nothing on a push or a pull request, and the
workflows can't be started by hand. The tag starts the
[Release workflow](../.github/workflows/release.yml):

1. **Checks:** the Build workflow: `make check` and the packages on macOS
   on Apple silicon. Intel Macs aren't supported; Linux packages come later.
2. **macOS:** with the repository variable `APPLE_SIGNING` set to `true`,
   CI signs the app with the Developer ID (hardened runtime); the
   certificate is used only there, never in the Makefile. Apple notarises
   it, and CI staples the ticket and checks it with Gatekeeper. Without it
   (for now, while Apple's agreements wait), the ad-hoc signed app from
   step 1 is released as it is, and the cask takes the quarantine flag off
   so it opens. To sign again: `gh variable set APPLE_SIGNING --body true`.
3. **Release:** the Mac zip, with `SHA256SUMS`,
   are published as a GitHub release.
4. **Homebrew:** `ack3rs/homebrew-tap` gets `Casks/ackydevelop.rb`, from
   `scripts/homebrew.sh`. (It also writes the Linux Formula, for later.)

Follow a release with `gh run watch`.

It needs these secrets (the `Apple-Signing` ones only with `APPLE_SIGNING`):

| Where | Secret | What |
|---|---|---|
| `Apple-Signing` environment | `APPLE_CERTIFICATE` | The Developer ID Application certificate and key, as a `.p12`, base64-encoded |
| | `APPLE_CERTIFICATE_PASSWORD` | The `.p12`'s password |
| | `APPLE_SIGNING_IDENTITY` | Its name, e.g. `Developer ID Application: Name (TEAMID)` |
| | `APPLE_TEAM_ID` | The team ID |
| | `APPLE_API_KEY` | To notarise: an App Store Connect API key's `.p8` file, its text as downloaded |
| | `APPLE_API_KEY_ID` | That key's ID |
| | `APPLE_API_ISSUER` | The Issuer ID shown above the keys list |
| | `APPLE_ID`, `APPLE_APP_PASSWORD` | Instead of the key: an Apple Account email and an app-specific password (less reliable) |
| Repository | `HOMEBREW_TAP_TOKEN` | A fine-grained token with Contents: read and write on `ack3rs/homebrew-tap`. Without it the tap is skipped, with a warning |

Installing:

    brew trust ack3rs/tap   # once: Homebrew won't install from an untrusted tap
    brew install --cask ack3rs/tap/ackydevelop
