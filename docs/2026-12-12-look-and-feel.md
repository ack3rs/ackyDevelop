# ackyDevelop look and feel

> Since #74 (2026-12-15) the layout, text and spacing of every page are in
> [design.md](design.md), which the app is built from. This file keeps the
> details of the editor, its locked look, the palette and the app icon.

Reference: Ackers' screenshot of 2026-12-12 (a modern JetBrains-style IDE
window). The original rounded "islands" with gaps were replaced the same
day by flush panels in the Settings style (see Principles); the ASCII
sketch below still labels areas "island" for where they sit.

## Window structure

```
┌──────────────────────────────────────────────────────────────────────┐
│ ● ● ●  [SA] project ⌄   ⑂ main ⌄           🔨  run cfg ⌄ ▶ 🐞 ⋮  🔍 ⚙ │ title bar (unified, 40px)
├──┬───────────────┬───────────────────────────────────────────────┬──┤
│📁│ Panel header  │                                               │🔔│
│⊶ │               │        Search Everywhere   ⇧⇧                 │✦ │
│▤ │  side panel   │        Project             ⌘1                 │  │
│🔖│   (island)    │        Go to File          ⇧⌘O    editor      │  │
│… │               │        Recent Files        ⌘E     (island)    │  │
│  ├───────────────┴───────────────────────────────────────────────┤  │
│>_│ Terminal  [Local ×] + ⌄                                       │  │
│⚠ │  bottom panel (island)                                        │  │
│⑂ │                                                               │  │
├──┴───────────────────────────────────────────────────────────────┴──┤
│                                                       status items  │ status bar (24px)
└──────────────────────────────────────────────────────────────────────┘
```

- **Title bar:** the macOS title bar is merged into the window (traffic
  lights drawn by the OS, content starts after them). Left: project badge
  (two coloured initials) and name with a ⌄, then the git branch with a ⌄.
  Right: build, make ⌄, Run (green), Debug, more ⋮, then Search
  and Settings. Dragging empty title bar space moves the window.
- **Left tool strip (40px):** top group switches the side panel (Project,
  Commit, Structure, Bookmarks, More). Bottom group toggles bottom panels
  (Terminal, Problems, Git). The active one has a filled rounded square
  behind it. Clicking the active one again hides its panel.
- **Right tool strip (40px):** Notifications, AI assistant, and similar.
- **Editor:** tabs across the top when files are open; otherwise the
  centred hint list.
