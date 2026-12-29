# Inline code suggestions

Code suggestions and AI Prompts run on **AI profiles**. A profile is one
model and how to reach it, set up once in **Settings › AI Profiles** and
shared by every project. Set up as many as you like: a small model on this
Mac for suggestions, an Instruct model on this Mac for simple prompts, a
cloud model for the hard ones. Then turn on **Settings › Code Suggestions**
and choose its **Profile**; each AI Prompt chooses its own in **Settings ›
AI Prompts**. Suggestions start off, with no profile and no model chosen:
nothing is downloaded and no code goes anywhere until you set it up.

The AI Profiles page lists your profiles grouped by where your code goes,
and **Runs on** says what each one uses (#13):

**Local · stays on this Mac**

- **On this Mac** (#18): a small coding model that ackyDevelop
  runs itself with llama.cpp on the GPU (Metal). No account and no network
  once it's downloaded. Pick a model and click **Download**:

  | Tier | Model | On disk | Memory | Lines finished exactly | Answer |
  | --- | --- | --- | --- | --- | --- |
  | Ultra-lightweight | Qwen2.5-Coder 0.5B (Q8_0) | 531 MB | about 0.6 GB | 47% | 0.12 s |
  | Balanced | Qwen2.5-Coder 1.5B (Q8_0) | 1.6 GB | about 1.7 GB | 60% | 0.35 s |
  | Higher quality | Mellum 4B base (Q8_0) | 4.3 GB | about 5 GB | 65% | 1.2 s |
  | Quick | Qwen2.5-Coder 1.5B Instruct (Q8_0) | 1.9 GB | about 2.4 GB | | |
  | Better | Qwen2.5-Coder 7B Instruct (Q4_K_M) | 4.7 GB | about 6 GB | | |

  The first three only complete code, and are marked **SUGGESTIONS ONLY**:
  they finish the code at the caret, but asked to follow an instruction
  they'd only carry on the code. Quick and Better are Instruct models,
  marked **AI PROMPTS TOO**: they follow instructions, so they can answer
  AI Prompts as well. A profile on this Mac that can't follow prompts says
  **Suggestions only** in the list, and isn't offered for prompts.

  The last three columns come from the [suggestion
  benchmark](suggestion-benchmark.md) (GitHub issue 21): 600 lines of real
  Go, Rust and TypeScript, on an M2 Max. Balanced is the best trade on a
  Mac like that; on a Mac with a smaller GPU expect each to answer about
  three times slower, which makes Ultra-lightweight the safer choice
  there. Repeat it on your own Mac with `make bench-completion`.

  Each is pinned to a Hugging Face repository, revision, file, size and
  SHA-256 (`suggestions/catalog.rs`). Downloads go to
  `~/Library/Application Support/ackyDevelop/models/`, resume where they
  stopped (Download again), and a file whose SHA-256 doesn't match is
  deleted. Activity logs each download as it starts and ends (finished and
  checked, cancelled, or why it failed). **Remove** deletes a model; **Show in Finder** opens the folder.
  **Custom** runs a GGUF file of your own, which isn't checked against a
  known hash. The model loads on the first suggestion and unloads after
  five idle minutes. It reads up to 2,048 tokens around the caret (at most
  256 after it), keeps what it has already read while the start of the
  prompt is unchanged, and stops at the end of the line or 64 tokens. A
  newer request stops the one before. All five models are Apache 2.0.
- **Apple Intelligence** (#22): Apple's on-device model, through the `fm`
  tool macOS ships (`/usr/bin/fm`). Nothing leaves this Mac: only the
  on-device `system` model is used, never Private Cloud Compute. It can be
  picked once `fm` is there, its terms are agreed (run `fm license` in
  Terminal; the app never agrees for you) and the model is ready; until
  then it's greyed out with what's missing. The app starts `fm serve` on a
  free port only this Mac can reach the first time it's asked, stops it
  after five idle minutes and at quit, and a small watcher stops it if the
  app ever dies. A suggestion is read only to the end of the answer's
  first six lines, then the app hangs up so the model stops writing: `fm
  serve` ignores the usual output limit, and the model writes slowly. In the benchmark it finished only 2% of
  lines exactly, against 47–65% for On this Mac's models: it suits AI
  Prompts better than suggestions. It gets its own prompt (the code as text
  with the caret marked), which this small general model answers better
  than the JSON other chat providers get. It can answer AI Prompts too.
  Apple's model is shared with macOS's own features, so a suggestion can
  occasionally wait while it's busy.
**Cloud · sends your code**

- **OpenAI-compatible**: any endpoint that speaks OpenAI's API (Grok,
  OpenAI, Groq…), or a model server on this Mac. Enter the base URL
  including `/v1`, or the full `/chat/completions` URL, a key (empty when
  your endpoint needs none) and a model. The model list's first entry,
  **Best option**, favours code, non-reasoning and fast models by name.
  - **Ollama** and **LM Studio** under the endpoint fill in theirs on this
    Mac (`http://localhost:11434/v1`, `http://localhost:1234/v1`) and move
    a delay still at 650 ms to 200 ms.
  - **Where it goes decides local or cloud**, not the list it's in. An
    endpoint on this Mac (`localhost`, `127.0.0.1`, `::1`) has a green dot,
    no banner and nothing to agree to. Anything else, another machine on
    your network too, is cloud: its banner says **Code you edit would go to
    …**, and nothing is sent until you click **Allow** and agree.
  - **On this Mac** the page says whether the server is running and lists
    its models, marking those that fill in the middle (**FIM**); they're
    asked for the code before and after the caret (Ollama, on port 11434,
    through its own `/api/generate`; others through `/v1/completions`) and
    the others through chat. A key you set goes too.
  - Before 2026-12-23 Ollama and LM Studio were their own provider
    (`local-server` with `[suggestions.server]`); those settings load as
    OpenAI-compatible with the same address and model.
- **FIM endpoint** (#15): fill-in-the-middle `…/completions` endpoints such
  as Codestral (`https://codestral.mistral.ai/v1/fim/completions`),
  DeepSeek or llama-server. **Template** lays the code out for the model;
  "From the model name" picks Qwen, StarCoder, CodeGemma, DeepSeek, Mellum
  or Codestral from the model's name, or sends `prompt` and `suffix` as
  they are.
- **Anthropic** (#16): a key and a model (Claude Haiku 5.5 by default).
  Sent to `api.anthropic.com` with the system prompt cached.
- **Google** (#16): a key and a Gemini model.

The first time a profile runs on a cloud provider, ackyDevelop asks: **Send
your code to …?** with **Keep** (what you had) and **Use**. OpenAI-compatible
asks once its endpoint is off this Mac, from **Allow** in its banner. The
answer belongs to that profile (`cloud_ok = true`) and doesn't carry over
when it switches to another provider. Once allowed, a banner says where code
goes (**Code you edit is sent to api.anthropic.com**); its × closes it for
that host, on every page. Profiles on this Mac suit a 200 ms **Suggestion
delay** and cloud ones 650 ms; choosing a profile for Code Suggestions moves
the delay only if you haven't changed it.

**Test**, at the top of a profile, sends it a one-line request, never your
code: a model that follows prompts is asked to reply OK, one that only
completes code gets a tiny Go function to finish. It shows how long the
answer took, or the provider's own reason it failed ("HTTP 400: Incorrect
API key provided"), and logs it to Activity. Activity also logs a profile
added, copied or deleted, what it runs on, its model on this Mac, and leave
given to send code to a cloud host.

**AI Prompts** (right-click › AI) each choose their own profile, and their
list offers only profiles that follow prompts: OpenAI-compatible (Ollama and
LM Studio too), Anthropic, Google, Apple Intelligence, and Quick or Better
on this Mac. When no profile on this Mac can, the list has no Local group.

Keys are saved only in your global `settings.toml`, never in a project's
`.acky/` folder, and the fields are masked. The file is at
`~/Library/Application Support/ackyDevelop/settings.toml` on macOS, and
`$XDG_CONFIG_HOME/ackydevelop/settings.toml` or
`~/.config/ackydevelop/settings.toml` on Linux.

```toml
[suggestions]
enabled = true
profile = "qwen-fast"   # an [[ai_profiles]] id; empty until you choose one
delay_ms = 200
trigger_shortcut = ""
automatic = true
lines_before = 80
lines_after = 20

[[ai_profiles]]
id = "qwen-fast"        # what Code Suggestions and prompts name: a rename keeps them
name = "Qwen Fast"
kind = "local"          # local, apple, chat (OpenAI-compatible), fim, anthropic, google
local = { model = "qwen2.5-coder-0.5b" }
# qwen2.5-coder-1.5b, mellum-4b, qwen2.5-coder-1.5b-instruct,
# qwen2.5-coder-7b-instruct, or "custom" with custom_path

[[ai_profiles]]
id = "grok"
name = "Grok"
kind = "chat"
endpoint = "https://api.x.ai/v1"   # Ollama: "http://localhost:11434/v1"
api_key = "…"
model = "grok-4.3"
cloud_ok = true         # you allowed code to go to api.x.ai
# fim adds template; anthropic and google need no endpoint

[[ai.prompts]]
title = "AI Comments"
profile = "qwen-instruct"
```

**Settings from before AI profiles** had one provider under `[suggestions]`
(`provider`, `[suggestions.local]`, `[suggestions.anthropic]` and so on).
They become profiles the first time they're read: one for each provider
you'd set up, keys and leave to send included. The one in use is chosen
for Code Suggestions, and for prompts too if it can follow them (if not,
the first that can). Nothing is asked again, and the file as it was is
kept beside it as `settings.pre-profiles.toml`.
An endpoint with no `provider` (from before #13) becomes an
OpenAI-compatible profile. Settings with neither have nothing chosen:
Code Suggestions shows **Choose a profile**, and a suggestion asked for
says "Choose a profile in Settings › Code Suggestions"; a prompt with none
says "Choose a profile in Settings › AI Prompts". On this Mac, once picked,
has no model until you choose one.

After the configured pause following an edit (the provider's delay), the
editor sends, besides the language name:

- **path**: the file, relative to the project (`internal/prompts/check.go`).
- **before_caret** and **after_caret**: **Lines before the caret** (80 by
  default) and **Lines after the caret** (20), both set in Settings ›
  Code Suggestions, whole lines except where the caret splits one. Each
  is capped at a character limit (12,000 before, 4,000 after) so a
  minified line or a generated file can't blow the budget.
- **file_header**: the file's package clause and imports (Go), or its
  import lines (JavaScript), when they're above the lines sent; never
  sent twice. Capped at 4,000 characters.

At about 10 tokens per line of Go, the defaults cost roughly 1,100–1,300
prompt tokens per request; **Tokens used** shows the real numbers.

**How often they're taken** (#35), on the same page, counts each model's
suggestions: shown, accepted with Tab, and dismissed with Esc or by typing
or moving on. A suggestion that goes because you switched tab or window
counts as shown only. It lists every provider and model you've used, the
one in use first, with the share accepted, so you can compare them on your
own code (the benchmark in #21 measures public code). Only the counts are
kept, in the global `settings.toml` as `[suggestion_acceptance]`, never code
or text, and they never leave this Mac. **Reset** starts every model from
zero.
Settings › Code Suggestions opens by saying what the choice means (always
shown): local providers keep your code on this Mac; cloud ones send it as
you type. ackyDevelop makes every effort to keep secrets out of requests
(below), but can't recognise every secret. These rules apply to every
provider, local ones included.

**Never sent, whatever the settings** (Ackers, 2026-12-14):

- **Environment files**: `.env`, `.env.*` (`.env.local`, `.env.production`),
  `*.env`, `.envrc`, and anything highlighted as an Env file.
- **Credentials and keys**: `.netrc`, `.npmrc`, `.pypirc`,
  `.git-credentials`, `credentials`, `.pgpass`, `id_rsa`/`id_ed25519`/…
  (and `.pub`), `*.pem`, `*.key`, `*.p12`, `*.pfx`, `*.keystore`, `*.jks`,
  `*.asc`.
- **ackyDevelop's own settings.toml** (it holds the API key).
- **Any request whose code sets a secret**: a line such as
  `GROK_API_KEY=xai-…` or `export DB_PASSWORD=…` (a name that looks like
  a key, token, secret or password, with a value) anywhere in what would
  be sent. Code that only *names* one (`os.Getenv("GROK_API_KEY")`) is
  fine.

With a cloud profile, Settings › Code Suggestions and the profile itself
say where code goes (**Code you edit is sent to api.anthropic.com**), a
prompt on one says **Code this prompt sends goes to api.x.ai**, and AI
Prompts opens by saying what's never sent.

It's enforced twice: suggestions are switched off in those tabs
(`panels/editor.rs`), and `suggestions::refuse` checks every request just
before it's sent, so nothing slips through another path.

The profile you choose receives this code. Source context and credentials
are excluded from request logs. The editor also excludes its own global
settings file from suggestions.

**Automatic suggestions** (on by default) asks after a pause in typing;
set **Suggestion delay** between 0 and 10,000 ms. Turn it off to ask only
when you press the **Trigger shortcut**.

The **Trigger shortcut**, such as ⌘? or ⌥⌘Space, asks for a suggestion
straight away. Click the shortcut button in Settings and press the keys
(`widgets::shortcut_recorder`): it shows the modifiers as you hold them,
takes the first key pressed with Cmd, Ctrl or Alt (plain keys are
ignored, so it can't fire while you type), Esc cancels and Delete clears.
In `settings.toml` it's text such as `"Cmd+Shift+/"`; hand-written
values are read in any case and with the ⌘ ⌥ ⌃ ⇧ symbols, and an invalid
one shows a notification. Shifted punctuation matches however the system reports it
(Cmd+? also as Cmd+Shift+/). Leave it empty to use automatic suggestions
alone. Choose a shortcut that doesn't clash with another command; on
macOS, Cmd+? may open the Help menu's search instead.

The proposed insertion appears as dim text at the caret: the first line
after the caret, any further lines below it, with the rows after the
caret's moved down while it shows and the rest of the caret's line after
the last suggested line (#24). **Tab** accepts all of it as one undoable
edit, the caret at its end, and **Esc** dismisses it. The gopls and project
completion popup takes keyboard priority while open. Ghost text becomes
visible when that popup closes. Movement, typing, selection, IME composition,
focus loss and switching tabs discard the preview and cancel its request.
Changing provider settings also discards previous requests and answers.

Previews can be several lines (#24): every provider is asked to finish the
line, and the statement or block when the code calls for it. Answers keep
their lines, up to 2,000 characters; the built-in model stops at 64
tokens, Ollama, LM Studio and FIM endpoints at 128, Anthropic and Google
at 256. The editor then fits the lines (`editor::inline::fit`):

- With text after the caret other than closing `)]}"';,`, only the first
  line shows, as a mid-line suggestion over several lines reads badly.
- At most 12 lines.
- It stops before a line indented less than the caret's line. When the
  caret's line opens a block (`{`, `(`, `[`, `:`), a closing `}`, `)` or
  `]` back at its indentation is kept and ends it.
- Lines at the end that repeat the lines below the caret, indentation and
  all, are dropped, and so are trailing blank lines. When the rest of the
  caret's line is a closing `}`, the model's own `}` gives way to it, so it
  lands on a line of its own.

The endpoint is asked
to return only the insertion, but models often repeat what's already typed,
so the first line is fitted to the caret's line too: a start
that repeats the end of the line before the caret (from a word boundary:
the current word, more, or the whole line with or without its
indentation) is dropped, and so is an end that repeats punctuation
already after the caret. After `environment.VER`, an answer of
`environment.VERSION = VERSION` previews and inserts `SION = VERSION`.
The preview and the insertion are always the same text. An empty answer
produces no preview. Configuration and endpoint failures appear as toast notifications while
suggestions are enabled. Repeated identical failures are suppressed until
the configuration changes or a request succeeds. Disabling suggestions
dismisses their editor error toasts. HTTP requests
time out after 20 seconds, and responses are limited to 64 KB. Each
provider's answer is cut at its first end-of-fill marker
(`<|endoftext|>` and the like) before it's fitted.

## Implementation and verification

`src/suggestions/` holds one file per provider (`chat`, `fim`,
`anthropic`, `google`, `server`, `local`), with `provider.rs` choosing
between them, `catalog.rs` for On this Mac's downloads, and `mod.rs`
running an asynchronous HTTP client on a worker thread; `suggestions::refuse`
checks every request before any provider sees it. On this Mac's engine
(`local.rs`) has its own thread that owns the model; its tests use a fake
model, and `real_model_completes_a_go_line` (ignored unless the 0.5B
model is downloaded; `cargo test -- --ignored`) runs the real one. On
2026-12-22 it completed `fmt.Print` as `ln("Hello, World!")` on Metal, 4.3
s to load in a debug build. llama.cpp's Metal backend aborts at exit while
a model is loaded, so `main` unloads it once the app's loop ends.
Replacing the watched request drops the previous request future. It follows
no redirects. Each response carries the buffer version and caret position.
`src/editor/inline.rs` debounces edits and checks that identity before
showing or accepting text. `ViewState` keeps this state per tab. Painting
uses the same suffix-shifting approach as IME composition, with the original
caret and document layout retained until acceptance.

The Settings section serializes with the existing global settings. Its
Debug representation excludes provider details and the key. Project files
are handled separately through `project_dir`.

Tests use a local HTTP endpoint to verify the wire format, context on both
sides of a Unicode caret, preview acceptance and undo, and cancellation
before a delayed response arrives. Run `make check` for the complete suite.

The macOS app launched and completed a request against the local fixture
endpoint on 2026-12-14. macOS retained keyboard focus on Safari during the
capture, so a focused native preview, Tab and Esc still need a manual check
under #5. The headless editor tests cover preview acceptance and undo.
On 2026-12-14, the Rust client discovered seven text models and completed
a synthetic Go insertion with `grok-4.20-0309-non-reasoning` in 860 ms using
the configured Grok account. The result was `a + b`.
