# AI prompts in the right-click menu (#29)

Designs: https://claude.ai/artifact/HwbDkhmPMq4jhaAuAPN6Tc (the menu, the
Settings page, an answer in the AI panel).

## Why

AI Comments is useful but fixed. You want your own prompts (explain, write a
test, find bugs, …) one right-click away, each deciding what code it is sent
and what happens to the answer.

## What it does

### Right-click menu

- **AI Comments** becomes **AI ›**, a submenu listing every prompt in
  Settings order. Each item shows on its right what it works on (function,
  selection, whole file), and its description on hover.
- An item is greyed out, with the reason on hover, when:
  - the model isn't set up ("Turn on Code Suggestions in Settings to use AI"),
  - it works on a function and you didn't click inside one,
  - it works on a selection and nothing is selected,
  - a prompt is already running in this tab.
- The last item, **Edit AI Prompts…**, opens Settings › AI Prompts.
- While a prompt runs, the green spinner in the status bar names it
  ("Explain: writing…").

### Settings › AI Prompts (a new page, after Code Suggestions)

- On the left, the list of prompts: drag to reorder, **+ New**,
  **Duplicate** and **Delete**.
- On the right, the chosen prompt:
  - **Title**, and a **Description** that is shown on hover in the menu.
  - **Prompt**, a multi-line text box.
  - **Works on**: Function at the click / Selection / Whole file.
  - **Also send**:
    - Lines before it [20] and Lines after it [10], each with a tick box and
      a − / + count.
    - The file's imports.
    - The whole file, which replaces lines before and after.
  - **The answer**: Show it in the AI panel / Replace the code it was sent /
    Insert it below / Copy it to the clipboard.
- A line below shows what would be sent for the file in front of you, for
  example "orders.go › Orders · 14 lines + 30 around + 6 imports · about 2,100
  characters".
- A note at the bottom says what is never sent: `.env` and other secret
  files, and code that sets a key or password, whatever a prompt asks for. It
  also says prompts live in settings.toml as `[[ai.prompts]]`, with Open and
  Reload buttons like the Appearance page.

### AI Comments

- It becomes the first prompt, marked **built in**.
- You can edit its title and prompt. **Reset** puts it back.
- It keeps its own answer rule, "add comment lines only", with today's
  check. That rule isn't offered for other prompts.

### The answer

- **AI panel**: a new bottom-panel tab. It keeps this window's answers for
  the session, newest first, each showing which prompt it came from and
  where. Each answer has **Copy**, **Insert below** and **Ask again**
  buttons.
- **Replace** puts the answer in place of the code it was sent. **Insert
  below** puts it on the lines after that code. Both can be undone with ⌘Z,
  and both are refused if the code changed while the answer was being
  written (as AI Comments does today).
- **Copy** puts the answer on the clipboard and shows a toast.
- A failure shows as a toast, as AI Comments does now.

## Rules

- Prompts live only in global settings (settings.toml), never in `.acky/`.
- Everything sent goes through the same secret check as suggestions today:
  the selection, the lines around it, the imports and the whole file. Secret
  files are never sent.
- The whole file is capped at 200 KB. Past that, the prompt is refused with a
  reason.
- Imports means Go's import block, JS/TS `import` lines and Python
  `import`/`from` lines. Other languages send no imports, and the
  Settings line says so.
- One prompt runs at a time per tab, as with AI Comments now.
- The model, endpoint and key come from Code Suggestions. There is no
  per-prompt model.

## Approaches considered

1. **Prompts as data, run through today's AI Comments path (chosen).**
   AI Comments' request becomes the general one, with what is sent and what
   is done with the answer read from the prompt. One code path, and AI
   Comments becomes the first prompt.
2. **Prompts as plugins.** The Plugin Editor could run scripts that call the
   model. This is more powerful, but it's code where you asked for a form,
   and it's harder to keep the secret check in one place.
3. **A chat panel instead.** A follow-up conversation is a much bigger
   feature, so it's left out here. The AI panel's **Ask again** button leaves
   room for it later.

## Not in this issue

- Prompts per project.
- A keyboard shortcut for each prompt, and "AI: <title>" in the command
  palette. Both would be easy to add next.
- Streaming answers as they arrive, and follow-up questions.
- A different model for each prompt.

## Plan, once approved (about L)

1. **Prompts in settings.** Add `[[ai.prompts]]` with these fields: title,
   description, prompt, works_on, before, after, imports, whole_file,
   answer. Seed it with AI Comments on first load, and add Reset for the
   built-in prompt.
2. **What's sent.** Gather the function, selection or file, the lines around
   it and the imports. Apply the secret check and the 200 KB cap, then send
   one request.
3. **The menu.** Add the AI submenu, with greyed-out items and their reasons,
   plus Edit AI Prompts…. The status bar spinner names the running prompt.
4. **The answer.** Replace, Insert below and Copy, with the "changed
   meanwhile" check. AI Comments keeps its comments-only check.
5. **AI panel.** The bottom tab, with each window's answers and the Copy,
   Insert below and Ask again buttons.
6. **The Settings page.** The list, the editing form, the "what would be
   sent" line and the never-sent note.
7. **Docs.** docs/README.md and the README, with a picture.

Each step gets a failing test first, as before.
