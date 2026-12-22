# Code Suggestion Providers Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One code-suggestion provider at a time: built-in llama.cpp, Ollama / LM Studio, FIM endpoints, OpenAI-compatible chat, Anthropic and Google, chosen in a redesigned Settings › Code Suggestions.

**Architecture:** `src/suggestions.rs` becomes `src/suggestions/` with a `Provider` enum that every request goes through after `refuse`. Each backend has its own file. The built-in engine runs llama.cpp on a dedicated thread, behind a `Generator` seam so its logic is testable without a model. Settings gain a provider kind plus per-provider tables.

**Tech Stack:** Rust, egui 0.38, reqwest 0.12 (rustls), tokio current-thread, `llama-cpp-2` 0.1.161 (`metal`, macOS only), `sha2` 0.11.

**Spec:** docs/superpowers/specs/2026-12-22-ai-providers-design.md

## Global Constraints

- Keys live only in the global settings.toml (Suggestions is global-only today; keep it so). Every key field has the note "Kept only in your own settings.toml, never in the project".
- `suggestions::refuse` runs before every provider, local ones too.
- Suggestion requests: no redirects, 5 s connect timeout, 20 s timeout, 64 KB response cap, no source code in logs.
- Cloud kinds: chat, fim, anthropic, google. Local kinds: local, apple, local-server.
- Delay defaults: 200 ms local, 650 ms cloud.
- Serialized provider names: `local`, `apple`, `local-server`, `chat`, `fim`, `anthropic`, `google`.
- Copy follows the mockups (canvas "Code Suggestions settings: provider picker (#20)").
- No Claude attribution in commits.
- rustfmt hazard: keep copies of the test files that have uncommitted work in the scratchpad before formatting.

## Review Focus

1. An old settings.toml with `endpoint` set and no `provider` keeps working as chat, with no confirmation prompt.
2. Switching providers while a request is in flight: the old provider's reply must not show (the Service is rebuilt and the key is stale).
3. A FIM reply that runs on past the line, or carries end-of-text tokens: only the first line is kept, and the tokens are stripped.
4. An interrupted download resumes from the `.part` file, and the hash covers the bytes from before and after the interruption.
5. AI Prompts with a non-chat provider show the clear "need a chat provider" error, not an HTTP error.

---

### Task 1: Settings: provider kind and per-provider tables

**Files:** Modify `src/settings.rs`. Tests go in its `mod tests`.

**Interfaces:**
- Produces:
  - `pub enum ProviderKind { Local, Apple, LocalServer, Chat, Fim, Anthropic, Google }` (serde kebab-case). It has `ALL`, `fn title(self) -> &'static str`, `fn is_cloud(self) -> bool`, `fn default_delay(self) -> u32` and `fn can_chat(self) -> bool`.
  - `pub struct Remote { endpoint, api_key, model, template: String }`.
  - `pub enum ServerKind { Ollama, LmStudio }`, with `fn default_address(self) -> &'static str`.
  - `pub struct Server { kind: ServerKind, address: String, model: String }`.
  - `pub struct Local { model: String, custom_path: String }`.
  - `Suggestions` gains `provider: Option<ProviderKind>`, `cloud_ok: bool`, `fim`, `anthropic`, `google: Remote`, `server: Server` and `local: Local`.
  - `fn provider(&self) -> ProviderKind`: `None` with a non-blank endpoint gives Chat, otherwise Local.
  - `fn choose(&mut self, kind)`: sets the provider and moves the delay to the new kind's default when it was at the old one's.
- [ ] Tests:
  - `old_settings_with_an_endpoint_stay_on_chat`: parse a TOML with endpoint and model and no provider. Expect `provider() == Chat`, and that a round trip keeps the endpoint.
  - `new_settings_default_to_on_this_mac`.
  - `choosing_a_provider_moves_a_default_delay_only`: 650 → choose Local → 200. 900 → choose Local → stays 900.
  - `provider_names_on_disk`: `provider = "local-server"` parses to LocalServer.
  - `debug_never_shows_keys`: format! of a Suggestions with keys in each table doesn't contain them.
- [ ] Run (fails), implement, run (passes), then commit "Settings know which suggestion provider you chose (#20)".

### Task 2: suggestions becomes a module; chat goes behind `Provider`

