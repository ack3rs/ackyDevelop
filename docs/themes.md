# Themes

A theme (#11) sets the look of the whole app: the palette colours,
the interface, panel, editor and terminal fonts, their sizes, and the spacing
between controls. Editing preferences such as tab width, line height and
wrapping are not part of a theme; they stay the same whichever theme you
use.

Themes live in `settings.toml`
(`~/Library/Application Support/ackyDevelop/settings.toml` on macOS,
`~/.config/ackydevelop/settings.toml` elsewhere), one `[themes."Name"]`
section each. `appearance.theme` names the one in use.

## Making your own

1. Open **Settings › Appearance**, choose a theme and press **Duplicate**.
   The copy ("Default copy") is chosen straight away. **Rename…** gives it
   a better name.
2. Change colours, fonts and spacing in Settings, or press **Open** beside the settings.toml explanation to open the file in a tab and edit the copy's section.
3. Save the file. ackyDevelop notices the change within a second and
   applies it; **Reload** does the same straight away.

The **Default** theme starts as the signed-off look. It is always there
and can't be renamed or deleted; to experiment, duplicate it rather than
changing it. **Reset to Default** restores the signed-off palette. **Undo** restores the previous colours until the next colour edit, theme change or reload. Each swatch opens a colour picker with an editable hex value and its own Default button. The live Go preview shows the palette as you edit it. Font and spacing rows show samples at the chosen values.

## A complete theme

Copy this into `settings.toml`, change the name and the values, and set
`appearance.theme` to the new name:

```toml
[appearance]
theme = "Night"

[themes.Night]
ui_font = "Hack"
ui_font_size = 13.0
panel_font = "Hack"
panel_font_size = 13.0
editor_font = "Menlo"
editor_font_size = 14.0
terminal_font = "Hack"
terminal_font_size = 13.0
item_spacing = [6.0, 4.0]
button_padding = [8.0, 3.0]

[themes.Night.palette]
text = "#FCFCFA"
background = "#1E2A38"
deleted = "#FF6188"
comments = "#A9DC76"
code_comments = "#858385"
functions = "#BFDF90"
attributes = "#B8B0F2"
variables = "#AB9DF2"
strings = "#FF66F0"
parameters = "#FC9867"
numbers = "#FFD866"
cyan = "#78DCE8"
project_text = "#9F9E9E"
window = "#17202A"
```

| Key | Meaning |
|---|---|
| `ui_font`, `ui_font_size` | Labels, tabs, buttons and menus inside the app. |
| `panel_font`, `panel_font_size` | Font family and text size (10–20 pt) in Project, Structure, Bookmarks, Commit, Git, Find, Debug, Errors and AI panels, including floating tool windows. Defaults to Hack at 13 pt. Older themes inherit their interface font family when first loaded. |
| `editor_font`, `editor_font_size` | The editor, diffs, consoles and other code. ⌘+ and ⌘− change only this size. |
| `terminal_font`, `terminal_font_size` | The terminal. A monospaced font keeps columns lined up. |
| `item_spacing` | Gap between controls, `[across, down]` in points. |
| `button_padding` | Space inside buttons, `[across, down]` in points. |
| `palette` | Fourteen `#RRGGBB` colours. Every other shade (sidebars, hover, selection, dim text) is worked out from them. |

The palette colours also have second jobs: **cyan** is the accent
(selection, active items), **comments** is green: Run, added files and
success (Settings calls it **Success**; it once coloured comments too).
**code_comments** colours comments in code, **functions** function and
method names (in Go, also a field read naming one of the project's
functions or methods, like `authController.Login`), and **attributes**
struct fields, literal keys and HTML attributes. In Go, reading a field
(`s.listenAddr`) stays in the text colour.
**variables** the project badge, **parameters** warnings, and **deleted**
errors. **numbers** colours numbers in YAML (themes saved before it get
the default yellow). **project_text** is only for file and folder names in the Project
panel; its default matches the dim text of the editor's start-up hints.
**window** is the window edge around the panels: the title bar,
breadcrumbs, tool strips and status bar (Settings calls it **Window
edge**). Themes saved before it keep the shade they had, a quarter darker
than their background. Near the project badge the edge takes on a soft
glow of the badge's colour; its strength and reach are in
[design.md](design.md) (`glow_strength` 0 turns it off).

## Fonts

In Settings, each font is a dropdown of every monospaced font installed on
the computer, with `Hack`, the font built into the app, first. A font
counts as monospaced when it says so or when its letters are all the same
width (Monaco and Courier don't say so). The list is read in the
background when Settings opens.

In `settings.toml` a font is a family name as the system knows it
(`"Menlo"`, `"JetBrains Mono"`) or a path to a `.ttf`, `.otf` or `.ttc`
file; a path shows in the dropdown as it is. `Hack` is the default and
the fallback for any character a font doesn't have.

## Mistakes

A bad value never loses the rest of your settings. A colour that isn't
`#RRGGBB`, a size that isn't a number or a font that isn't installed is
replaced by the default, and **Settings › Appearance** lists each problem in the theme card with an Open button
(as does a notification when the file is reloaded). A missing
`appearance.theme` falls back to Default. The next change you make in
Settings writes the corrected values back to the file.

## Older settings files

Files from before themes kept their colours in `[appearance.palette]` and
their sizes in `appearance.ui_font_size`, `editor.font_size` and
`terminal.font_size`. They load into the Default theme, so nothing
changes, and are written back in the new form.
