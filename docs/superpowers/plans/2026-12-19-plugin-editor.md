# Plugin Editor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the cramped plugin cards in Settings › Plugins with a TextMate-style Plugin Editor: a purple editor tab (and the Welcome screen's Plugins page) with a searchable list on the left and the selected plugin on the right, whose script gets the real code editor; scripts may start with `#!` to pick their interpreter.

**Architecture:** The tab is a special `Doc` in `EditorState`, like a Git diff tab (`Doc::is_diff`): `editor::show` draws the tab bar, then leaves the area to the caller, which draws `panels::plugin_editor` with the plugin lists. The page edits copies of the plugin lists and hands changes back as actions, so `show_workspace` keeps `&Settings`. `#!` scripts are written to a private temp file and executed directly; everything else still runs with `sh -c`.

**Tech Stack:** Rust, egui/eframe, egui-phosphor icons, tree-sitter (adds `tree-sitter-bash`, `tree-sitter-python`), serde/toml.

**Spec:** the approved mockup https://claude.ai/artifact/6j9wev8UQJwuK6gsXcthJX (boards "Plugin Editor tab" and "Details and states"), the PDF `ackyDevelop-plugin-editor.pdf` (pages 1, 2 and 4 only), and the owner's decisions of 2026-12-19: a tab in the editor area coloured so it isn't taken for a file; `#!` picks the interpreter (any interpreter); no `$LANGUAGE` or `$COLUMN`; no test console. GitHub issue: see the commit that adds this plan.

## Global Constraints

- The execution contract is unchanged: project working directory; `$FILE`, `$PROJECT`, `$LINE`, `$SELECTION` (≤ 64 KB) and the selection on stdin; stdout replaces the target; failure changes nothing; one undo step; the global Plugin timeout (30 s default) and Stop.
- No `$LANGUAGE`, no `$COLUMN`, no test console.
- Project plugins stay off until approved; editing one in an unapproved file does not approve it; `save_project` still refuses a script that sets a secret.
- Keys never go in `.acky/` (memory rule); never bounce the Dock icon.
- Colours come from `theme::c()` only (no hex in code): tab and Variables use `purple`; selection fills `accent_fill`; Enabled switch `green`; interpreter badge green tint, red when not found; approval banner `orange`.
- Copy in British English, sentence case, as in the mockup.
- Existing `settings.toml` and `.acky/plugins.toml` files load unchanged; `enabled = true` is never written (only `enabled = false`).

## Review Focus

1. A project's `.acky/plugins.toml` changes on disk (a pull) while its plugin is open: the script editor must show the new text, not write the old text back. → Task 5 test `the_open_script_follows_the_file_changing_on_disk`.
2. Deleting, or a search hiding, the selected plugin: the selection moves to a neighbour (or none) instead of panicking or editing the wrong plugin. → Task 4 test `deleting_the_selected_plugin_selects_its_neighbour`.
3. A `#!` line with `env -S` and arguments, CRLF line endings, or trailing spaces: the interpreter is still named and found. → Task 2 test `interpreters_are_read_from_awkward_lines`.
4. Two plugins with the same name, or an empty name: both listed, both editable, the duplicate warned about as today. → Task 4 test `plugins_with_the_same_name_are_both_editable`.
5. The Welcome screen (no project): the Plugins page edits your plugins only, and nothing tries to read a project. → Task 6 test `the_welcome_screen_edits_your_plugins`.

---

### Task 1: Plugins can be switched off

**Files:**
- Modify: `src/plugins.rs` (field, `Default`), `src/plugin_host.rs` (availability, on-save, tool strip)
- Test: `src/plugins.rs` tests, `src/app_tests.rs`

**Interfaces:**
- Produces: `Plugin.enabled: bool` (serde default `true`, skipped when `true`); `Plugin::default().enabled == true`.

- [ ] **Step 1: Write the failing tests**

```rust
// src/plugins.rs
#[test]
fn plugins_are_on_unless_switched_off() {
    let old: ProjectFile = toml::from_str("[[plugins]]\nname = \"a\"\ncommand = \"cat\"\n").unwrap();
    assert!(old.plugins[0].enabled);
    assert!(Plugin::default().enabled);
    let on = toml::to_string(&ProjectFile { plugins: vec![Plugin { name: "a".into(), ..Plugin::default() }] }).unwrap();
    assert!(!on.contains("enabled"));
    let off = toml::to_string(&ProjectFile { plugins: vec![Plugin { enabled: false, ..Plugin::default() }] }).unwrap();
    assert!(off.contains("enabled = false"));
}
```

