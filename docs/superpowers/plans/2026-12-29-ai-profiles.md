# AI Profiles Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Named AI profiles, set up once on a new Settings page and picked by Code Suggestions, AI Prompts and each prompt, so prompts can run on a local instruct model or a cloud model while suggestions use another.

**Architecture:** A profile is stored in `[[ai_profiles]]`. Wherever a model is asked, the chosen profile is turned into an ordinary `Suggestions` (`Profile::config`), so every existing provider, consent check, secret hiding and never-send rule runs unchanged. On this Mac gains instruct models and a second llama.cpp worker for chat.

**Tech Stack:** Rust, egui, serde/toml, llama-cpp-2 (Metal), reqwest.

**Spec:** `docs/superpowers/specs/2026-12-29-ai-prompt-models-design.md`

## Global Constraints

- Profiles, keys included, live only in the global settings.toml; never in `.acky/`.
- Nothing is downloaded or chosen for you: no profile is created except by migrating what was already set up.
- `.env`, keys and credentials are never sent; lines that look like secrets are hidden from cloud profiles (unchanged code paths).
- Settings pages use the existing card style (`card`, `caption`, `Rows`), signed off 2026-12-27.
- Catalog: `qwen2.5-coder-1.5b-instruct` = Qwen/Qwen2.5-Coder-1.5B-Instruct-GGUF @ `f86cb2c1fa58255f8052cc32aeede1b7482d4361`, `qwen2.5-coder-1.5b-instruct-q8_0.gguf`, 1_894_532_160 bytes, sha256 `507de59046601282ba768a9789900e6ccf60ed93ddf346730b7c68eb0715bc47`; `qwen2.5-coder-7b-instruct` = Qwen/Qwen2.5-Coder-7B-Instruct-GGUF @ `13fb94bfda8c8cf22497dc57b78f391a9acb426a`, `qwen2.5-coder-7b-instruct-q4_k_m.gguf`, 4_683_073_536 bytes, sha256 `509287f78cb4d4cf6b3843734733b914b2c158e43e22a7f4bf5e963800894d3c`.
- Local chat: 8192-token context, up to 2048 tokens of answer, unload after five idle minutes.
- `make check` (clippy with warnings as errors, fmt, tests) passes after every task.

## Review Focus

1. A prompt or `[suggestions].profile` naming a profile that was deleted or renamed by hand: the menu greys the item with "Choose a profile in Settings › AI Prompts", nothing panics. (Task 1 test `missing_profile_says_choose_one`.)
2. A settings file migrated once, then edited by an older build that writes the old `[suggestions]` fields again: profiles already exist, so no second migration and no duplicates. (Task 2 test `migrates_only_once`.)
3. A local profile with a completion model chosen for a prompt: greyed with a reason, never sent a chat job. (Task 1 test `completion_model_cannot_answer_prompts`.)
4. A suggestion arriving while a local prompt is running (and the reverse): neither is cancelled. (Task 4 test `chat_and_suggestions_do_not_cancel_each_other`.)
5. Two profiles named the same: ids stay unique and picking by id still works. (Task 1 test `ids_are_unique`.)

---

### Task 1: Profiles and how they resolve

**Files:**
- Create: `src/ai_profiles.rs` (add `mod ai_profiles;` in `src/main.rs`)
- Modify: `src/settings.rs`, `src/ai_prompts.rs`

