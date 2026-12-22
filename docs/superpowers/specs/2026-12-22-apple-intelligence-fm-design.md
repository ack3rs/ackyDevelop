# Apple Intelligence through `fm` (#22)

**Intent.** Make the greyed-out Apple Intelligence provider work, using the
`fm` tool macOS ships (`/usr/bin/fm`) instead of a Swift bridge.

**Goals.**
- Code suggestions and AI Prompts from Apple's on-device model (`system`).
  Nothing leaves the Mac; `pcc` (Private Cloud Compute) isn't used.
- The app starts `fm serve` on a free loopback port the first time it's
  needed, and talks to it with the existing chat-completions code.
- The server stops after five idle minutes, at quit, and, through a small
  shell watcher, if the app dies.
- Apple Intelligence can be picked only when it's ready; otherwise it stays
  greyed, with the fix: no `fm` on this macOS, licence not agreed ("Run
  `fm license` in Terminal…"), or the model unavailable (fm's own reason).
  The app never agrees to the licence itself.

**Non-goals.** No Swift, no build or release changes, no benchmark (#21).

**Approaches.**
- *`fm serve` + existing chat code* (picked): ~0.8 s a suggestion on a 2.6 KB
  prompt; one process to look after.
- `fm respond` per suggestion: no server to manage, but ~1.0 s each.
- Swift bridge to FoundationModels: the original #22 plan; build and release
  work for no gain over `fm`.

**Decided by the builder.** Checks (`fm license --status`, `fm models`) take
10–30 ms and are cached for 10 s. Readiness is the port accepting connections.

**Found while building.** The shared JSON suggestion prompt gave poor answers
(`return sum(nums)\n}` where `total += n` was wanted). Apple gets its own
prompt: the code as plain text with `<CURSOR>`, two worked examples, and the
caret's line stripped when the answer repeats it. AI Prompts are unchanged.