- **Bottom panel:** header "Terminal" (or the panel's name), pill tabs for
  sessions with ×, then + and ⌄.
- **Status bar:** no island; right-aligned small items (cursor position,
  encoding, mode).

## Project menus (#32)

Right-clicking a row highlights the target while the menu is open.
Folders start with a **New** submenu. Group path and clipboard actions
separately from rename and removal. Use the tree's indentation for the
inline name field, select the proposed name and show errors beside the
edit. The permanent deletion prompt shows the relative path and a red
confirmation action. Keep the pane background and editor styling unchanged.

## Workspace corners (#31)

The side panel, editor and bottom panel form one block inside the darker
chrome. Its **outer** corners are rounded with the island radius (8 pt)
where a pane meets the chrome: the side panel's top-left, the editor's
top-right and the bottom panel's bottom corners; with a panel hidden the
editor takes over those corners. Edges shared between panes stay square
(`theme::workspace_corners`). The window is cleared and painted with the
chrome colour first (`clear_color` and a background rect in
`AckyDevelop::frame`), so nothing dark shows behind the rounding.

## Editor

With Git blame enabled, reserve 22 character cells to the left of the line
numbers. Draw the short commit ID and author in dim text on the first
display row. Changed lines read “Uncommitted”.

With [wrapping enabled](README.md#wrap-long-lines), keep the line number
on the first display row and leave continuation numbers blank. All rows
start at the same text margin. Keep the gutter fixed, colour text across
breaks and highlight every row of the active file line when there is no
selection. The selection follows the text as the window or Project pane
changes width. Only a selected file newline adds a cell to the highlight.

When the first visible row starts inside a string or comment, keep its
colour through the closing delimiter. Embedded CSS and JavaScript retain
their own colours inside HTML.

Anchor the [completion list](README.md#completions-and-highlights) just
below the caret on its display row. Shift the list left to fit the editor
and flip it above the caret when there is more room there. Show up to seven
rows on the window background with a hairline border. Use the accent stripe
and fill for the active item. Go package rows show a kind icon and highlight
the matching letters, including non-adjacent fuzzy matches. Give the member name priority when space is tight.
The full signature is available on hover.

Outline other occurrences of selected text with a muted stroke and light
fill. Keep syntax colours readable over the fill. Draw parser errors with
a wavy underline in the palette's error colour. Split both marks at soft
breaks and keep them out of the gutter.

## Welcome screen

Layout: [design.md](design.md#welcome).

- Click a row, use Open (⌘O), or drop a folder on the window to open it.
- The list lives in `~/Library/Application Support/ackyDevelop/recent-projects.txt`.
- Project menu in the workspace title bar has Close Project, which returns
  here.

## App icon

Source (since 2026-12-12): `assets/ackyDevelop.icon`, Ackers' Icon Composer
document: the green alien artwork (its own copy of the SVG) on a black →
green gradient, with Liquid Glass, a neutral shadow and 30% translucency.
The older flat `assets/icon.svg` is kept for reference.

- `make app` compiles the `.icon` with Xcode's `actool` into the bundle's
  `Assets.car` (the layered Liquid Glass icon macOS 26 shows) plus an
  `ackyDevelop.icns` fallback for older macOS; `Info.plist` names both
  (`CFBundleIconName`, `CFBundleIconFile`). Without Xcode it falls back to a
  flat `.icns` from `icon-1024.png`.
- `make icons` re-renders `assets/icon-1024.png` and `assets/icon-256.png`
  from the `.icon` with Icon Composer's `ictool`. `icon-256.png` is built
  into the binary for the window/Dock icon during `cargo run` and the
  welcome screen (44 px in the sidebar, 128 px above "Welcome to
  ackyDevelop" when there are no recent projects). Run it after editing
  the `.icon`.

## Editor: caret and current line (signed off, do not change)

Ackers signed this look off on 2026-12-12 ("the cursor and highlighted line
is lovely"). The values live as named constants at the top of
`src/editor/view.rs` and in `Colours::from_palette`, and the test
`look_and_feel_is_locked` fails if any of them change. Ask before changing.

| Element | Look | Value (signed-off palette) |
|---|---|---|
| Caret | Solid bar, 2 pt wide, the font's text height (centred in the row), square corners, centred on the char edge | Accent = palette Cyan `#78DCE8` |
| Line height | Rows are 1.10 × the font's own line height by default (Settings › Editor › Line height, a scale from 1.00 to 2.00 in 0.05 steps); text, numbers and the caret are centred in the row | `editor.line_height = 1.1` |
| Caret timing | Solid for 0.5 s after typing or moving, then blinks: 0.5 s on, 0.5 s off; repaint every 250 ms while focused | — |
| Caret focus | Only drawn while the editor has focus; several cursors all drawn | — |
| Current-line band | Full visible width, full (spaced) row height, no rounding, behind the text; shown on every cursor's line, hidden while any selection is non-empty | `group_bg` = background mixed 4% toward text: `#353236` |
| Current line number | Gutter number on the caret's line in full text colour | `#FCFCFA` |
| Other line numbers | Dim text | `text_dim` = text mixed 45% toward background: `#9F9E9E` |
| Selection | Accent fill, corner radius 2; a selected line ending adds one cell | `accent_fill` = background mixed 15% toward Cyan: `#38454A` |
| Matching words | Boxes around other occurrences of the selected word: hover fill with a 1 pt dim outline, radius 2 | `#3E3B3E` fill, `#9F9E9E` outline |
| Editor background | Panel background | `#2D2A2E` |
| Gutter | Pinned left, same background as the editor, numbers right-aligned (1.5 cells of padding plus at least 3 digits from its left edge), then GoLand's lanes (#28, from Ackers' reference): run/breakpoints 0.3–2.0 cells after the numbers, fold chevrons 2.0–3.5, change markers 3.8–4.15, text from 4.6. `editor::view::Gutter` | — |
| Nesting guides | Optional subtle lines at enclosing indentation columns in the text area. Align with expanded tabs and stay within leading whitespace on wrapped rows. Off by default; Settings › Editor (#51). | Theme-derived dim colour |

Ackers' settings with this look: the default palette (below), editor and
terminal font 16 pt, line height 1.10, interface 13 pt, tab width 4, tabs not spaces, no
wrapping, new editor on.

## Colours

The palette from the features plan (F1), mapped to UI roles:

| Role                         | Colour    |
|------------------------------|-----------|
| Other sidebars / window chrome | `#222023` (background, darkened) |
| Project pane / editor / content | `#2D2A2E` |
| Hover / pressed fill         | `#3A363B` / `#423E43` |
| Hairline separators          | `#403E41` |
| Text                         | `#FCFCFA` |
| Dim text (hints, inactive)   | `#939293` |
| Accent (selection, active)   | `#78DCE8` (cyan) |
| Run / success                | `#A9DC76` |
| Debug / error / deleted      | `#FF6188` |
| Warning / parameters         | `#FC9867` |
| Project badge                | `#AB9DF2` |

## Out of scope for task 1

Real content behind the panels (file tree, git, terminal emulation, run
configurations). Task 1 builds the frame with placeholders in the right
places; the features plan fills them in.