**Interfaces:**
- Produces:
  - `pub struct Profile { pub id: String, pub name: String, pub kind: ProviderKind, pub endpoint: String, pub api_key: String, pub model: String, pub template: String, pub local: Local, pub cloud_ok: bool }` (serde default, Clone, PartialEq; Debug hides `api_key`).
  - `Profile::config(&self, base: &Suggestions) -> Suggestions`: `base` with `provider = Some(kind)`, that kind's slot filled from the profile (Chat → `endpoint/api_key/model`; Fim/Anthropic/Google → their `Remote`; Local → `local`), `cloud_ok` from the profile.
  - `Profile::can_chat(&self) -> bool`: `kind.can_chat()`, or Local with a catalog model whose `follows_prompts` is true, or Local `custom`.
  - `Profile::summary(&self) -> String`: "On this Mac · Qwen2.5-Coder 0.5B", "OpenAI-compatible · grok-4.7".
  - `pub fn unique_id(name: &str, taken: &[Profile]) -> String`: lower-case, non-alphanumerics to `-`, trimmed; `-2`, `-3`… when taken; `"profile"` when empty.
  - `Settings.ai_profiles: Vec<Profile>`; `Suggestions.profile: String`; `Ai.profile: String`; `Prompt.profile: String` (empty = Default). `Ai::from_toml` reads `profile`.
  - `Settings::profile(&self, id: &str) -> Option<&Profile>`.
  - `Settings::suggestions_config(&self) -> Suggestions`: the chosen profile's `config(&self.suggestions)`; `provider = None` when no profile is chosen or it's gone.
  - `Settings::prompt_config(&self, p: &Prompt) -> Result<(Suggestions, String), String>`: profile = `p.profile` or else `ai.profile`; Ok((config, profile name)); Err with the fix:
    - none/gone: `"Choose a profile in Settings › AI Prompts"`
    - can't chat: `"{name} only completes code: choose a profile that follows prompts in Settings › AI Prompts"`
    - `config.missing()` is Some: `"{name}: {missing}"` with "Settings › Code Suggestions" in the text replaced by "Settings › AI Profiles".
- Note: `Suggestions::missing()` and `local_model()` (provider.rs) say "in Settings › Code Suggestions"; change both `WHERE` strings to "in Settings › AI Profiles".

- [ ] **Step 1: Write failing tests** in `src/ai_profiles.rs` `mod tests`:
  - `config_fills_the_kinds_slot`: a Chat profile (endpoint `https://api.x.ai/v1`, key `k`, model `grok-4.7`, cloud_ok) → `config(&Suggestions::default())` has `provider() == Some(Chat)`, `endpoint/api_key/model` equal, `cloud_agreed()`, `missing() == None`; an Anthropic profile fills `.anthropic`.
  - `ids_are_unique`: `unique_id("Qwen Fast", &[])` = `"qwen-fast"`; with a profile `qwen-fast` taken → `"qwen-fast-2"`; `unique_id("  ", &[])` = `"profile"`.
  - `completion_model_cannot_answer_prompts`: Local `qwen2.5-coder-0.5b` → `!can_chat()`; Local `qwen2.5-coder-1.5b-instruct` → `can_chat()`; Fim → false; Apple → true.
  - `missing_profile_says_choose_one`: `Settings` with no profiles, prompt with `profile = "gone"` → `prompt_config` Err `"Choose a profile in Settings › AI Prompts"`.
  - `prompt_falls_back_to_the_default`: `ai.profile = "grok"`, prompt profile empty → Ok with name "Grok"; prompt `profile = "claude"` → the Claude profile.
  - `suggestions_use_their_profile`: `suggestions.profile = "qwen-fast"` → `suggestions_config().provider() == Some(Local)` and `.local.model == "qwen2.5-coder-0.5b"`; unknown id → `provider() == None`.
