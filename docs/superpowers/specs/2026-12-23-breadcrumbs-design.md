# Breadcrumbs above the editor

**Intent.** Always see where the open file is, and jump to a file nearby
without the Project panel or Go to File. Ackers' reference: JetBrains'
navigation bar (screenshots 2026-12-23). Mockup agreed 2026-12-23:
https://claude.ai/artifact/LRqiLfupM4ecBTwGJzZrLe

## Approaches

- **A, chosen by Ackers:** a full-width strip under the title bar, over the
  Project panel and the editor, as in the screenshots.
- B: a strip in the editor above its tabs: hides with no file open, less room.

## Design

- **The strip:** one 30 px row under the title bar, title-bar colour, a line
  under it. The project name, each folder down to the open file, then the
  file, each with the Project panel's icon, `›` between. It follows the tab
  you're on; with none open, just the project. A file outside the project
  starts at `~` (under your home folder) or `/`.
- **Narrow:** the middle folders fold into `…`; the first part and the file
  always show. `…` is clickable and lists the folders it hides.
- **The lists:** clicking a part lists that folder: folders first, the
  Project panel's hidden names left out and ignored files dimmed, with the
  next part on the path (or the open file) highlighted. The file's own part
  lists its folder. Hovering or clicking a folder in a list opens its contents
  beside it; clicking a file opens it in a tab and closes the lists. ↑/↓ move,
  → or Enter opens a folder, ← goes back a list, Enter opens a file, Esc or a
  click elsewhere closes. A long list scrolls at 20 rows.
- **Right-click a part:** Reveal in Project (opens the panel, expands to it,
  scrolls to it), Copy Path, Reveal in Finder.
- **On and off:** Settings › Editor › **Show breadcrumbs** (on by default,
  `editor.breadcrumbs`), and View › Breadcrumbs with a tick, the same setting.
  Settings search finds it as "breadcrumbs" or "navigation bar".
- **Builder's calls:** the strip is `panels/breadcrumbs.rs`; its height is a
  `docs/design.md` row like the other bars.
