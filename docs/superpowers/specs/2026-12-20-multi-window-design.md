# Multi-window — design

## Intent

Today ackyDevelop shows one project at a time: Open Recent or Open Folder
replaces the project in the only window. Ackers wants several projects open
at once, each in its own window, the way GoLand does it: one app, one Dock
icon, a **Window** menu to switch between windows, and an app that keeps
running with no windows open until it's quit.

## Goals

- Several windows in one running app, each with its own project (or the
  Welcome screen).
- **One Dock icon**, always. (Anti-goal: a process per window. Ackers:
  "each window does not have its own icon, that's horrible.")
- **Window** menu: every open window by name; picking one brings it to the
  front. ⌘\` moves to the next window.
- **No windows open** is a normal state: the app stays running with its menu
  bar, and File › New Window, Open… and Open Recent bring a window back.
- **File › Close Window (⇧⌘W)** and the red button close one window (asking
  about its unsaved changes). Closing the last one leaves the app running.
- **File › Quit ackyDevelop (⌘Q)**, also in the app menu, closes every window,
  each asking about its own unsaved changes; cancelling in any stops the quit.

## Behaviour

| From | Open Recent / Open Folder / clone | New Window (⇧⌘N) |
|---|---|---|
| A project window | opens the project in a **new** window | a new Welcome window |
| A Welcome window | opens it in **that** window | a new Welcome window |
| No windows | opens it in a new window | a new Welcome window |

- A project already open in a window is not opened twice: that window comes
  to the front.
- Close Project (as today) turns that window back into Welcome.
- A new window for a project goes where that project's window was last time
  (session `window`, built earlier today); a new Welcome window is offset a
  little from the focused window.
- Window titles stay `<project> — ackyDevelop` / `ackyDevelop` (Welcome).
- The Window menu lists windows in the order they were opened, with a check
  on the focused one.
- Launch is unchanged: Welcome, or the folder/file given on the command line.

## Approaches

1. **A process per window** (spawn the app again, as worktrees' "open in new
   window" does). Moderate work, isolated windows, but a Dock icon per
   window and no shared Window menu or Quit. **Rejected by Ackers.**
2. **One process, every window an egui viewport.** One Dock icon, a real
   Window menu, one Quit. A large refactor: the app assumes one screen.
   **Chosen.**

## How (decided)

- **Per-window state moves into a `Window`** struct: the screen (Welcome or
  Workspace), its file dialog, its unsaved-changes prompt (`leaving`), its
  command palette, its queued commands, its MCP host, and its egui
  `ViewportId`. `AckyDevelop` keeps what's app-wide: settings and their file
  watch, recent projects, project stats, icons, the menu bar, the Settings
  window, and `windows: Vec<Window>`.
- **Viewports.** The root viewport is one window slot; every other window is
  an immediate viewport (`show_viewport_immediate`), as the Settings window
  and floated bottom tabs already are. Inside a viewport's callback,
  `ctx.send_viewport_cmd` and `ctx.input(|i| i.viewport())` already mean that
  window, so most per-window code keeps working as is. Viewport ids that are
  global today (floated bottom tabs, `bottom.rs::viewport_id`) become
  per-window.
- **The root window can't close** without ending the app. Closing the window
  in the root slot hides it (`Visible(false)`) and empties the slot; the next
  new window fills the root slot again before a new viewport is made.
- **No windows open.** Spike (2026-12-20, throwaway): with the root hidden and
  other windows open, eframe keeps running and drawing them. With **no**
  visible window, the root stops getting frames, so a menu pick would be
  lost. Waking it through AppKit works: on a menu event while no window is
  visible, order the root `NSWindow` front on the main thread (muda's event
  handler runs there); frames resume, the pick is handled, and egui is told
  `Visible(true)`. The wake must not flash an empty window (e.g. alpha 0
  until a window's content is in the slot, or hide again if the pick didn't
  make a window).
- **Menu routing.** Menu picks and shortcuts go to the focused window (the
  viewport with focus, else the last one that had it). The menu's enabled
  and checked state comes from the focused window. The Window menu is
  rebuilt when windows open, close or are renamed.
- **MCP.** Each project window has its own host and socket, so the bridge's
  existing "which window has this project" choice keeps working.
- **Quit** walks the windows with unsaved changes one at a time: focus it,
  show its prompt; Save/Discard moves on, Cancel stops. Then the app exits.

## Constraints

- Never bounce the Dock icon (no RequestUserAttention), as now.
- Keys stay in global settings only; `.env` and keys never go to an LLM:
  unchanged by this work.
- Other platforms have no native menu: New/Close Window shortcuts still
  work; no Window menu there.
- The whole test suite keeps passing; the test harness gets multi-window
  helpers rather than every test changing.

## Left to the builder

- How the wake avoids a visible flash.
- Exact offset for new Welcome windows.
- Whether ⌘\` cycles in opening order or most-recently-focused order (pick
  one, say which).

## Out of scope (follow-ups)

- Clicking the Dock icon with no windows open (winit doesn't pass the
  "reopen" event on); the menu bar covers it for now.
- Reopening last session's windows at launch.
- Dragging a tab from one window to another.
