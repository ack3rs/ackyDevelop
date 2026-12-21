# AI Prompts Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the fixed "AI Comments" right-click item with an "AI ›" submenu of your own prompts, set up on a new Settings › AI Prompts page, with answers shown in an AI panel, replacing code, inserted below or copied.

**Architecture:** A new `src/ai_prompts.rs` holds the prompt model (stored in global settings as `[[ai.prompts]]`) and the pure logic: what is sent, the system prompt, the "Sent for" line. The editor's existing AI Comments job (`AiJob` in `src/editor/view.rs`) becomes the general prompt job; AI Comments is the built-in prompt whose answer mode is `Comments`, keeping `ai_comments::check`. Answers for the panel travel out through the existing `AiNote` channel to the app, which owns a new `BottomTool::Ai` panel.

**Tech Stack:** Rust, egui 0.38, serde/toml, the existing `crate::suggestions::ask` request path.

**Spec:** `docs/superpowers/specs/2026-12-21-ai-prompts-design.md` (designs: https://claude.ai/artifact/HwbDkhmPMq4jhaAuAPN6Tc)

## Global Constraints

- Prompts live only in global settings (settings.toml), never in `.acky/`.
- Everything sent (code, lines around, imports, whole file) goes through the suggestions secret check (`refuse`): never for `never_send` paths or `Lang::Env`, and refused when any sent line `sets_a_secret`. ("NEVER send a .env file".)
- Whole file capped at 200 KB: past that, refused with "The file is over 200 KB, too big to send".
- Imports: Go package + import block, JavaScript `import` lines, Python `import`/`from` lines; other languages send none.
- One prompt runs at a time per tab.
- Model, endpoint and key come from Code Suggestions (`settings.suggestions`).
- Menu copy: submenu "AI", last item "Edit AI Prompts…"; greyed reasons: "Turn on Code Suggestions in Settings to use AI", "Right-click inside a function", "Select some code first", "Already running a prompt in this tab".
- Settings copy, as in the design: "Works on": "Function at the click" / "Selection" / "Whole file"; "The answer": "Show it in the AI panel" / "Replace the code it was sent" / "Insert it below" / "Copy it to the clipboard".
- Never bounce the Dock icon. No Claude attribution in commits.

## Review Focus

1. settings.toml hand-edited with an unknown `works_on`/`answer` value, or a prompt missing fields: the rest of settings must still load (the prompt falls back to defaults), never reset the whole file. → Task 1 test `unknown_values_in_a_prompt_fall_back`.
2. Every prompt deleted, including AI Comments: the menu still shows "AI ›" with only "Edit AI Prompts…"; Settings' Reset on the list brings AI Comments back. → Task 3 test `with_no_prompts_the_ai_menu_still_offers_edit`.
3. The code is edited while a Replace or Insert-below answer is on its way: refused with a toast, nothing changed (unless the original text is found elsewhere, as AI Comments does). → Task 4 test `insert_below_is_refused_when_the_code_changed`.
4. A Replace/Insert answer wrapped in markdown fences: fences stripped before it goes in. → Task 4 test `fenced_answers_lose_their_fences`.
5. Settings open with no file in front of you: the "Sent for" line says "Open a file to see what would be sent". → Task 6 test `sent_for_line_without_a_file`.

---

### Task 1: Prompts in settings

**Files:**
- Create: `src/ai_prompts.rs` (declare `mod ai_prompts;` in `src/main.rs`)
- Modify: `src/settings.rs`

**Interfaces:**
- Produces:
  - `pub enum WorksOn { Function, Selection, File }` (serde lowercase: `"function"`, `"selection"`, `"file"`)
  - `pub enum Reply { Panel, Replace, Insert, Copy, Comments }` (serde lowercase; field name `answer` in TOML)
  - `pub struct Prompt { title: String, description: String, prompt: String, works_on: WorksOn, before: Option<u32>, after: Option<u32>, imports: bool, whole_file: bool, answer: Reply, builtin: bool }` — `before`/`after` `None` = unticked; all `pub`, `#[serde(default)]`, `Clone, PartialEq, Debug`.
  - `pub fn ai_comments() -> Prompt` — title "AI Comments", description "Comments the function, changing no code", prompt = `editor::ai_comments::SYSTEM_PROMPT`, `Function`, no extras, `Reply::Comments`, `builtin: true`.
  - `pub fn starters() -> Vec<Prompt>` — `[ai_comments()]` only (the design's Explain etc. are examples, not shipped).
  - `Settings.ai: Ai` with `pub struct Ai { pub prompts: Vec<Prompt> }`, default `starters()`. TOML `[[ai.prompts]]`.

- [ ] **Step 1: Write failing tests** in `src/ai_prompts.rs`:
  - `fresh_settings_have_ai_comments`: `Settings::default().ai.prompts == vec![ai_comments()]`.
  - `prompts_round_trip_through_toml`: a Settings with a second prompt (`title "Explain"`, `Selection`, `before Some(20)`, `imports true`, `Reply::Panel`) → `toml::to_string` contains `[[ai.prompts]]` and `works_on = "selection"`; parse back equal.
  - `unknown_values_in_a_prompt_fall_back`: `Settings::from_toml` (or whatever `load_from` uses) on text with `[editor]` setting a known non-default value and `[[ai.prompts]] title = "X" works_on = "nope" answer = "bogus"` → the editor value is kept, the prompt has title "X", `WorksOn::Function`, `Reply::Panel`.
- [ ] **Step 2: Run** `cargo test ai_prompts` → FAIL (module missing).
- [ ] **Step 3: Implement.** Unknown enum values: deserialize `WorksOn`/`Reply` through a `String` and map unknowns to the default (`Function`, `Panel`), so one bad value never fails the file. `Reply::Comments` is only honoured on a `builtin` prompt; elsewhere treat as `Panel`.
- [ ] **Step 4: Run** `cargo test ai_prompts` → PASS; `cargo test` all green.
- [ ] **Step 5: Commit** `git commit -m "AI prompts in settings, AI Comments the first (#29)"`

### Task 2: What a prompt sends

**Files:**
- Modify: `src/ai_prompts.rs`, `src/editor/inline.rs` (make `header` `pub(crate)`, add Python), `src/suggestions.rs` (`ask` takes `system: String`)

**Interfaces:**
- Consumes: `Prompt`, `WorksOn` (Task 1).
- Produces:
  - `pub struct Sent { pub range: Range<usize> /* chars */, pub code: String, pub user: serde_json::Value, pub system: String, pub all_text: String /* everything sent, for the secret check */, pub summary: String }`
  - `pub fn gather(p: &Prompt, buf: &Buffer, lang: Lang, path: &str, target: Range<usize>) -> Result<Sent, String>` — `target` is the function, selection or `0..len` the caller chose by `works_on`.
  - `pub fn system_for(p: &Prompt) -> String` — `p.prompt` + "\n\n" + fixed text: "The user message is JSON: language, path, and code (what to work on), with before, after, imports or file when sent. " + for Replace/Insert: "Return only code, no explanation and no markdown fences." For Comments: `p.prompt` alone.
  - `pub fn strip_fences(answer: &str) -> String`
  - `crate::editor::inline::header(text, until, language)` now also returns Python `import`/`from` lines (language "Python").
- User JSON keys: `language`, `path`, `code`, and only when sent: `before`, `after`, `imports`, `file`. AI Comments keeps today's shape (`language`, `path`, `comment_prefix`, `function`).
- `summary`: "<file> › <name> · N lines + M around + K imports · about C characters" (name = function header trimmed to 40 chars, or "selection"/"whole file"; parts with 0 left out; C with thousands separators).

- [ ] **Step 1: Failing tests** in `src/ai_prompts.rs` (Go buffer: package, import block of 2, a 3-line func `Add`, a trailing func):
  - `function_with_lines_around_and_imports`: `before Some(2)`, `after Some(1)`, `imports` → `user["code"]` is the func; `user["before"]` is the 2 lines above it; `user["after"]` the 1 line after; `user["imports"]` contains `import (`; no `file` key.
  - `whole_file_replaces_before_and_after`: `whole_file: true`, `before Some(5)` → `user["file"]` is the whole text; no `before`/`after` keys.
  - `a_file_over_200_kb_is_refused`: `whole_file` on a 201 KB buffer → `Err("The file is over 200 KB, too big to send")`.
  - `python_imports_are_sent`: `header(rope, until, "Python")` on `"import os\nfrom x import y\n\ndef f():\n"` keeps both import lines.
  - `summary_names_what_was_sent`: equals `"add.go › func Add(a, b int) int · 3 lines + 3 around + 4 imports · about 1xx characters"` (compute the exact count in the test from `all_text.chars().count()`).
  - `fenced_answers_lose_their_fences`: `strip_fences("```go\nx := 1\n```")` == `"x := 1"`; unfenced text unchanged.
- [ ] **Step 2: Run** `cargo test ai_prompts` → FAIL.
- [ ] **Step 3: Implement** `gather`, `system_for`, `strip_fences`; `suggestions::ask(config, system: String, path, user, code: &str, ctx)` — callers pass `all_text` as `code` so the secret check sees everything.
- [ ] **Step 4: Run** `cargo test` → all green (AI Comments tests unchanged).
- [ ] **Step 5: Commit** `git commit -m "What an AI prompt sends: code, lines around, imports, whole file (#29)"`

### Task 3: The AI submenu

**Files:**
- Modify: `src/editor/view.rs` (menu, `AiJob`, `ViewState` gets `prompts: Vec<Prompt>`), `src/panels/editor.rs` (configure prompts from `settings.ai.prompts`; `Doc::ai_running() -> Option<String>` = running prompt title), `src/app.rs` (status item, `Output.edit_prompts` → open Settings at `Pane::AiPrompts` — add the Pane variant here with an empty page; Task 6 fills it), `src/panels/status_bar.rs` (`ai_item(title: &str)` → tip/label "<title>: writing…"), `src/app_tests.rs`.

**Interfaces:**
- Consumes: Task 1, Task 2 (`gather`, `system_for`).
- Produces:
  - `fn prompt_blocked(view: &ViewState, menu: &Menu, p: &Prompt, has_selection: bool) -> Option<&'static str>` (replaces `ai_comments_blocked`), reasons exactly as Global Constraints.
  - `ViewState::run_prompt(&mut self, core: &EditorCore, lang: Lang, p: &Prompt, target: Range<usize>, ctx)`; `AiJob` gains `prompt: Prompt`, `sent: Sent`.
  - `Output.edit_prompts: bool`.
  - `AiNote::Started(String)` now carries "<title>: <name>…" text; toasts titled with the prompt's title.
- Menu: "AI" `menu_button` replaces the "AI Comments" button; each prompt a button with its `works_on` label right-aligned ("function"/"selection"/"whole file") and `description` on hover; separator; "Edit AI Prompts…". Selection target = primary selection when non-empty.

- [ ] **Step 1: Failing tests** in `src/app_tests.rs` (rewrite the four AI Comments tests to go through `h.click("AI")` then `h.click("AI Comments")`, keeping their assertions), plus:
  - `the_ai_menu_lists_prompts_in_order`: settings prompts `[ai_comments(), Explain(Selection)]` → after right-click + click "AI", buttons "AI Comments", "Explain", "Edit AI Prompts…" exist in that vertical order.
  - `a_selection_prompt_is_greyed_without_a_selection`: "Explain" disabled; selecting text first makes it enabled.
  - `with_no_prompts_the_ai_menu_still_offers_edit`: prompts empty → "Edit AI Prompts…" present; clicking it opens Settings with pane `AiPrompts`.
  - `the_spinner_names_the_running_prompt`: with `mock_reply_after`, status item tip == "Explain: writing…".
- [ ] **Step 2: Run** `cargo test ai_` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test` → green; `cargo clippy --all-targets` clean.
- [ ] **Step 5: Commit** `git commit -m "Right-click › AI lists your prompts (#29)"`

### Task 4: Replace, Insert below, Copy

**Files:**
- Modify: `src/editor/view.rs` (`poll_ai_comments` → `poll_prompt`), `src/app_tests.rs`

**Interfaces:**
- Consumes: Task 3's `AiJob { prompt, sent, range, original }`, Task 2 `strip_fences`.
- Produces: `AiNote::Done(String)` texts: Replace → "Replaced <name>. Undo (⌘Z) puts it back."; Insert → "Inserted below <name>. Undo (⌘Z) takes it out."; Copy → "Copied the answer to the clipboard". Comments unchanged.
- Placement: Replace swaps `range`; Insert puts `"\n" + answer` at the end of the range's last line. Both find the original text again if it moved (as today), else `AiNote::Failed("The code changed while the answer was written, so nothing was changed")`.

- [ ] **Step 1: Failing tests** (`mock_reply`):
  - `replace_puts_the_answer_in_place_as_one_undo`: Replace prompt on `Add` → doc has the answer, ⌘Z restores.
  - `insert_below_adds_after_the_function`: the answer appears on the line after `}`.
  - `insert_below_is_refused_when_the_code_changed`: `mock_reply_after(300ms)`, type into the function before it arrives → doc keeps the typing only; error toast with that text.
  - `copy_puts_the_answer_on_the_clipboard`: clipboard (harness copied-text output) == answer; success toast.
  - `fenced_answers_lose_their_fences` (app-level): Replace with a fenced answer → no ``` in the doc.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test` → green.
- [ ] **Step 5: Commit** `git commit -m "AI prompt answers: replace, insert below, copy (#29)"`

### Task 5: The AI panel

**Files:**
- Create: `src/panels/ai_panel.rs`
- Modify: `src/app.rs` (`BottomTool::Ai`, icon `icon::SPARKLE`, its draw arm; route `AiNote::Answer`), `src/panels/bottom_tabs.rs` (label "AI"), `src/bottom.rs` if tool arms need it, `src/editor/view.rs` (Panel reply → `AiNote::Answer`), `src/app_tests.rs`

**Interfaces:**
- Produces:
  - `AiNote::Answer(AiAnswer)`; `pub struct AiAnswer { pub title: String, pub place: String /* "orders.go › Orders" */, pub text: String, pub path: Option<PathBuf>, pub after_line: usize, pub original: String, pub ask: (String /*system*/, serde_json::Value /*user*/, String /*all_text*/), pub at: f64 }`
  - `pub struct AiPanel { pub answers: Vec<AiAnswer>, pub selected: usize, pending: Option<Receiver<Result<String,String>>> }` in `Workspace` (per window).
  - `pub enum PanelAction { Copy(usize), InsertBelow(usize), AskAgain(usize) }`; `AiPanel::show(ui, now) -> Option<PanelAction>`.
- Behaviour: new answers go first and get selected; the panel tab opens (as Find does) when an answer arrives. Insert below opens/uses the file's tab and inserts after `after_line` if the line before it still reads the same, else error toast. Ask again re-sends `ask` via `suggestions::ask` and replaces that answer's text when it returns.

- [ ] **Step 1: Failing tests:**
  - `a_panel_answer_opens_the_ai_tab`: Panel prompt → `BottomTool::Ai` active, one answer with title "Explain" and the mock text.
  - `newest_answer_first`: two runs → `answers[0]` is the second.
  - `insert_below_from_the_panel`: `PanelAction::InsertBelow(0)` → text after the function.
  - `ask_again_replaces_the_answer`: second mock reply replaces `answers[0].text`, count stays 1.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test` → green.
- [ ] **Step 5: Commit** `git commit -m "The AI panel keeps this window's answers (#29)"`

### Task 6: Settings › AI Prompts

**Files:**
- Create: `src/panels/settings_window/ai_prompts.rs`
- Modify: `src/panels/settings_window.rs` (`Pane::AiPrompts` after `Suggestions`, title "AI Prompts", icon `icon::SPARKLE`, colour yellow; search index entries "AI Prompts", "Prompt", "Works on", "The answer"; `SettingsUi.ai_selected: usize`, `SettingsUi.ai_preview: Option<Preview>`), `src/app.rs` (set `ai_preview` from the focused window's active doc while Settings is open)

**Interfaces:**
- Produces: `pub struct Preview { pub path: String, pub text: String, pub lang: Lang, pub caret: usize, pub selection: Option<Range<usize>>, pub function: Option<Range<usize>> }`; `pub fn sent_for(p: &Prompt, preview: Option<&Preview>) -> String` (uses `gather(...).summary`; `None` → "Open a file to see what would be sent"; gather error → the error text).
- Page, per the design: list on the left (drag to reorder with `dnd_drag_source`/`dnd_drop_zone`; "built in" tag; **+ New** adds "New Prompt" with defaults and selects it; **Duplicate**; **Delete**; **Reset** shown when AI Comments is missing or changed, restoring `ai_comments()` at the top); form on the right (Title, Description, Prompt multi-line, Works on segmented, Also send ticks with −/+ counts 1–500, The answer radios — Comments shown only for the built-in prompt as "Add comments only"); "Sent for" line; never-sent note with Open/Reload (existing `Request::EditFile`/`Request::Reload`).

- [ ] **Step 1: Failing tests** (settings_window unit tests + one app test):
  - `sent_for_line_without_a_file` → "Open a file to see what would be sent".
  - `sent_for_line_with_a_function` → starts with "add.go › func Add".
  - `new_adds_and_selects_a_prompt`, `delete_then_reset_brings_ai_comments_back` (drive the page through the harness or through a pure `fn apply(list: &mut Vec<Prompt>, op: ListOp)` — `pub enum ListOp { New, Duplicate(usize), Delete(usize), Move(usize, usize), Reset }` — test `apply` directly).
  - `search_finds_ai_prompts`: `find("Works on").unwrap().pane == Pane::AiPrompts`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test`, `cargo clippy --all-targets` → green/clean.
- [ ] **Step 5: Commit** `git commit -m "Settings › AI Prompts (#29)"`

### Task 7: Docs

**Files:** `docs/README.md` (AI Comments section → AI prompts: the menu, the page, the panel, what is never sent), `README.md` (one line).

- [ ] **Step 1:** Write the docs. **Step 2:** `cargo test` → green.
- [ ] **Step 3: Commit** `git commit -m "Docs: AI prompts (#29)"`

## Final checks

- `cargo test` → all suites pass. `cargo clippy --all-targets` → no warnings.
- Run the gallery test that covers the editor if one exists for the context menu; otherwise launch once and right-click › AI to look.
