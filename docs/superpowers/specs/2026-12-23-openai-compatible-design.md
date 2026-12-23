# One OpenAI-compatible provider (option C)

**Intent.** Ackers asked to rename "Ollama / LM Studio" to "OpenAI Compatible
Endpoint". Two OpenAI-compatible options side by side confused more than
they helped, so the local-server provider folds into the existing chat one:
one option, with Ollama and LM Studio as presets.

## Approaches

- A. Rename only: the name misdescribes Ollama (reached through its own
  API) and sits beside "OpenAI-compatible (chat)".
- B. A general local endpoint, separate from the cloud chat one: still two
  overlapping options.
- **C (chosen by Ackers).** Fold Ollama / LM Studio into "OpenAI-compatible".

## Design

- The picker has one **OpenAI-compatible** option; "Ollama / LM Studio" goes.
  It stays in the Cloud group; its line names Ollama and LM Studio.
- Inside: Endpoint with **Ollama** and **LM Studio** buttons that fill
  `http://localhost:11434/v1` and `http://localhost:1234/v1` (a delay still
  at the cloud default moves to 200 ms); API key (optional, not needed
  locally); Model.
- **Local or cloud by address.** localhost, 127.0.0.0/8 and ::1 are this Mac:
  green dot, no banner, no agreement needed. Anything else (another machine
  on the network too) is cloud: orange dot, "Code you edit is sent to host",
  and nothing is sent until you agree once (Allow in the page; the same
  `cloud_ok` the other cloud providers use). Picking the option no longer
  asks up front, since its address isn't known yet.
- **Quality kept.** On this Mac the model list is the server's, FIM models
  first with sizes, and suggestions fill in the middle as before: port 11434
  through Ollama's /api/generate, other servers through /v1/completions.
  Chat models, and every cloud endpoint, use chat.
- AI Prompts work as before.
- **Old settings.** `provider = "local-server"` loads as this option, its
  `[suggestions.server]` address (or the server's usual one) plus `/v1` as the
  endpoint and its model as the model. `[suggestions.server]` is read, never
  written again.
- Unchanged: On this Mac, Apple Intelligence, FIM endpoint, Anthropic, Google.