```rust
// src/app_tests.rs
#[test]
fn a_switched_off_plugin_does_not_run_and_says_why() {
    // A personal Selection plugin with enabled = false, text selected:
    // its menu row's reason is "Switched off in the Plugin Editor",
    // RunPlugin does nothing, it gets no tool strip button even if pinned,
    // and a File plugin switched off doesn't run on save.
}
```

- [ ] **Step 2: Run them to see them fail** — `cargo test --bin ackydevelop plugins_are_on_unless a_switched_off_plugin` → compile error, no field `enabled`.
- [ ] **Step 3: Implement** — add the field with `#[serde(default = "yes", skip_serializing_if = "is_yes")]`; replace `#[derive(Default)]` on `Plugin` with an `impl Default` that sets `enabled: true`; in `plugin_host.rs` the availability check returns `Err("Switched off in the Plugin Editor".into())` first; on-save and tool-strip filters skip `!enabled`. Update the "Not approved yet: review it in Settings › Plugins" message to "Not approved yet: review it in the Plugin Editor".
- [ ] **Step 4: Run them to see them pass**, then `cargo test` → all pass.
- [ ] **Step 5: Commit** — `git commit -m "Plugins: an Enabled switch, on by default (plugin editor)"`

### Task 2: `#!` picks the interpreter

**Files:**
- Modify: `src/plugins.rs`
- Test: `src/plugins.rs` tests

**Interfaces:**
- Produces:
  - `pub struct Interpreter { pub program: String, pub label: String, pub path: Option<PathBuf>, pub lang: crate::highlight::Lang }`
  - `pub fn interpreter(script: &str) -> Interpreter` — no `#!`: program `"sh"`, label `"sh"`, path `/bin/sh`; `#!/bin/bash` → `"bash"`/`"Bash"`; `#!/usr/bin/env python3` → `"python3"`/`"Python 3"`; `node` → `"Node"`; `zsh` → `"Zsh"`; `ruby` → `"Ruby"`; `perl` → `"Perl"`; others: the program name. `path` is the absolute path if it's an executable file, or for `env` the first match in `crate::lsp::child_path()`; `None` = not found. `lang`: sh/bash/zsh → `Lang::Shell`; python* → `Lang::Python`; node → `Lang::JavaScript`; else `Lang::Plain` (the two new `Lang`s come in Task 3; until then map to `Plain`).
- Consumes: `crate::lsp::child_path()`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn interpreters_come_from_the_first_line() {
    assert_eq!(interpreter("cat").label, "sh");
    assert_eq!(interpreter("#!/bin/bash\ncat").label, "Bash");
    assert_eq!(interpreter("#!/usr/bin/env python3\nimport sys").label, "Python 3");
    assert!(interpreter("#!/bin/sh\n").path.is_some());
    assert!(interpreter("#!/usr/bin/env no-such-interpreter-acky\n").path.is_none());
}

#[test]
fn interpreters_are_read_from_awkward_lines() {
    assert_eq!(interpreter("#!/usr/bin/env -S python3 -u\r\nx").program, "python3");
    assert_eq!(interpreter("#!  /bin/bash   \n").program, "bash");
    assert_eq!(interpreter("#!/bin/bash -e\n").program, "bash");
}

#[test]
fn a_hash_bang_script_runs_with_its_interpreter() {
    // `#!/bin/bash` script using a bash-only feature ([[ ]]) with stdin "a":
    // stdout "yes". And a `#!/usr/bin/env no-such-…` script: Err naming
    // the interpreter ("no-such-… isn't installed").
}
```

- [ ] **Step 2: Run them to see them fail** — `cargo test --bin ackydevelop interpreter hash_bang` → compile errors.
- [ ] **Step 3: Implement** `interpreter` and, in `execute`, when the command starts with `#!`: write it to a `tempfile::NamedTempFile` (mode 0700, kept until the child exits) and `Command::new(file path)`; fail early with `"{program} isn't installed (not on your PATH)"` when `interpreter(..).path` is `None`. Both kinds of run get `PATH = crate::lsp::child_path()` so Homebrew tools are found from a Dock-started app. `availability` (Task 1's check) also returns that error before a run, so the menu greys it out.
- [ ] **Step 4: Run them to see them pass**, then `cargo test`.
- [ ] **Step 5: Commit** — `git commit -m "Plugins: a #! line picks the interpreter (plugin editor)"`

