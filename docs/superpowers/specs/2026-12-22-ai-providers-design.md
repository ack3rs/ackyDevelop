# Code suggestion providers (#13: #14, #15, #16, #17, #18, #19, #20)

Approved by Ackers on 2026-12-22 from the mockups in the canvas "Code Suggestions settings: provider picker (#20)" ("I love it.. Lets do it!", then "lets do the all of it").

## Why

Today code suggestions and AI Prompts speak to one OpenAI-compatible chat endpoint. Ackers wants free, private, offline suggestions from a small model on the Mac, first-class local servers (Ollama and LM Studio), FIM endpoints, and native Anthropic and Google, chosen one at a time in Settings so it's obvious where code goes.

## Goals

- **One provider at a time**, chosen in Settings › Code Suggestions from a picker grouped **Local** (On this Mac, Apple Intelligence, Ollama / LM Studio) and **Cloud** (OpenAI-compatible (chat), FIM endpoint, Anthropic, Google).
- **On this Mac**: llama.cpp built in (crate `llama-cpp-2`, feature `metal`, macOS only), on its own worker thread, with lazy loading, unloading after idle, cancellation between tokens, and KV cache reuse across keystrokes.
- **Model manager**: on-demand downloads from Hugging Face, pinned to a repo, revision, file, size and SHA-256. Resumable, cancellable, with progress, and a Remove button. Stored in `~/Library/Application Support/ackyDevelop/models/`. A custom GGUF from disk gets a warning instead of a hash check. Nothing downloads without a click.
- **FIM endpoints** with per-model templates (Qwen, StarCoder, CodeGemma, DeepSeek Coder, Mellum, Codestral) and a "native" mode that sends `prompt` + `suffix`.
- **Ollama and LM Studio**: detect a running server, list its models, flag and prefer the FIM-capable ones, and give clear "not running" and "pull it" messages. No key field.
- **Anthropic** (Messages API, prompt caching on the system prompt) and **Google** (Gemini `generateContent`), each with a model list.
- **Settings**:
  - A cloud provider shows "Code you edit is sent to <host>".
  - The first switch to a cloud provider asks once ("Send your code to <provider>?").
  - The delay default follows the provider: 200 ms for local, 650 ms for cloud. It only changes when it is still at the old provider's default.
- **Never send** (`suggestions::refuse`) runs before every provider, local ones too.
- **Migration**: a settings.toml from before this has no `provider`. With an endpoint set, it becomes "OpenAI-compatible (chat)" with no change for the user. With no endpoint, the provider is On this Mac.

## Non-goals

- Apple Intelligence (#22), the Core ML / MLX spike (#23), the benchmark (#21) and multi-line ghost text (#24). Apple Intelligence shows in the picker, greyed out with "Not available yet".
- Per-task routing between providers.
- Streaming ghost text.

## Anti-goals

- Code going to a cloud provider without the user having chosen one and confirmed it once.
- Keys anywhere but the global settings.toml.
- Inference on the UI thread or the Tokio executor.
- A download starting by itself.
- A breaking change to existing settings.

## Decisions (builder's calls, marked)

- **Provider dispatch is an enum** (`suggestions::provider::Provider`), not a `dyn` trait. Rust has no dyn-compatible async trait without a new crate, and the set of providers is closed. *(Builder's call; the ticket says "trait": the interface is the same.)*
- **The pinned models are the llama.cpp project's GGUF builds of the base Qwen2.5-Coder models**, since Qwen publishes base-model GGUFs only through ggml-org. All are Apache 2.0, and all are Q8_0 because ggml-org ships these as Q8_0:
  - Ultra-lightweight: `ggml-org/Qwen2.5-Coder-0.5B-Q8_0-GGUF`, rev `5788aee90e725673490be18f553d234feaa8303d`, `qwen2.5-coder-0.5b-q8_0.gguf`, 531068128 bytes, sha256 `d0f8cd6c49bab52a0abdbe47948518b1f4d9b1a8a2a6825099cea31cea10ac56`.
  - Balanced: `ggml-org/Qwen2.5-Coder-1.5B-Q8_0-GGUF`, rev `8be1b8a895a84beea772817caaa71eba6b6e0d07`, `qwen2.5-coder-1.5b-q8_0.gguf`, 1646573056 bytes, sha256 `29871c94d15727a6e243f79a37113d4ae625a6215b5e800bf41a23af2da32832`.
  - Higher quality: `JetBrains/Mellum-4b-base-gguf`, rev `7000183cb129702bb2b66485c11f6141771dd6a8`, `mellum-4b-base.Q8_0.gguf`, 4274519360 bytes, sha256 `f8a8ae8f8b02cd992716e8849fe0424184bc7a26c2b829131ed558567307c5b2`.
- **AI Prompts** (the right-click AI menu and the AI panel) use the chosen provider when it can chat: chat, Anthropic, Google, or a local server through its OpenAI-compatible chat endpoint. With On this Mac or a FIM endpoint they say "AI Prompts need a chat provider: Code Suggestions is set to <name>". *(Builder's call. A separate prompts model can be a later issue.)*
- **Each provider keeps its own settings** (`[suggestions.fim]`, `[suggestions.anthropic]`, `[suggestions.google]`, `[suggestions.server]`, `[suggestions.local]`), so switching back and forth loses nothing. Chat keeps today's top-level `endpoint`, `api_key` and `model`.
- **Downloads follow redirects**, because Hugging Face sends files from its CDN. Suggestion requests still never follow redirects.
- **The embedded engine** stops at the end of the line and returns at most 64 tokens, within a 2,048-token context: the prefix is trimmed from the front, and the suffix is capped at 256 tokens. It unloads after 5 minutes idle.
