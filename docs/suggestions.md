# Inline code suggestions

Enable **Settings › Code Suggestions** and enter an endpoint, model ID and
API key. Suggestions start disabled. For Grok, use `https://api.x.ai/v1`
and select a model available to your account. The dropdown loads text models
from the endpoint. Its first entry, **Best option**, favours code-specific,
non-reasoning and fast models by name. This is a latency-oriented heuristic.
Use **Refresh** to reload the list or enter a custom model ID inside the dropdown. A full chat-completions URL also
works. Leave the key empty when your own endpoint needs no authentication.
The client uses the OpenAI-compatible chat-completions request and response
format. Grok documents this route in its [API reference](https://api.x.ai/docs/).

The key is saved only in your global `settings.toml`. The Settings field is
masked. The file is at `~/Library/Application Support/ackyDevelop/settings.toml`
on macOS, and `$XDG_CONFIG_HOME/ackydevelop/settings.toml` or
`~/.config/ackydevelop/settings.toml` on Linux.

```toml
[suggestions]
enabled = false
endpoint = "https://api.x.ai/v1"
api_key = ""
model = "your-model-id"
delay_ms = 650
trigger_shortcut = ""
automatic = true
lines_before = 80
lines_after = 20
```

After the configured pause following an edit (650 ms by default), the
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
Settings › Code Suggestions opens with a recommendation (always shown):
use a locally hosted model, so code never leaves the computer; any
OpenAI-compatible endpoint works. ackyDevelop makes every effort to keep
secrets out of requests (below), but can't recognise every secret.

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

A warning at the top of Settings › Code Suggestions says so, and that
every other file you edit can be sent. Its × dismisses it for good
(`dismissed = ["suggestions-warning"]` in settings.toml; remove that to
see it again).

It's enforced twice: suggestions are switched off in those tabs
(`panels/editor.rs`), and `suggestions::refuse` checks every request just
before it's sent, so nothing slips through another path.

The configured service receives this code. Source context and credentials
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

The proposed insertion appears as dim text at the caret. **Tab** accepts it
as one undoable edit and **Esc** dismisses it. The gopls and project
completion popup takes keyboard priority while open. Ghost text becomes
visible when that popup closes. Movement, typing, selection, IME composition,
focus loss and switching tabs discard the preview and cancel its request.
Changing provider settings also discards previous requests and answers.

Previews contain one line, capped at 300 characters. The endpoint is asked
to return only the insertion, but models often repeat what's already typed,
so the answer is fitted to the line first (`editor::inline::fit`): a start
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
time out after 20 seconds, and responses are limited to 64 KB.

## Implementation and verification

`src/suggestions.rs` runs an asynchronous HTTP client on a worker thread.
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