### Task 3: Shell and Python colouring

**Files:**
- Modify: `Cargo.toml` (`tree-sitter-bash`, `tree-sitter-python`, versions compatible with `tree-sitter 0.27` as the other grammars), `src/highlight.rs`, `src/plugins.rs` (map to the new `Lang`s), `docs/third-party-licences.md` (via `make acknowledgements` if that's how it's generated)
- Test: `src/highlight.rs` tests

**Interfaces:**
- Produces: `Lang::Shell`, `Lang::Python`; `Lang::from_path` gives them for `.sh .bash .zsh` / `.py`.

- [ ] **Step 1: Write the failing test** `shell_and_python_are_coloured`: highlighting `if [ -n "$x" ]; then echo hi; fi` as `Lang::Shell` gives `if` the keyword colour and `"$x"` the string colour; `def f():\n    return "a"` as `Lang::Python` colours `def` and `"a"`; `Lang::from_path("x.sh") == Lang::Shell`.
- [ ] **Step 2: Run it to see it fail.**
- [ ] **Step 3: Implement** with each crate's highlights query, as the CSS and Go configs are built.
- [ ] **Step 4: Run it to see it pass**, then `cargo test` and `make lint`.
- [ ] **Step 5: Commit** — `git commit -m "Syntax colouring for shell scripts and Python (plugin editor)"`

### Task 4: The Plugin Editor page

**Files:**
- Create: `src/panels/plugin_editor.rs` (state, list, header, properties)
- Modify: `src/panels/mod.rs`; move `taken` from `plugin_settings.rs` here (with its test)
- Test: in `src/panels/plugin_editor.rs` (pure logic) and `src/app_tests.rs` (UI, Task 5 wires it)

**Interfaces:**
- Produces:
  - `pub struct PluginEditor { pub selected: Option<Pick>, pub query: String, … }` with `Default`; `#[derive(Clone, Copy, PartialEq, Eq)] pub struct Pick { pub project: bool, pub index: usize }`
  - `pub struct ProjectSide<'a> { pub name: &'a str, pub plugins: &'a mut Vec<Plugin>, pub approved: bool, pub error: Option<&'a str> }` (replaces `plugin_settings::ProjectPlugins`)
  - `pub enum Ask { ApproveProject, Import }`
  - `pub fn show(ui: &mut Ui, state: &mut PluginEditor, mine: &mut Vec<Plugin>, project: Option<ProjectSide>, vars: &Vars) -> Vec<Ask>` (`Vars` comes in Task 5; take `&Vars` now with a stub struct)
  - `pub fn tile_colour(name: &str) -> Color32` — `theme::c().badges()` by byte sum, as `Project::badge_colour`.
  - `fn after_delete(len_before: usize, deleted: usize) -> Option<usize>`.

Layout, from the mockup's "Plugin Editor tab" board:
- **List column** (296 px, a shade darker than the page, hairline on its right): search field "Search plugins" (filters by name, case-insensitive); group "Yours · settings.toml · n"; group "<project> · .acky/plugins.toml · n" with an orange "Review" note while unapproved. Rows 42 px: 26 px tile (`tile_colour`, the plugin icon glyph in `window_bg`; dashed outline, no fill, while unapproved; faded at 50% when switched off), the name, a dim line "File · *.go · on save" / "Selection · ⌘⌥J". Selected row `accent_fill`. Bottom toolbar: + (menu: New plugin in Yours / in <project>, and the examples), Duplicate, Delete, ⋯ (Import from a file…, Move to <project> / Move to yours); right-aligned "n plugins".
- **Header:** 52 px tile (click: the existing icon picker, `plugin_icons::picker`), the name as a 22 px editable title, a dim line "Yours · in settings.toml, for every project" / "<project> · in .acky/plugins.toml, shared with the project", and an Enabled switch (green) on the right. Unapproved project plugin: the orange approval banner from the mockup's board 3, with "Approve these plugins" → `Ask::ApproveProject`.
- **Properties card** (two columns): Runs on (segmented File | Selection), Shortcut (keycaps; click to record, as today, with the clash warning from `taken`), Only for (pattern chips with × and a dashed +), Run on save (disabled for Selection plugins, with that as its tooltip) and Tool strip button switches.
- Empty state (no plugins at all): the right side says "No plugins yet" with New plugin and Add an example buttons.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn deleting_the_selected_plugin_selects_its_neighbour() {
    assert_eq!(after_delete(3, 2), Some(1));
    assert_eq!(after_delete(3, 0), Some(0));
    assert_eq!(after_delete(1, 0), None);
}

