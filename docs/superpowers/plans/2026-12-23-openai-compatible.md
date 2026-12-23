# One OpenAI-compatible provider: plan

Spec: docs/superpowers/specs/2026-12-23-openai-compatible-design.md

1. **Settings** (`src/settings.rs`). Remove `ProviderKind::LocalServer`;
   `Chat` gets `#[serde(alias = "local-server")]` and the title
   "OpenAI-compatible". `Suggestions::server` is `skip_serializing`; `from_toml`
   moves an old server setup into `endpoint`/`model`. New
   `Suggestions::endpoint_on_this_mac() -> bool`; `sends_to()` is None for it;
   `missing()` says "Allow your code to go to {host} in Settings › Code
   Suggestions" for a cloud endpoint not agreed to. Tests: old file migrates
   and isn't written back; locality of hosts; missing() asks for agreement.
2. **Provider** (`src/suggestions/provider.rs`, `server.rs`). A Chat endpoint on
   this Mac becomes `Provider::Server` (Ollama by port 11434, else the generic
   /v1 server) so FIM is kept; `kind()` says Chat. Tests: a local FIM model
   gets /api/generate or /v1/completions; a remote one chats.
3. **Settings page** (`settings_window/suggestions.rs`). Picker without
   Ollama / LM Studio; Endpoint row with the two presets; on this Mac the
   server's model list (FIM tags, sizes, Refresh) replaces the model field;
   a cloud endpoint not agreed to shows the orange Allow bar; dots by address.
   Tests (app_tests): presets, no question for local, Allow for remote.
4. **Docs and pictures**: suggestions.md, README.md, plan.md; `make screenshots`,
   `make website-screenshots`.
