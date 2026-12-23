# Suggestion benchmark (#21)

Measured on a Mac14,13 (Apple M2 Max, 64 GB), macOS 27.3, 2026-12-22, at commit d97115a.

200 positions per language, part-way through a line inside a function, from public repos at pinned commits: spf13/cobra (Go), BurntSushi/ripgrep (Rust) and colinhacks/zod (TypeScript). The answer wanted is the rest of the line. Each request is built as the editor builds it. Repeat with `make bench-completion`.

- **Cold start**: loading the model, then the first answer.
- **First token**: the median time to a warm answer's first token.
- **Answer**: request to reply, warm, as you'd wait for it after the pause.
- **Memory**: what the model added to the process at its peak.
- **Cancel**: from a newer request to the one in progress stopping.
- Apple Intelligence runs in a macOS service, so its memory and tokens aren't counted here.
- Only the caret's line is scored: answers can go on for several lines (#24), which counts in Answer time. The results below were measured on 2026-12-22, when answers stopped at the end of the line.
- These repos may be in the models' training data, so all scores may be flattered; compare them with each other.
- Before these, a first load set up Metal: 321 ms with the smallest model, paid once after the app starts. Cold starts below exclude it, and had the model file in macOS's file cache: the first load after a restart also reads it from disk (seconds for the larger models).

## Quality

Exact match · edit similarity (1 is identical), per language. **No answer**: nothing shown, which costs less than a wrong suggestion.

| Model | Go | Rust | TypeScript | All | No answer | Failed |
|---|---|---|---|---|---|---|
| Qwen2.5-Coder 0.5B | 48.5% · 0.71 | 44.5% · 0.69 | 48.5% · 0.70 | 47.2% · 0.70 | 0.2% | 0 |
| Qwen2.5-Coder 1.5B | 62.5% · 0.79 | 58.0% · 0.78 | 59.5% · 0.79 | 60.0% · 0.79 | 0.0% | 0 |
| Mellum 4B | 70.5% · 0.84 | 59.5% · 0.79 | 65.5% · 0.81 | 65.2% · 0.81 | 0.2% | 0 |
| Apple Intelligence | 2.5% · 0.20 | 1.0% · 0.17 | 2.5% · 0.23 | 2.0% · 0.20 | 9.7% | 0 |

## Speed and memory

| Model | Cold start | First token | Tokens/s | Answer (median / p90) | Memory | Idle CPU after unload | Cancel |
|---|---|---|---|---|---|---|---|
| Qwen2.5-Coder 0.5B | 252 ms | 99 ms | 250 | 120 / 164 ms | 555 MB | 0.2% | 3 ms |
| Qwen2.5-Coder 1.5B | 508 ms | 313 ms | 135 | 350 / 455 ms | 1661 MB | 0.4% | 6 ms |
| Mellum 4B | 1195 ms | 1104 ms | 66 | 1202 / 1636 ms | 4935 MB | 0.2% | 13 ms |
| Apple Intelligence | 1303 ms | — | — | 1001 / 1339 ms | — | — | — |
