# Completion benchmark (#21)

**Intent.** Choose the default code-suggestion model from measurements: the
smallest that's quick and right often enough.

**Goals.**
- `make bench-completion` (and `--quick`, ~20 positions a language).
- Corpus: three public repos at pinned commits, fetched once into
  `target/bench-corpus/` (never committed): spf13/cobra (Go,
  7e34714), BurntSushi/ripgrep (Rust, 3e85c6c), colinhacks/zod (TypeScript,
  a68a1ae). Test files, generated files and `.d.ts` are skipped.
- Positions: ~200 a language, seeded so every run picks the same. Inside
  function bodies (tree-sitter), on a code line, cut at the start of a token
  that isn't in a comment or string, leaving at least 3 characters. The
  expected answer is the rest of the line.
- Each request is built by the editor's own `context()` (80 lines before,
  20 after, the file's header), labelled as the app labels the file.
- Candidates: Qwen2.5-Coder 0.5B, Qwen2.5-Coder 1.5B, Mellum 4B (through the
  app's local engine) and Apple Intelligence (through its provider). Missing
  models are downloaded and SHA-checked first, saying their size.
- Metrics: cold load + first answer, warm time to first token, tokens/s,
  whole-answer latency (median, p90), peak memory (process RSS; n/a for
  Apple, whose model runs in a system service), CPU while idle after unload,
  cancellation latency (a newer request superseding one in flight).
- Quality: exact match (trailing space ignored) and edit similarity
  (1 − Levenshtein / longer length), per language and overall.
- Output: `docs/suggestion-benchmark.md` (machine, macOS, date, commit, the
  table). The default and reasons go in `docs/plan.md`; the app's default
  changes if the numbers say so.

**Non-goals.** Counting Tab vs dismiss in the app (new issue). Cloud
providers and model servers. A base 8–16 GB Mac (none to hand: recorded, and
memory weighed by hand).

**Approaches.**
- *An ignored test inside the app crate* (picked): reaches the engine, the
  editor's `context()` and the Apple provider directly; grammars stay test
  dependencies; nothing ships in the app.
- A hidden `--bench` flag on the app: ships benchmark code and grammars.
- A separate crate: the app is a binary with no library to import.

**Known limits.** Public repos may be in the models' training data, so
absolute scores flatter all of them; the comparison between them is what
counts.
