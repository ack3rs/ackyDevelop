# Multi-line ghost text (#24)

**Intent.** Suggestions can finish a statement or a block, not just the
caret's line: an `if err != nil {` body, a function's first lines.

## Decided by Ackers (2026-12-23)

- Multi-line **all the time**, not only after `{` or on an empty line.
- **Tab takes all of it**, one undo step. No word-by-word or line-by-line.

## Approaches

- Draw extra lines over the code below (an overlay): simple, but hides code.
- **Push the code below down while a suggestion shows (chosen):** what the
  issue asks for and what editors with multi-line ghost text do.
- Insert the lines into the document and remove them on dismiss: breaks undo,
  saving and the dirty marker. Out.

## Design

- **Asked for:** every provider may answer several lines. Line stops go
  (FIM `stop`, Ollama `stop`, the built-in model's end-of-line stop, Apple's
  first-line read); the prompts say the answer may be several lines.
  Length: the built-in model keeps 64 tokens; Ollama, LM Studio and FIM
  endpoints get 128; chat clouds keep 256. `clean` keeps lines (up to 2,000
  characters, fences dropped).
- **Fitted (every provider, in the editor):** my calls, from the issue's
  "when to stop":
  - Text after the caret on its line (other than closing `)]}"';,`): one line
    only, as now. Mid-line multi-line answers don't read well.
  - At most 12 lines.
  - Stops before a line that dedents below the caret line's indentation; a
    closing `}`/`)`/`]` back at that indentation is kept when the caret's
    line opened a block, and ends the answer.
  - Lines at the end that repeat the lines after the caret are dropped;
    trailing blank lines too.
  - The first line keeps today's fitting (typed text and closing punctuation
    the model repeats).
- **Shown:** the first line dim after the caret; the rest dim on new rows
  below, and every row after the caret's moves down by that many rows. The
  rest of the caret's line follows the last suggested line. Clicks, the
  gutter, change bars and scrolling follow the moved rows.
- **Taken:** Tab inserts it all as one undo step, caret at its end. Esc,
  typing or moving away dismisses it, as now.
- **Benchmark:** still scores the first line, so results stay comparable.
