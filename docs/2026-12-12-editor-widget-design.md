# Custom editor widget: design (issue #2, F3 step 3)

**Status: complete (issue #2 closed).** This custom editor is the only
editor; egui's `TextEdit` was retired in phase 6. Below, "preview" and
"standard editor" describe the migration period, when both existed.

## Why

egui's `TextEdit`, used before this work, couldn't do the following; the
custom editor takes control of drawing and input to address them.

| Need | Why `TextEdit` can't |
|---|---|
| Current-line highlight | No hook to paint behind a line |
| Tab width, insert spaces | Draws tabs its own way; always inserts `\t` |
| Line numbers with wrapping | Doesn't expose where lines wrap, so numbers drift (default editor hides its gutter) |
| Completion popup (F5) | No cursor screen position, can't take over ↑/↓/Enter/Esc |
| Squiggles, git gutter, folding, multi-cursor (F5/F6) | We don't own the drawing |
| Big files | Lays out the whole text every change |

## Goals

1. Feature parity with today's editing first, so nothing gets worse when it
   is switched on.
2. Then the things above, in the order the features need them.
3. Logic (text, cursors, edits, undo) testable without a window.
4. Only draw what's on screen; typing stays instant in a 10k-line file.

Out of scope for now: split views, minimap, macros, vim mode, right-to-left
text.

## Architecture

The editor lives in `src/editor/`, separate from its host panel.

```
src/editor/
  mod.rs        EditorCore commands and per-tab state
  buffer.rs     text storage (rope), edits, line/column ↔ offset
  selection.rs  cursors and selections, movement (char, word, line, page)
  history.rs    undo/redo with grouping
  layout.rs     visual rows: tab expansion, soft wrap, row ↔ position map
  syntax.rs     incremental trees, embedded languages and visible captures
  completion.rs provider, sample suggestions and fragment replacement
  decorations.rs selected text matches and syntax error ranges
  view.rs       egui entry point, painting, keyboard, clipboard, IME and mouse
  view/popup.rs completion input, placement and painting
  tests.rs      editing commands, wrapping and headless egui interaction
```

`src/panels/editor.rs` keeps tabs, bars, prompts and file operations.
`Doc.text` is still the source for saves and disk comparisons. The host updates this copy from the rope after edits.

### Data flow per frame

1. Measure the font and viewport. Subtract gutter and padding to find
   the available width in cells.
2. Update the row map. Give the completion list first use of its keys.
   Apply editing commands through `EditorCore` and
   refresh the map after edits so later commands see the new positions.
3. Hit-test pointer input against the same rows used to paint the text.
   Update syntax spans when the buffer, language or visible byte range changes.
4. Draw visible rows with decorations, the caret, the gutter and finally
   the completion list. Report the caret rectangle
   to egui. Copy changed text into `Doc.text` and return the logical line
   and column to the status bar.

### Text storage: a rope

`ropey` (a rope of UTF-8 text with a line index): edits and line lookups in
O(log n), cheap clones for undo snapshots, and char/byte/line conversions
built in. A `Vec<String>` of lines is simpler but makes multi-line edits,
undo and tree-sitter byte offsets fiddly. Positions are stored as char
offsets; tree-sitter gets byte offsets and (row, column) points converted
by the rope.

The core records the history position at the last save. The host still
compares the document with its saved text to determine the tab's dirty flag.

### Selections

Each selection has an anchor and a head, both character offsets. The head
also records which side of a soft break to use. Clicking the end of a row
and clicking the start of its continuation address the same file offset.
The caret stays on the clicked row.

↑/↓ and Page Up/Down move by visual rows and keep a preferred cell column
through shorter rows. Home/End and ⌘←/→ use the current row. ⌘↑/↓ still
reach document edges. Shift extends a selection, ⌥-click adds a cursor,
double-click selects a word and triple-click selects the whole file line.

### Undo

Each command becomes an edit with the selections before and after.
Consecutive typing within ~1 s and inside a word merges into one step;
paste, delete-line and cursor jumps start a new one. ⌘Z / ⇧⌘Z.

### Layout and wrapping

A logical line occupies one or more display rows. The editor prefers the
last fitting whitespace boundary and splits longer tokens between characters.
Tabs keep their stops in the logical line. Wide CJK characters and common
emoji take two cells. Empty lines still occupy one row.

`layout.rs` stores the row index, character offset and logical cell column
of each continuation. Binary searches map offsets to rows and rows to
file lines. The exact row count is the file line count plus the number of
soft breaks. No soft break enters the rope, clipboard, undo history or file.

The cache key combines the buffer version, tab width and optional width in
cells. A single edit recalculates breaks for affected lines and shifts
the remaining entries. Changes to the available columns or tab width,
multiple edits between layouts and disk reloads trigger a fresh scan.
Turning wrapping off clears the breaks and restores horizontal scrolling.

### Drawing

`egui::ScrollArea::show_viewport` supplies the visible rows. The painter
draws the current line band or selection, syntax-coloured text, cursors
and a pinned gutter. The first row of each logical line carries its number.
Text colour uses the original byte offset at the start of each row.
Wide glyphs can come from fallback fonts, so the next run starts at its
calculated cell. [Decorations](#decorations) use the same cell positions.

### Nesting guides (issue #51)

Settings › Editor has an optional **Show nesting guides** setting. When
enabled, draw subtle vertical lines at enclosing indentation columns beside
visible lines, following the GoLand reference in #51. Compute columns
after expanding tabs with the configured tab width. Align guides to visual
rows so guides stay inside leading whitespace when a line wraps. Keep them in the text area,
separate from line numbers and gutter lanes, and draw only visible rows.

Start with indentation-based guides. Do not infer language-specific scopes
or brace nesting. Test spaces and tabs, nested and blank lines, a caret
within a nested block, wrapping, scrolling and resizing. The setting
defaults off and applies immediately.

### Input

Handled from `ui.input(|i| i.events)` while the editor has focus:
`Event::Text` inserts, `Event::Key` maps to commands, `Event::Copy`,
`Event::Cut` and `Event::Paste` use the clipboard, `Event::Ime` handles
committed text. With the completion list closed, Tab inserts `\t` or
spaces per the setting and Enter keeps the current line's indentation.
⇧Tab outdents. Keys the app
owns (⌘S, ⌘W, ⌘O…) are consumed before the editor sees them.

The widget reports its cursor rectangle to egui (`IMEOutput`) so the
OS puts the IME candidate window in the right place.

### Syntax colouring (phase 4)

Each editor tab keeps a Tree-sitter parser, query cursor and document
tree. The first parse reads UTF-8 chunks from the rope. Before each
mutation, `EditorCore::apply_edit` converts the old character range and
replacement into an `InputEdit`. Byte offsets and byte columns account
for multibyte text. Only LF advances the parser's row. Each tree receives
every edit in transaction order, including the inverses applied by undo.

At draw time, the parser reuses the edited tree. The view converts the
first and last visible rows to a byte range for `QueryCursor`. Scrolling
and rewrapping can change that range without invalidating the tree.
The cache stores capture indices so palette changes require no parse.
Nested captures temporarily override their parents. A clipped string
or comment keeps its colour even when its opening delimiter is offscreen.

HTML injection captures identify visible `<script>` and `<style>` bodies.
Each gets a JavaScript or CSS tree with an included range in document
coordinates. After edits the editor reuses matching language and range
pairs and discards stale trees. A reload or language change resets the
document tree. Plain text and buffers over 2 MiB bypass highlighting.
Go template actions overlay HTML. Markdown uses a block tree with visible
inline trees for paragraphs and headings. YAML and TOML use one tree per
document. Env scans complete visible lines and clips colour ranges to
display rows. See [syntax colouring](architecture.md#syntax-colouring).

### Completion (phase 5)

```rust
pub trait CompletionProvider {
    fn complete(&self, text: &Rope, offset: usize, lang: Lang) -> Option<Suggestions>;
}
```

`Suggestions` holds a replacement range in rope characters and items with
insertion text, a kind and an optional signature. The range must end at the caret. The `Local` sample
provider uses case-sensitive prefix matching. It offers Go and JavaScript
keywords, selected built-ins, a few `fmt.` functions, HTML tags and CSS
properties. All languages, including plain text, can suggest nearby words
from the same file. The scan covers up to 50 lines and 4,096 characters
either side of the caret. The provider skips the token being edited,
removes duplicates and returns up to 64 items. The file language controls
suggestions. The project index and gopls supply ranked Go completions (#13, #22). See the [user guide](README.md#completions-and-highlights) for matching and scope.

For imported Go packages, typing a dot requests the full package member
list from the workspace's Go documentation worker. It shares the popup,
fragment replacement and undo path. See [Completions and highlights](README.md#completions-and-highlights).

With a single caret and no selection, typing two characters opens the local list
when there are matches. Ctrl+Space can request suggestions with an empty
prefix. Typing and Backspace filter an open list. The list follows the
caret's visual row and flips above it near the bottom of the viewport.
↑ and ↓ cycle through the items. Esc dismisses the list. Moving the caret,
switching tabs, clicking elsewhere or losing focus also closes it.

Enter, Tab and a mouse click all use the same acceptance path. The editor
checks the language, buffer version and caret again. A single undoable
edit replaces the fragment immediately before the caret and preserves
any suffix. Undo restores the typed fragment and the original caret.

### Decorations

Selecting up to 256 characters on one line outlines other visible literal
matches, including partial matches across wrapped rows. Empty, whitespace,
multiline and multiple selections skip this search.

The syntax cache walks branches with parser errors in the visible byte
range of each tree, including CSS and JavaScript embedded in HTML. It
converts errors and missing tokens to character ranges. The painter splits
underlines at row boundaries and gives a missing token one cell on the
caret side of a soft break. These marks share the syntax size and language
limits. Neither kind of decoration changes text or undo history.

## Settings

The editor reads `editor.font_size`, `editor.tab_width`,
`editor.insert_spaces` and `editor.wrap_lines` (Settings › Editor). The
`editor.new_editor` preview switch was removed in phase 6; old settings
files that still contain it load fine.

## Progress

1. **Complete — editing core** (0add7d8). Rope, selection, movement and undo.
2. **Complete — interactive preview** (fdbcbe8). Visible text, gutter,
   current line, tab settings, auto-indent, multi-cursor input and clipboard.
3. **Complete — soft wrapping** (2026-12-12). Line numbers, caret,
   selections, scrolling and navigation follow the wrapped rows.
4. **Complete — incremental syntax** (2026-12-12). The preview highlights
   visible rows using retained document and embedded trees.
5. **Complete — completion popup and decorations** (2026-12-12). Local
   suggestions, keyboard and mouse acceptance, selection matches and
   parser error underlines are available in the preview.
6. **Complete — migration** (2026-12-12). #18 closed; #5 automated with
   whole-app tests (saves, prompts, external reloads, and unsaved edits
   surviving a switch between editors, checked before the switch was
   removed). egui's `TextEdit` path, its gutter and highlight cache, and
   the `editor.new_editor` setting are gone; every tab uses this editor.
   Issue #2 is closed.

## Verification

Run `make check`. Tests compare incremental wrapping with a fresh layout
across edits and undo. The headless egui test draws a narrow editor, clicks
a continuation, moves down, widens the viewport and toggles wrapping off.

For a visual check, open a Go file with a long comment, a quoted string
and an unbroken token. Select across a soft break with Shift+↓ and resize
the window. Verify that the same text stays selected, the file position
stays fixed, the colours continue and each line has one number.

For syntax changes, run `cargo test editor::syntax` and `cargo test preview_queries`.
The tests compare each visible byte's capture with a fresh whole-file
parse (`highlight::spans`), check subtree reuse and exercise scrolling, reloads, language
changes, multi-cursor editing, undo and redo. In the app, scroll to a
script and style block in HTML, comment out a JavaScript call, change a
CSS colour and undo each edit. Check the adjoining HTML and both blocks.

Run `cargo test completion`, `cargo test popup` and `cargo test decorations`
for provider, history, input, placement and range tests. In a Go file,
type `Pr` between `fmt.` and `(message)`. Choose `Println` with ↓ twice and
Enter, then undo. Press Ctrl+Space and Esc to dismiss without editing.
Reopen, move to `Printf` and press Tab. Verify that `(message)` survives.
Select `message` to see its other occurrences. Delete the closing parenthesis
to see the underline and undo to clear it.

## Remaining risks

- Issue #18: IME composition and screen-reader support are implemented
  (`view/composition.rs`, `view/a11y.rs`) and covered by headless tests.
  Composition text lives only in the view and is drawn inline at the caret
  (text after it shifts right; thin underline, thick under the active
  part); keys and text go to the IME while composing; leaving the editor
  drops it and asks the OS to cancel. AccessKit gets a multi-line text
  input with one text run per visual row (up to 3,000 rows around the
  caret), the selection, and "replace selected text". VoiceOver can also move
  the caret and select (`SetTextSelection`). Still to do: the manual
  VoiceOver and Japanese-input checks, now part of #5.
- Issue #5 tracks the remaining hands-on checks (accents, Japanese input,
  the emoji picker, VoiceOver, native dialogs). Most of #5 is automated in
  `src/app_tests.rs`.