**Files:**
- Move `src/suggestions.rs` to `src/suggestions/mod.rs`.
- Create `src/suggestions/provider.rs` and `src/suggestions/chat.rs`.
- Modify `src/panels/ai_panel.rs` and `src/editor/view.rs` only if `ask` changes signature (it shouldn't).

**Interfaces:**
- Produces:
  - `pub enum Provider { Chat(Remote), Fim(Remote), Anthropic(Remote), Google(Remote), Server(Server), Local(local::Handle) }`.
  - `Provider::from_settings(&Suggestions) -> Result<Provider, String>`.
  - `async fn complete(&self, client: &reqwest::Client, r: &Request) -> Result<String, String>` (cleaned, single line, usage counted).
  - `async fn chat(&self, client, system: &str, user: &Value, limit: usize) -> Result<String, String>`.
  - In `provider.rs`: `pub(crate) async fn post_json(req: reqwest::RequestBuilder, limit: usize) -> Result<Value, String>` (the status check and capped body read, shared by all), and `fn count(prompt: u64, completion: u64)`.
  - The test helper `pub fn fixture(reply: Value) -> (String base, Receiver<Seen>, JoinHandle)`, where `Seen { line: String, headers: Vec<(String, String)>, body: Value }`.
- [ ] Tests:
  - All existing suggestions and inline tests pass unchanged. They are the "no behaviour change" proof.
  - New: `ask_with_a_provider_that_cannot_chat_says_so`: provider Fim, `ask` gives Err containing "AI Prompts need a chat provider".
- [ ] Commit "Suggestions go through a provider (#14)".

### Task 3: FIM endpoint provider

**Files:** Create `src/suggestions/fim.rs`.

**Interfaces:**
- Produces:
  - `pub enum Template { Qwen, StarCoder, CodeGemma, DeepSeek, Mellum, Codestral, Native }`.
  - `fn for_model(name: &str) -> Template`.
  - `fn named(s: &str) -> Option<Template>` (the setting; empty means from the model name).
  - `fn prompt(self, path, prefix, suffix) -> (String prompt, Option<String> suffix_param)`.
  - `fn stops(self) -> &'static [&'static str]`.
  - `fn strip(text) -> String`, which removes FIM and EOS tokens.
  - `fn endpoint(value) -> Result<Url, String>`, which appends `/completions` unless the path already ends in `completions`.
- Exact strings:
  - Qwen: `<|fim_prefix|>{p}<|fim_suffix|>{s}<|fim_middle|>`, preceded by `<|file_sep|>{path}\n` when there's a path.
  - StarCoder: `<fim_prefix>{p}<fim_suffix>{s}<fim_middle>`.
  - CodeGemma: `<|fim_prefix|>{p}<|fim_suffix|>{s}<|fim_middle|>`, with stop `<|file_separator|>`.
  - DeepSeek: `<｜fim▁begin｜>{p}<｜fim▁hole｜>{s}<｜fim▁end｜>`.
  - Mellum: `<filename>{path}\n<fim_suffix>{s}<fim_prefix>{p}<fim_middle>`.
  - Codestral: `[SUFFIX]{s}[PREFIX]{p}`.
  - Native: prompt=prefix with the `suffix` param.
- Body: `{model, prompt, suffix?, max_tokens: 64, temperature: 0.1, stop: [... , "\n"], stream: false}`. Read `choices[0].text` and `usage`.
- The prefix sent is `header + before` when the header isn't already in `before` (as chat does), with the path in the template.
- [ ] Tests:
  - `each_template_builds_its_exact_prompt`: one assert per template.
  - `templates_come_from_the_model_name`: qwen2.5-coder:1.5b → Qwen, starcoder2 → StarCoder, codegemma → CodeGemma, deepseek-coder → DeepSeek, mellum → Mellum, codestral → Codestral, llama3 → Native.
  - `a_fim_request_goes_to_completions_with_the_template` (fixture: line starts `POST /v1/completions`, `body.prompt` has the Qwen tokens, max_tokens 64, bearer key).
  - `a_fim_reply_keeps_one_clean_line` (reply text `"x := 1<|endoftext|>\nmore"` gives `"x := 1"`).
  - `native_fim_sends_suffix`.
- [ ] Commit "FIM endpoints with per-model templates (#15)".

### Task 4: Anthropic and Google providers

**Files:** Create `src/suggestions/anthropic.rs` and `src/suggestions/google.rs`. Modify `models()` in mod.rs so it dispatches per provider.

**Interfaces:**
- Anthropic:
  - POST `{base}/v1/messages`, base default `https://api.anthropic.com`.
  - Headers `x-api-key`, `anthropic-version: 2023-06-01`.
  - Body `{model, max_tokens, system: [{type: "text", text, cache_control: {type: "ephemeral"}}], messages: [{role: "user", content}]}`.
  - Text is `content[0].text`. Usage is `usage.input_tokens` and `output_tokens`.
  - Models: GET `/v1/models`, `data[].id`.
  - Default model `claude-haiku-5-5` (load the claude-api skill first and check this).
- Google:
  - POST `{base}/v1beta/models/{model}:generateContent`, base default `https://generativelanguage.googleapis.com`, header `x-goog-api-key`.
  - Body `{systemInstruction: {parts: [{text}]}, contents: [{role: "user", parts: [{text}]}], generationConfig: {maxOutputTokens}}`.
  - Text is `candidates[0].content.parts[0].text`. Usage is `usageMetadata.promptTokenCount` and `candidatesTokenCount`.
  - Models: GET `/v1beta/models`, `models[].name` with `models/` stripped, keeping only those whose `supportedGenerationMethods` contains `generateContent`.
- [ ] Tests:
  - `anthropic_wire_format` and `google_wire_format`: path, headers, body shape, cleaned text, usage counted.
  - `anthropic_and_google_list_their_models`.
  - Both providers answer `chat()` for AI Prompts.
- [ ] Commit "Anthropic and Google suggestion providers (#16)".

### Task 5: Ollama and LM Studio

**Files:** Create `src/suggestions/server.rs`.

**Interfaces:**
- Produces:
  - `pub struct Found { pub version: Option<String>, pub models: Vec<ServerModel> }`.
  - `pub struct ServerModel { pub name: String, pub size: Option<u64>, pub fim: bool }`.
  - `pub fn detect(server: Server, ctx) -> Receiver<Result<Found, String>>`.
- Ollama: GET `/api/version` and `/api/tags` (`models[].name`, `size`). LM Studio: GET `/v1/models`. FIM-capable models are those `fim::for_model` doesn't call Native. FIM models are sorted first, then by name.
- Not running gives Err: "Nothing is answering at {address}. Start Ollama, then Refresh", or "…Start the server in LM Studio, then Refresh".
- Completion:
  - Ollama with a FIM model: POST `/api/generate` `{model, prompt: prefix, suffix, raw: false, stream: false, options: {num_predict: 64, temperature: 0.1, stop: ["\n"]}}`, reading `response`, `prompt_eval_count` and `eval_count`.
  - LM Studio with a FIM model: POST `/v1/completions` with the template.
  - Otherwise: chat at `{address}/v1/chat/completions` with no key.
- A 404 naming the model gives "Run `ollama pull {model}`" for Ollama.
- [ ] Tests:
  - `ollama_is_detected_with_its_models_fim_first`.
  - `lm_studio_is_detected`.
  - `a_server_that_is_not_running_says_how_to_start_it` (a closed port).
  - `ollama_fim_uses_generate_with_suffix`.
  - `a_chat_only_model_uses_chat`.
- [ ] Commit "Ollama and LM Studio as suggestion providers (#17)".

### Task 6: Settings › Code Suggestions redesign

**Files:**
- Modify `src/panels/settings_window.rs`, adding the per-provider groups and the picker.
- Create `src/panels/settings_window/suggestions.rs` if it grows past ~200 lines.
- Modify `src/app.rs` where the Service is rebuilt on settings change (check it's rebuilt when the provider changes).

**Interfaces:**
- Consumes Tasks 1 to 5.
- Produces the UI from the mockups:
  - Intro text: "Choose one provider. Local ones keep your code on this Mac; cloud ones send it to them as you type." and "Never sent to any provider: .env files, keys, credentials, or lines that set a secret."
  - Enable.
  - The Provider combo, grouped LOCAL · STAYS ON THIS MAC / CLOUD · SENDS YOUR CODE, with Apple greyed out ("Not available yet").
  - The per-provider group.
  - For a cloud kind, the notice "Code you edit is sent to {host}".
  - A WHEN TO ASK group: automatic, delay, shortcut, lines before / after.
  - The confirmation modal: "Send your code to {title}?" with buttons "Keep {current title}" and "Use {title}". It is shown when choosing a cloud kind while `!cloud_ok`.
- [ ] Tests (app_tests or settings_window tests, using the harness's click-by-label):
  - `choosing_a_cloud_provider_asks_once`: click the provider, pick "Anthropic", the dialog appears; "Use Anthropic" sets the provider and cloud_ok; choosing Google next asks nothing.
  - `keeping_the_local_provider_changes_nothing`.
  - `a_cloud_provider_says_where_code_goes`: the text "Code you edit is sent to api.anthropic.com".
  - `old_chat_settings_show_chat_without_asking`.
  - `apple_intelligence_is_greyed`.
- [ ] Commit "Settings › Code Suggestions: one provider at a time (#20)".

### Task 7: Model manager

**Files:** Create `src/suggestions/models.rs` (the catalog plus downloads). Add `sha2 = "0.11"`.

**Interfaces:**
- Produces:
  - `pub struct Pinned { id, tier, title, repo, revision, file, size: u64, sha256 }` and `pub const CATALOG: [Pinned; 3]`, with the spec's exact values.
  - `fn dir() -> Option<PathBuf>`: `config_dir()/models`.
  - `fn path(&Pinned) -> PathBuf`.
  - `fn installed(&Pinned) -> bool`, which checks the size.
  - `pub struct Download { pub done: u64, pub total: u64, pub error: Option<String>, pub finished: bool }`.
  - `pub fn start(p: &Pinned, url_base: &str, ctx) -> Arc<Mutex<Download>>`. It is keyed by id in a global map, so it survives Settings closing.
  - `fn cancel(id)` and `fn remove(&Pinned) -> io::Result<()>`.
  - `fn used_bytes() -> u64`.
- URL: `{base}/{repo}/resolve/{revision}/{file}`, base `https://huggingface.co`.
- Write `.part`, resume with a `Range` header, hash the `.part` again before resuming, verify size and sha256, then rename.
- A mismatch deletes the `.part` and gives the error "The download didn't match its checksum, so it was deleted".
- [ ] Tests (fixture server with Range):
  - `a_download_is_checked_and_installed`.
  - `a_tampered_download_is_rejected_and_deleted`.
  - `an_interrupted_download_resumes`: the server drops the connection after half; the second start sends `Range: bytes=N-`; it ends installed.
  - `remove_deletes_the_model`.
- [ ] UI: the "Model on this Mac" group from mockup 1:
  - Radio per tier, size on disk, about memory (1.3 × size), licence "Apache 2.0".
  - Download / progress + Cancel / ✓ Downloaded + Remove.
  - Custom GGUF via Choose File… with its warning.
  - The storage line with Show in Finder.
- [ ] Commit "Model manager: pinned Hugging Face downloads with SHA-256 (#19)".

### Task 8: Built-in engine (On this Mac)

**Files:**
- Create `src/suggestions/local.rs`.
- Cargo.toml: `[target.'cfg(target_os = "macos")'.dependencies] llama-cpp-2 = { version = "0.1.161", features = ["metal"] }`.
- Add to licences/ and docs/third-party-licences.md (llama.cpp MIT, llama-cpp-2 MIT/Apache).

**Interfaces:**
- Produces:
  - `pub trait Generator: Send { fn load(&mut self, path: &Path) -> Result<(), String>; fn unload(&mut self); fn tokenize(&self, text: &str) -> Vec<i32>; fn eval(&mut self, keep: usize, tokens: &[i32]) -> Result<(), String>; fn next(&mut self) -> Option<(i32, String)>; }`. Here `keep` is how many cached tokens stay valid.
  - `pub struct Handle` (Clone): `fn complete(&self, prompt: Job) -> oneshot Receiver`, with a cancel generation `Arc<AtomicU64>` bumped by each new request.
  - `fn common_prefix(a: &[i32], b: &[i32]) -> usize`.
  - `fn budget(prefix_tokens, suffix_tokens) -> (Vec<i32>, Vec<i32>)`: 2,048 total, suffix ≤ 256, prefix trimmed from the front.
- The worker:
  - Loads lazily on the first job and unloads after 5 minutes idle.
  - Stops at a newline, an EOS or 64 tokens, and checks the generation between tokens.
  - Prompt: the Qwen template for Qwen models, the Mellum template for Mellum, and Qwen for custom files.
- The real `Llama` Generator is under `cfg(target_os = "macos")`. Other platforms give the error "On this Mac needs macOS".
- [ ] Tests (fake Generator):
  - `the_kv_cache_is_reused_for_the_same_start`: a second job with the same prefix plus one token evaluates only the tail (`keep` == the old length).
  - `a_newer_request_stops_decoding`.
  - `it_stops_at_the_end_of_the_line`.
  - `the_prompt_fits_the_context`.
  - `it_unloads_after_idle` (an injected short idle).
- An `#[ignore]` test `real_model_completes_a_go_line` uses the downloaded 0.5B when present.
- [ ] Make "On this Mac" selectable in Settings with the "Ready · runs on Metal" status. It becomes the default for new settings (already true from Task 1).
- [ ] Commit "On this Mac: llama.cpp with Metal, built in (#18)".

### Task 9: Docs and tidy

**Files:** `docs/suggestions.md`, `docs/README.md` (Code suggestions section), `docs/plan.md` (reverse the "no embedded model" line), `docs/third-party-licences.md`.

- [ ] Describe each provider, what's sent where, the downloads and the migration.
- [ ] Run `make check` (or `cargo test` + clippy + fmt check).
- [ ] Commit "Docs: code suggestion providers (#13)".