#[test]
fn tiles_are_coloured_by_name() {
    assert_eq!(tile_colour("gofmt"), tile_colour("gofmt"));
}

#[test]
fn plugins_with_the_same_name_are_both_editable() {
    // `rows(&mine, None, "")` lists both "Tidy" entries with distinct Picks.
}
```

- [ ] **Step 2: Run them to see them fail.**
- [ ] **Step 3: Implement** the page as laid out above. Edits apply in place to `mine` / `project.plugins` (the caller decides what to save). Import reads a file of the `.acky/plugins.toml` shape (`[[plugins]]`) chosen with the same file dialog the app uses for folders, and appends its plugins to Yours (unique names: "Tidy 2").
- [ ] **Step 4: Run them to see them pass.**
- [ ] **Step 5: Commit** — `git commit -m "Plugin Editor: the list, header and properties (plugin editor)"`

### Task 5: The script, Variables, and the tab

**Files:**
- Modify: `src/panels/plugin_editor.rs` (script panel), `src/panels/editor.rs` (the tab), `src/app.rs` (actions, wiring), `src/commands.rs` + `src/menu.rs` (command), `src/panels/title_bar.rs` (⋮ menu item), `src/session.rs` (remembered)
- Test: `src/app_tests.rs`

**Interfaces:**
- Consumes: Task 2 `interpreter`, Task 4 `show`.
- Produces:
  - `pub struct Vars { pub file: Option<PathBuf>, pub project: Option<PathBuf>, pub line: usize, pub selection: String }` — from the file tab used last (`EditorState::last_file: Option<u64>`, updated when a file tab is active).
  - `Doc::is_plugin_editor(&self) -> bool`; `EditorState::open_plugin_editor(&mut self)` (selects the existing one, else adds it); `editor::show` returns `Some(EditorAction::PluginEditor)` with the area left empty when that tab is active.
  - `Cmd::PluginEditor`, id `"plugins.editor"`, title `"Plugin Editor…"`, no shortcut, in the Run menu; `Action::PluginSettings` renamed `Action::PluginEditor`.
  - `Session.plugin_editor: bool` (serde default false).

The script panel (mockup): rounded frame; a 40 px header "Script", the interpreter badge (green pill with a dot and `label`; red "<program> not found" when `path` is None; grey "sh" with no `#!`), a dim "from #! · <the line>", then **$ Variables** and maximise (hides the header and properties; Esc or the button restores). The body is `crate::editor::view::show` on an `EditorCore` kept in `PluginEditor` for the selected plugin, coloured by `interpreter(..).lang`. The footer: "Ln a, Col b", UTF-8, LF, the language, then "Saved" in green (changes save as you type) and, dim, "Selection on stdin · output replaces it · one undo step" or "Edits $FILE · one undo step". The script fills the rest of the height.

The Variables popover (mockup board 2): `$FILE`, `$PROJECT`, `$LINE`, `$SELECTION` in purple, what each is, and its current value from `Vars` (dim, one line, cut with …); a click inserts the name at the script's caret.

The tab (mockup board 1): `accent_fill` is replaced by a purple tint (`mix(island_bg, purple, 0.15)` via a new `Colours::plugin_tab_fill`) with a 2 px purple top edge; icon `PUZZLE_PIECE` in purple; title "Plugin Editor"; no unsaved dot; hover text "Your plugins and the project's"; never part of Save All, the Errors list or `active_doc` (as diffs).

- [ ] **Step 1: Write the failing tests** (app_tests)

