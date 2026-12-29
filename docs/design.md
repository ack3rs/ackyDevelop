# Design

How ackyDevelop looks, page by page, and the numbers behind it.

**To change it:**

1. **A number:** edit it in a table below and rebuild (`make run`). The app is built
   from these tables, so there's nothing else to change. A name or number that's
   missing or mistyped stops the build and says which.
2. **A layout:** edit the page's section, then ask for the change to be applied
   ("re-apply docs/design.md"). Words can't be built, so someone has to do this part.
3. **See it:** `make gallery` draws every page to `dist/gallery/`, without opening a
   window. Each page below names its picture.

Colours and fonts belong to the [theme](themes.md), which each person can change in
Settings › Appearance. This file says how they're used.

## Numbers

Sizes are in points. Interface font sizes are derived from the theme's interface font size. No size is a fixed number: text and icons use `theme::interface_font`, `interface_icons`, `panel_icons` or `code_font` with an offset from the theme's size (+1 for a title, -1 for help), or the Ui's text styles. A test fails on a fixed size anywhere else. Tool panels use their own font family and size, with row heights growing to fit larger text. Fades
go from 0 (the theme's text colour) to 1 (its background).

### Text

| Name | Value | What it does |
|---|---|---|
| `title_size` | 1 | Page, panel and dialog titles. Bold |
| `help_size` | -1 | Help under a setting |
| `label_fade` | 0.2 | Ordinary labels and buttons |
| `help_fade` | 0.55 | Help text. Past 0.55 it gets hard to read |

### Controls

| Name | Value | What it does |
|---|---|---|
| `control_height` | 26 | Buttons, dropdowns and fields |
| `control_fill` | 0.89 | Button and dropdown background |
| `control_hover` | 0.83 | The same under the pointer |
| `control_edge` | 0.7 | Outline of dropdowns and fields |
| `control_radius` | 7 | Their corners: rounded, as on the Projects page design |

### Pages of settings

| Name | Value | What it does |
|---|---|---|
| `settings_width` | 1240 | The window, when it opens; also the narrowest it goes. Wide enough for the Plugin Editor on Settings › Plugins |
| `settings_height` | 820 | |
| `settings_sidebar` | 220 | The list of pages |
| `page_margin` | 24 | Space each side of a page |
| `title_gap` | 14 | Under the page's title |
| `section_gap` | 16 | Above a section's name |
| `label_gap` | 10 | Between a label and its control |
| `about_logo` | 96 | The logo on About |

### Window

| Name | Value | What it does |
|---|---|---|
| `title_bar_height` | 40 | |
| `tool_strip_width` | 40 | The icons down each side |
| `status_bar_height` | 24 | |
| `breadcrumb_height` | 32 | The open file's path under the title bar, with `breadcrumb_gap` |
| `breadcrumb_gap` | 2 | Between the path and the panels under it |
| `panel_radius` | 8 | Outer corners of the panels |
| `icon_size` | 16 | |
| `nav_row_height` | 30 | Rows in the Settings and Welcome sidebars |
| `title_lift` | 4 | On macOS, raises the title bar's badge and names to the middle of the window buttons |
| `glow_strength` | 0.2 | The project badge's colour in the window edge, at the glow's middle: 0 turns it off |
| `glow_width` | 540 | How far the glow reaches either side of its middle, over the project name |
| `glow_height` | 140 | How far it reaches down, from the middle of the title bar: the panels cover it below the breadcrumbs |

## Principles

1. **Brightness says what matters.** Four steps, and nothing in between:

   | Step | Used for |
   |---|---|
   | Bold, full brightness | The title of a page, panel, dialog or card, and the groups in Commit |
   | Label | Anything you read or press: settings, buttons, tabs |
   | Dim | Section names, hints in empty fields, paths, inactive icons |
   | Help | The sentence under a setting. The darkest |

   Code and the terminal keep the theme's full text colour.
2. **Settings sit in cards.** A section is a rounded card a shade lighter than the page,
   with no outline, and a thin line between its rows. A section's name is a dim caption
   in small, spaced capitals above its card. Settings that need another one on are set in
   under it and greyed out while it's off.
3. **Words on the left, the control on the right.** A row's name, with its help
   underneath, never to the side; its control flush with the card's right edge, centred
   on the words.
4. **On or off is a switch,** at the right of its row, the knob sliding right and filling
   with the accent when on.
5. **Buttons are filled and have no outline.** Dropdowns and fields have one, because
   they hold a value.
6. **The accent colour means selected or on:** a selected row or tab is filled with a
   tint of it, and a switch that's on is filled with it. Nothing is accent-coloured for
   decoration.
7. **One shade for content, a darker one for the frame.** Panels touch, with a thin
   line between them. Only the block's outer corners are round.
8. **Icons for what's always there,** with a tooltip. Words for everything else.
9. **Empty pages say what to do,** in one dim line.
10. **One monospaced font** for everything, code or not.

## Pages

### Workspace

`workspace.png`

- **Title bar:** project badge and name, branch; then at the right Build, the target,
  Run, Debug, plugins, errors, Search, Settings.
- **Breadcrumbs:** `breadcrumbs.png`. Under the title bar, in its colour, the left edge
  in line with the panels: the project and the file with their icons, the folders
  without, dim `›` between. A part's list is a pop-up of rows 26 high, the open file in
  the accent colour, folders with a `›`; a folder opens its list beside.
- **Left strip:** side panels at the top, bottom panels at the bottom. The open one has a
  filled square behind it. **Right strip:** notifications and pinned plugins.
- **Status bar:** small dim text at the right, with no boxes. Green is on, orange is a
  problem.
- **Editor:** tabs, a thin line, the code. The caret, the current line and the code's
  colours are signed off and locked by a test:
  see [look and feel](2026-12-12-look-and-feel.md#editor-caret-and-current-line-signed-off-do-not-change).

### Side panels

`project.png`, `commit.png`, `structure.png`, `bookmarks.png`

- A header row: the panel's title in bold, or its tabs if it has more than one page
  (Commit, Stash), with icon buttons at the right and a thin line under it.
- Project, Structure and Bookmarks are lists that fill the rest. The selected row is
  tinted across its whole width.
- Commit has the files in bold-titled groups with tick boxes, and the message and its
  buttons fixed at the bottom.

### Bottom panels

`terminal.png`, `errors.png`, `git.png`, `debug.png`, `find-in-files.png`

- One row of tabs, each with a ×, then **+**. The selected tab is tinted, with no outline.
- A tool's own controls are the next row, then a thin line, then its content.

### Find

`find.png`. A bar above the code it searches.

### Command palette and Go to File

`palette.png`. The window behind goes darker. A field, then one line per result: icon,
name, where it's from in dim, shortcut at the right. One that can't run is dim, with the
reason in orange where the shortcut would be.

### Dialogs

Commit's Push, New Project, Clone, Rollback, "Save changes?" and the rest.

All drawn by `panels/dialog.rs`, so they stay alike.

- A card with 20 pt of room inside, rounded 12, a soft shadow; the window behind is dimmed.
- At the top, an icon in a tinted square beside a bold title that asks the question or
  names the job. The tint says what kind it is: accent for an ordinary job, orange for
  one to think about, red for one that loses something.
- Then what will happen, in plain text. Files and other lists sit in a darker well: each
  file with its icon, its name, and its folder dim after it.
- A dim note with an icon says what undoes it (⌘Z) or that nothing can.
- Then the fields, then a hairline across the card and the buttons at the right: Cancel,
  then the action last. The action is filled: accent with dark text, or red when it can't
  be undone. Don't Save sits apart at the far left.

### A client's question

`mcp-question.png`. A card at the top of the window that leaves the code in view. Bold:
who wants to do what. Then exactly what would change or run. Buttons at the right: Deny,
Always for this session, Allow.

### Welcome

`welcome.png`

- **Sidebar:** logo, name in bold, version in dim; Projects, Customize, Plugins; Settings
  at the foot.
- **Page:** a bold title with its buttons at the right, then search, then a section for
  each folder that holds projects. A project's row is its badge, name, path and branch,
  with a ⋮ menu at the right. A folder that's gone is dim and struck through.

### Settings

Every page of Settings has the same layout:

- **Sidebar:** search, then the pages, each with a coloured icon.
- **Title:** "Settings › Page" in bold. While searching, "Settings › “words”".
- **Sections,** as in principles 2 to 5. A page with one section doesn't name it.

#### Settings cards (signed off 2026-12-27, do not change)

Ackers signed off Settings › GitHub's look on 2026-12-27 as the style for every page of
Settings, now and in future. A new page, setting or section uses it as it is; it isn't
restyled to suit one page. The numbers are locked by `card_style_is_locked` in
`src/panels/settings_window/suggestions.rs`.

- **Card:** the group shade, 10 corners, no outline, 18 in from each side.
- **Row:** 12 above and below. The name at full brightness, its help in the help shade
  under it. The control flush right, centred on the words, 24 clear of them. A hairline
  between rows, none above the first.
- **On or off:** the 40 × 22 switch, never a tick box.
- **Under a switch:** set in 22 and greyed out while it's off.
- **Caption:** a section's name above its card in dim, small capitals, letters spaced 1.
- **Wide content** (a list, a notice): across the card under the row's words
  (`row_below`), never squeezed into the control column.
- **How:** `check`, `check_when`, `row` and `row_below` in `groups()`; a page drawn by
  hand uses `card`, `caption`, `Rows` and `toggle`, as Settings › GitHub does. The Plugin
  Editor (Settings › Plugins) keeps its own layout.

### Settings › Appearance

[Screenshot](screenshots/settings-appearance.png). The theme card contains management actions, file help, warnings and a live Go preview. The Colours card groups Interface and Code and status swatches with hex values and visible help. Reset to Default offers Undo. The Fonts card uses a wide description column, aligned font dropdowns and size steppers, and samples to the right of a divider. Its rows stack on narrow screens. The Spacing card shows the chosen values alongside live samples. The page scrolls vertically.

### Settings › Editor

`settings-editor.png`. Line height and tab width, then switches.

### Settings › Terminal

`settings-terminal.png`. The shell, then shell integration.

### Settings › Go, HTML & HTMX

`settings-go-html-htmx.png`. Two sections: Go, then HTML & HTMX.

### Settings › AI Profiles

`settings-ai-profiles.png`. Your profiles on the left, local ones first, then cloud; the
chosen one on the right: its name, what it runs on, that kind's own fields (On this Mac's
models tagged Completes code or Follows prompts; a cloud one's endpoint, key, model and
where code goes), then what uses it. Delete is greyed while something does.

### Settings › Code Suggestions

`settings-code-suggestions.png`. The advice to use a local model, always shown. Then the
orange warning about what's sent, until it's dismissed. Both stay above the switch that
turns suggestions on.

### Settings › AI Prompts

`settings-ai-prompts.png`. The prompts on the left, in menu order, AI Comments marked
built in; the chosen one on the right: title, description, prompt, what it works on, what
else is sent, and what happens to the answer. Below, what would be sent for the file in
front of you, then what is never sent.
`settings-ai-prompts-explain.png` is the same page with Explain chosen, its prompts split
between a profile on this Mac (Ollama) and a cloud one (Grok).

### Settings › MCP Server

`settings-mcp-server.png`. The switch and the port; how to connect with a command, then
with a URL, each line with a copy button; then what a client can see. The token is hidden
until you press Show.

### Settings › Plugins

`settings-plugins.png`. What a plugin is; your plugins, then the project's, each in a box
of its own; then the timeout.

### Settings › Version Control

`settings-version-control.png`. One section, Git.

### Settings › GitHub

`settings-github.png`. The GitHub integration switch, then what it covers, greyed out while
it's off: the Welcome badges, the Pull Requests panel and how often that checks again. Then
the GitHub CLI: a coloured dot with whether gh is found and signed in, its path, and that
ackyDevelop keeps no tokens of its own, with Check again.

### Settings › About

`settings-about.png`. A card with the app icon, the name and the version in dim beside it.
Then where settings and keys are kept. Then every open-source project built in, one line
each: its name, which opens its page, and its licence in the second column.

## Adding to it

- **A setting:** `check(…)` for on or off (a switch), `check_when(…)` for one that needs
  the setting above it on, `row(…)` for anything else, in `groups()` in
  `src/panels/settings_window.rs`. The card follows from that.
- **A page drawn by hand:** `card`, `caption`, `Rows` and `toggle` from
  `src/panels/settings_window/suggestions.rs`, as Settings › GitHub does.
- **A number:** a row in a table above and a line in `src/design.rs`. A test checks that
  the two match.
- **A page:** a section here, and a picture in `tests/gallery.rs`.