- [ ] **Step 2:** `cargo test ai_profiles` → FAIL (module missing).
- [ ] **Step 3:** Implement the Interfaces above (catalog's `follows_prompts` lands in Task 3: until then add the field to `Pinned` here with the existing three entries `false`).
- [ ] **Step 4:** `cargo test ai_profiles` → PASS; `make lint` clean.
- [ ] **Step 5:** Commit `Add AI profiles and their resolution`.

### Task 2: Upgrading old settings

**Files:**
- Modify: `src/settings.rs` (in `Settings::from_toml`, after `[suggestions]` is read), `src/ai_profiles.rs`

**Interfaces:**
- Consumes: Task 1's `Profile`, `unique_id`.
- Produces: `pub fn migrate(s: &mut Suggestions, ai: &mut Ai) -> Vec<Profile>`, run only when the file has no `ai_profiles` key.
  - One profile per set-up slot, in this order and with these names: Local if `local.model` non-empty (name = catalog title, or the custom file's name) · Apple if `provider == Apple` ("Apple Intelligence") · Chat if `endpoint` non-empty (name by host: `api.x.ai` → "Grok", `api.openai.com` → "OpenAI", `api.groq.com` → "Groq", any other → the host; on this Mac → "Ollama"/"LM Studio"/"Local server" via `Server::on_this_mac`) · Fim if `fim.endpoint` non-empty ("FIM endpoint") · Anthropic if key non-empty ("Anthropic") · Google if key non-empty ("Google").
  - Each copies its slot and `cloud_ok = s.cloud_agreed()`.
  - `s.profile` = the profile of `s.provider()`; `ai.profile` = that one if it `can_chat()`, else the first that can, else empty.
- Old slot fields (`provider, cloud_ok, endpoint, api_key, model, fim, anthropic, google, local`) stay readable but are skipped when saving (`#[serde(skip_serializing)]`).

- [ ] **Step 1: Write failing tests** in `src/settings.rs` tests:
  - `old_settings_become_profiles`: TOML with `[suggestions] provider="local"`, `endpoint="https://api.x.ai/v1"`, `api_key="k"`, `model="grok-4.7"`, `cloud_ok=true`, `[suggestions.local] model="qwen2.5-coder-0.5b"` → two profiles: `qwen2-5-coder-0-5b` (Local) and `grok` (Chat, name "Grok", cloud_ok); `suggestions.profile == "qwen2-5-coder-0-5b"`; `ai.profile == "grok"`; `suggestions_config().provider() == Some(Local)`.
  - `migrates_only_once`: a file with one `[[ai_profiles]]` plus old `[suggestions] endpoint=…` → exactly that one profile.
  - `saved_settings_have_no_old_fields`: migrate, `save_to` a temp file, reload → text contains `[[ai_profiles]]` and no `api_key` under `[suggestions]`; profiles round-trip equal.
  - `nothing_set_up_makes_no_profiles`: default file → `ai_profiles` empty, `suggestions.profile` empty.
- [ ] **Step 2:** `cargo test settings::` → the four FAIL.
- [ ] **Step 3:** Implement `migrate` and the `from_toml` hook. Update existing settings tests that read the old fields back after a save to read them through `suggestions_config()`.
- [ ] **Step 4:** `cargo test` → PASS.
- [ ] **Step 5:** Commit `Turn set-up providers into AI profiles on upgrade`.

### Task 3: Instruct models in the catalog

**Files:**
- Modify: `src/suggestions/catalog.rs`, `src/app/tests/settings.rs:651` (catalog loop)

**Interfaces:**
- Produces: `Pinned.follows_prompts: bool`; `CATALOG: [Pinned; 5]` with the two entries from Global Constraints (`tier` "Quick" / "Better", `about` "Good for comments and small edits" / "Writes better code, slower", `memory` 2_400_000_000 / 6_000_000_000, `follows_prompts: true`).

- [ ] **Step 1:** Failing test `instruct_models_are_pinned`: `find("qwen2.5-coder-1.5b-instruct")` has the size, revision and sha256 above and `follows_prompts`; the three existing ones don't.
- [ ] **Step 2:** `cargo test catalog` → FAIL.
- [ ] **Step 3:** Add the entries.
- [ ] **Step 4:** `cargo test` → PASS.
- [ ] **Step 5:** Commit `Add Qwen2.5-Coder Instruct models to the catalog`.

### Task 4: Local chat on this Mac

**Files:**
- Modify: `src/suggestions/local.rs`, `src/suggestions/provider.rs`, `src/main.rs` (shutdown)

**Interfaces:**
- Produces:
  - `pub enum Work { Fim { template: Template, path: String, prefix: String, suffix: String }, Chat { system: String, user: String } }`; `Job { model: PathBuf, work: Work }`.
  - `Generator::load(&mut self, path: &Path, context: u32)`; `Generator::chat_prompt(&self, system: &str, user: &str) -> String` — llama.cpp: the model's own template via `chat_template(None)` + `apply_chat_template(…, add_ass = true)`, else ChatML (`<|im_start|>system\n…<|im_end|>\n<|im_start|>user\n…<|im_end|>\n<|im_start|>assistant\n`). Fake: `"{system}|{user}"`.
  - `Handle::new(generator, idle, limits: Limits)` with `pub struct Limits { context: u32, max_out: usize, name: &'static str }`; `FIM = Limits { 2304, 64, "Code suggestions" }`, `CHAT = Limits { 8192, 2048, "AI prompts" }`. Activity lines use `name`.
  - `pub fn chat_engine() -> &'static Handle`; `shutdown()` stops both.
  - Chat replies are returned trimmed, not `fim::strip`ped; prompt tokens over `context - max_out` → Err "The code is too long for this model".
  - `Provider::chat` gains `Self::Local(local) => chat_engine().complete(Job { model: local_model(local)?, work: Chat{…} })` with `user` as compact JSON; `kind.can_chat()` gate becomes: Local passes when its model follows prompts or is custom.

- [ ] **Step 1: Failing tests** in `local.rs` tests:
  - `chat_uses_the_chat_prompt_and_its_own_limit`: Fake output 3000 chars, `Limits{8192,2048,…}` → answer is 2048 chars; first eval saw `"sys|user"` tokens.
  - `chat_and_suggestions_do_not_cancel_each_other`: two Handles (FIM and CHAT) with `per_token` 1 ms; start a chat job, then a FIM job on the other → both Ok.
  - `too_long_for_the_model`: CHAT limits, user of 7000 chars → Err "The code is too long for this model".
  - Provider test `local_instruct_profile_can_chat` replaces the Local half of `ask_with_a_provider_that_cannot_chat_says_so` (FIM stays refused).
- [ ] **Step 2:** `cargo test suggestions::` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test` → PASS. Manual: `make run`, AI Comments on a Go function with a Qwen Instruct profile returns comments.
- [ ] **Step 5:** Commit `Run AI prompts on this Mac with instruct models`.

### Task 5: The editor and AI panel use profiles

**Files:**
- Modify: `src/panels/editor.rs:1962`, `src/editor/view.rs` (`prompt_target`, AI submenu, `run_prompt`), `src/panels/ai_panel.rs`, `src/app/bottom.rs:446`, `src/app/draw.rs:543`, `src/panels/settings_window.rs:505`
- Test: `src/app/tests/editor.rs`

**Interfaces:**
- Consumes: `Settings::suggestions_config`, `Settings::prompt_config`.
- Produces:
  - `ViewState.prompt_configs: Vec<Result<(Suggestions, String), String>>`, one per prompt, refreshed where `prompts` is (editor.rs:1970).
  - `prompt_target` no longer checks `config.enabled`; it takes the prompt's entry and returns its Err as the hover text (`&str` → `String`).
  - The menu's right text: `"{works_on.short()} · {profile name}"`.
  - `run_prompt` passes that prompt's config to `ask`; `AiJob` and `AiAnswer` carry `config: Suggestions`; `AiPanel::ask_again(&mut self, i, ctx)` uses the answer's own config.
  - draw.rs and settings_window.rs's `enabled` checks read `settings.suggestions_config()` where they need a provider.

- [ ] **Step 1: Failing tests** in `src/app/tests/editor.rs`:
  - `prompts_work_with_suggestions_off`: suggestions disabled, an Apple-or-Chat profile as `ai.profile` (use a Chat profile on `http://127.0.0.1:1` so it's "on this Mac") → AI Comments enabled in the menu.
  - `greyed_prompt_says_why`: default profile is a Local completion model → item disabled with hover text containing "only completes code".
  - `menu_shows_each_prompts_profile`: prompt with `profile = "grok"` → its row's right text ends with "· Grok".
  - Update `explain` fixtures and existing AI-menu tests to set up a profile.
- [ ] **Step 2:** `cargo test app::tests::editor` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test` → PASS.
- [ ] **Step 5:** Commit `Choose each AI prompt's model by profile`.

### Task 6: Settings › AI Profiles

**Files:**
- Create: `src/panels/settings_window/ai_profiles.rs`
- Modify: `src/panels/settings_window.rs` (`Pane::AiProfiles` after `Languages`, title "AI Profiles", icon `icon::CIRCLES_THREE` or the nearest existing, colour `c.yellow`; `SettingsUi.profile_selected: usize`), `src/panels/settings_window/suggestions.rs` (make `local_section`/`cloud_section` callable on a `&mut Suggestions` built from a profile)
- Test: `src/app/tests/settings.rs`

**Interfaces:**
- Consumes: `Profile::config`, `unique_id`.
- Produces:
  - `pub(super) fn page(ui, state: &mut SettingsUi, settings: &mut Settings)`: intro "A profile is one model and how to reach it. Set up as many as you like, then choose one for Code Suggestions and one for each of your AI Prompts. Shared by all your projects; kept only in your own settings.toml."; **New Profile** button; left list grouped "LOCAL · STAYS ON THIS MAC" / "CLOUD · SENDS YOUR CODE" (Chat on this Mac counts as local), drag to reorder; right: heading (name, "Local · On this Mac"), Duplicate, Delete; PROFILE card (Name, Runs on = the existing provider popup); the kind's existing section (model list with Completes code / Follows prompts tags, or endpoint/key/model/consent banner), edited through `let mut s = profile.config(&base)` then `profile.take(&s)`; USED BY card.
  - `Profile::take(&mut self, s: &Suggestions)`: copy the kind's slot and `cloud_ok` back.
  - `pub fn used_by(settings: &Settings, id: &str) -> Vec<String>`: "Code Suggestions", "Default for AI Prompts", each prompt title.
  - Delete is disabled while `used_by` is non-empty, hover "In use by …".

- [ ] **Step 1: Failing tests** in `src/app/tests/settings.rs`:
  - `new_profile_gets_a_unique_name`: click "New Profile" twice → names "New Profile", "New Profile 2", ids distinct.
  - `editing_a_profile_saves_its_fields`: select a Chat profile, type a model → `settings.ai_profiles[i].model` changed, `suggestions` untouched.
  - `profile_in_use_cannot_be_deleted`: profile is `suggestions.profile` → Delete disabled; after picking another → Delete removes it.
  - Gallery: add the page to `tests/gallery` list so `make gallery` pictures it.
- [ ] **Step 2:** `cargo test app::tests::settings` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test` → PASS; `make gallery`, look at the AI Profiles picture against `/private/tmp/claude-501/s/819320199398/scratchpad/mockup/ai-profiles-mockup.png`.
- [ ] **Step 5:** Commit `Add Settings › AI Profiles`.

### Task 7: Code Suggestions and AI Prompts pick profiles

**Files:**
- Modify: `src/panels/settings_window/suggestions.rs` (`page`), `src/panels/settings_window/ai_prompts.rs` (`page`, `editor`)
- Test: `src/app/tests/settings.rs`

**Interfaces:**
- Produces: `pub(super) fn profile_field(ui, profiles: &[Profile], chosen: &mut String, default_label: Option<&str>, only_chat: bool)` — the existing popup look (dot, name, `summary()` line, Local / Cloud groups); with `default_label` a "Default" first row (value `""`); with `only_chat` profiles that can't chat are shown faded with "Only completes code"; a "Set up profiles…" row opens AI Profiles.
  - Code Suggestions: SUGGESTIONS card = Enable + **Profile** (help "Set up in AI Profiles", link). The provider sections go; the consent banner shows for the chosen profile; acceptance and When to ask stay. Intro: "Suggestions use one of your AI Profiles. Local ones keep your code on this Mac; cloud ones send it as you type."
  - AI Prompts: DEFAULT PROFILE card above the list (`only_chat`), intro "…They use the default profile below unless they pick their own."; each prompt gets a MODEL card (Profile, `default_label = Some("Default · {name}")`, `only_chat`) and, for a cloud profile, the "Code this prompt sends goes to {host}" note. The list's sub-line adds "· {profile name}".

- [ ] **Step 1: Failing tests**:
  - `suggestions_pick_a_profile`: choose "Qwen Fast" in the Profile popup → `suggestions.profile == "qwen-fast"`.
  - `prompt_picks_its_own_profile`: on New Web Function choose "Grok" → `prompts[i].profile == "grok"`; choose Default → `""`.
  - `completion_profiles_are_not_offered_for_prompts`: the popup row for a Local completion profile is disabled.
- [ ] **Step 2:** `cargo test app::tests::settings` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `make check` → PASS; `make gallery` and compare both pages with the mockups.
- [ ] **Step 5:** Commit `Code Suggestions and AI Prompts choose AI profiles`.

### Task 8: Docs and PR

**Files:**
- Modify: `README.md` (Code Suggestions / AI Prompts sections), `docs/screenshots/*` via `make screenshots` if it runs here.

- [ ] **Step 1:** Update README wording to profiles; mention instruct models.
- [ ] **Step 2:** `make check` → PASS.
- [ ] **Step 3:** Commit `Docs: AI Profiles`; push branch; open the PR (labels: enhancement, XL, High Complexity); switch back to master.
