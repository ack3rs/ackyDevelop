# AI Profiles

## Why

The right-click AI menu only works when Code Suggestions' provider can chat.
With "On this Mac" running a code-completion model, every AI prompt is greyed
out. Small prompts (AI Comments) should run on a local model; bigger ones (New
Web Function) on a stronger cloud model; suggestions on whatever suits typing.
Today only one provider can be set up and used at a time.

## The design (as agreed, with mockups)

- **Settings › AI Profiles**, a new page. A profile is one model and how to
  reach it: a name, what it runs on (On this Mac, Apple Intelligence,
  OpenAI-compatible, FIM endpoint, Anthropic, Google) and that kind's own
  fields. Any number, local and cloud; two of the same kind are fine (Ollama
  and Grok are both OpenAI-compatible).
- Profiles are **shared by all projects**: kept only in the global
  settings.toml, keys included. Never in a project's `.acky/`.
- **Code Suggestions** keeps its toggle, timing and acceptance figures, and
  picks a profile instead of setting up a provider.
- **AI Prompts** picks a default profile; each prompt can pick its own.
- For On this Mac, the model list holds both kinds, tagged **Completes code**
  or **Follows prompts**. Instruct models are added to the catalog.
- **Greyed-out AI items say why**, e.g. "Qwen Fast only completes code: choose
  a profile that follows prompts in Settings › AI Prompts".

## Approaches considered

- **Chosen: AI Profiles page**, picked by name from Code Suggestions, AI
  Prompts and each prompt.
- Per-prompt choice of the existing provider slots, set up on Code
  Suggestions. Rejected: still one set-up per kind, and setting one up meant
  switching suggestions to it. Confusing.

## Settings

```toml
[[ai_profiles]]
id = "grok"                  # stable; names can change
name = "Grok"
kind = "chat"                # local | apple | chat | fim | anthropic | google
endpoint = "https://api.x.ai/v1"
api_key = "…"
model = "grok-4.7"
cloud_ok = true              # you allowed code to go there

[[ai_profiles]]
id = "qwen-instruct"
name = "Qwen Instruct"
kind = "local"
local = { model = "qwen2.5-coder-1.5b-instruct" }

[suggestions]
profile = "qwen-fast"

[ai]
profile = "qwen-instruct"    # the default for prompts

[[ai.prompts]]
title = "New Web Function"
profile = "grok"             # absent: the default
```

## Upgrading

The first time a settings file without `ai_profiles` loads, each provider
that's set up in `[suggestions]` becomes a profile (the local model, Apple if
chosen, the OpenAI-compatible endpoint, FIM, Anthropic, Google), with its
endpoint, key, model and cloud consent. Code Suggestions points at the one it
used, and AI Prompts' default too when that one can chat. Suggestions keep
working with nothing to do. The old fields are then no longer written.

## Implementation calls (mine)

- Every place that asks a model gets an ordinary `Suggestions` built from the
  chosen profile, so the existing providers, consent checks, secret hiding and
  never-send rules all apply unchanged.
- A profile can answer prompts when its kind can chat, or it's On this Mac with
  an instruct model (or a custom GGUF). FIM can't.
- Prompts on this Mac run on a second local worker, so a prompt and a
  suggestion never cancel each other. It loads on first use, unloads after five
  idle minutes, uses the model's own chat template (ChatML if it has none), an
  8K context and up to 2,048 tokens of answer.
- Catalog additions (Apache 2.0, downloaded only on click, SHA-256 checked):
  Qwen2.5-Coder 1.5B Instruct Q8_0 (1.9 GB) and 7B Instruct Q4_K_M (4.7 GB).
- The AI menu no longer needs suggestions turned on. Each item shows its
  profile's name; a greyed one says what's missing on hover.
- Deleting a profile that's in use is blocked; the page lists what uses it.
- New profile ids come from the name ("Qwen Fast" → `qwen-fast`), made unique.
- "Ask again" in the AI panel uses the profile the answer came from.
- Acceptance figures stay counted per provider and model, as now.

## Not in this change

- Per-project profiles.
- Moving keys to the macOS Keychain.