```rust
#[test]
fn the_plugin_editor_opens_as_a_tab_of_its_own() {
    // Command plugins.editor: a tab titled "Plugin Editor" is active,
    // `is_plugin_editor()`, and running it again doesn't add a second.
    // The ⋮ menu's "Plugin Editor…" does the same. Closing it with ⌘W works.
}

#[test]
fn typing_in_the_script_changes_the_plugin() {
    // Open the editor on a personal plugin, type into the script:
    // settings.plugins[0].command has the new text (and is saved).
}

#[test]
fn the_open_script_follows_the_file_changing_on_disk() {
    // An approved project plugin open in the editor; rewrite
    // .acky/plugins.toml with a new command; after the file check the
    // script shows the new command and the file keeps it.
}

#[test]
fn a_variable_is_inserted_at_the_caret() {
    // Click "$ Variables", then "$FILE": the script contains "$FILE".
}

#[test]
fn the_plugin_editor_tab_is_remembered() {
    // Session round trip: reopening the project reopens the tab.
}
```

- [ ] **Step 2: Run them to see them fail.**
- [ ] **Step 3: Implement.** In `show_workspace`, on `EditorAction::PluginEditor`, draw `plugin_editor::show` with a clone of `settings.plugins` and `&mut ws.plugins.project`; push `Action::SetMyPlugins(Vec<Plugin>)` when the clone changed, and `Action::ApprovePlugins` / `Action::ImportPlugins` for the asks. The script's `EditorCore` is rebuilt whenever the selected plugin's `command` differs from the core's text without the core having changed (that's Review Focus 1).
- [ ] **Step 4: Run them to see them pass**, then `cargo test` and `make lint`.
- [ ] **Step 5: Commit** — `git commit -m "Plugin Editor: a purple tab with the script in the code editor, and Variables (plugin editor)"`

### Task 6: Settings and the Welcome screen

**Files:**
- Modify: `src/panels/plugin_settings.rs` (shrinks), `src/panels/settings_window.rs`, `src/panels/welcome.rs`, `src/app.rs`
- Test: `src/app_tests.rs`, `src/float_tests.rs` (the `Action::PluginSettings` use)

**Interfaces:**
- Consumes: Task 4 `show`, Task 5 `Action::PluginEditor`.

Settings › Plugins keeps its first paragraph, the Plugin timeout row, and a button "Open Plugin Editor" (→ `Action::PluginEditor`, closing Settings). On the Welcome screen, the Plugins entry in the sidebar shows the Plugin Editor page in the main area, with Yours only (no project side).

- [ ] **Step 1: Write the failing tests** `settings_plugins_opens_the_plugin_editor` (click "Open Plugin Editor" in a workspace: the tab is active, Settings closed) and `the_welcome_screen_edits_your_plugins` (Welcome › Plugins shows "Search plugins" and "Yours"; adding a plugin there lands in `settings.plugins`; no project group).
- [ ] **Step 2: Run them to see them fail.**
- [ ] **Step 3: Implement.** Remove the card code from `plugin_settings.rs`; update `float_tests.rs` and the app test that looked for "Plugin Settings…".
- [ ] **Step 4: Run them to see them pass**, then `cargo test` and `make lint`.
- [ ] **Step 5: Commit** — `git commit -m "Settings and the Welcome screen open the Plugin Editor (plugin editor)"`

### Task 7: Docs and pictures

**Files:**
- Modify: `docs/README.md` (the Plugins section), `tests/gallery.rs` (a "plugin-editor" shot), `tests/readme.rs` (a still for the README), `README.md`

- [ ] **Step 1:** Rewrite the guide's Plugins section for the editor: where it opens, the list, Enabled, `#!` (any interpreter; without one, `sh -c`; PATH includes Homebrew), Variables, approval. Remove `$LANGUAGE`/`$COLUMN` nowhere (they never existed).
- [ ] **Step 2:** Add the gallery shot and a README still (`docs/screenshots/plugin-editor.png`) with two personal plugins (one Python `#!`) and look at both pictures.
- [ ] **Step 3:** `make gallery && make screenshots`, check no personal details appear, then commit — `git commit -m "Plugin Editor: the guide and pictures (plugin editor)"`

## Final checks

- `cargo test` → all pass; `make lint` → clean.
- Open the gallery picture of the editor next to the mockup: list, header, properties card, script frame and tab colours match.
