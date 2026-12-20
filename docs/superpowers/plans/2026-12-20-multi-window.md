# Multi-window Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Several projects open at once in one running app (#28): one Dock icon, a Window menu, New/Close Window, a Quit that closes everything, and no-windows-open as a normal state.

**Architecture:** Every per-window piece of `AckyDevelop` moves into one `WindowState` (`self.win`). Other windows are parked in `self.others`; each frame the root viewport draws the window in the root slot, and each parked window is swapped into `self.win` and drawn inside its own immediate viewport, so the existing per-window code (which already uses `ctx.send_viewport_cmd` / `ctx.input(|i| i.viewport())`) runs unchanged against the right window. App-wide work (settings file, menu bar, Settings window) runs once per root pass.

**Tech Stack:** Rust, eframe/egui 0.38 immediate viewports, muda menus, objc2-app-kit (macOS wake), the existing `src/app_tests.rs` / `src/float_tests.rs` harness.

**Spec:** `docs/superpowers/specs/2026-12-20-multi-window-design.md`

## Global Constraints

- One process, one Dock icon. Never spawn a process per window.
- Never bounce the Dock icon (no RequestUserAttention).
- Shortcuts: New Window `Cmd+Shift+N`, Close Window `Cmd+Shift+W`, Quit `Cmd+Q` (unchanged id `app.quit`, title "Quit ackyDevelop"). Close Tab stays `Cmd+W`.
- Titles: `<project> — ackyDevelop` for a project window, `ackyDevelop` for Welcome (as today).
- The Window menu is AppKit's own (`window.set_as_windows_menu_for_nsapp()`, already in `menu.rs`): it lists windows and handles ⌘\` itself. Don't build a parallel list.
- Every existing test keeps passing; harness changes are mechanical (`h.app.screen` → `h.app.win.screen`).
- Commits: no Claude attribution of any kind.

## Review Focus

- A window closed while its file dialog or clone is still running: the dialog's answer must not land in another window (dialog lives in `WindowState`, dropped with it). Test in Task 3.
- Opening the same project from two places at once (Open Recent while it's already open in a parked window): focus, never a second window. Test in Task 2.
- Quit with unsaved changes in two windows, Cancel in the second: nothing closes, the first window's discarded/saved state stands, and the app keeps running. Test in Task 3.
- Closing the root window while others are open: the app must not exit (root hides, `CancelClose`), and the next new window reuses the root slot. Test in Task 3.
- Menu commands and shortcuts with two windows: they act on the focused window only (Save in window B never saves window A's tab). Test in Task 2.

---

### Task 1: One window's state in `WindowState` (refactor, no behaviour change)

**Files:**
- Create: `src/app_window.rs` (declared from `src/app.rs` as `#[path = "app_window.rs"] mod app_window;` next to the other `#[path]` modules, re-exported `pub use app_window::WindowState;`)
- Modify: `src/app.rs`, `src/app_tests.rs`, `src/float_tests.rs`, `src/headless.rs`

**Interfaces:**
- Produces: `pub struct WindowState { pub screen: Screen, pub dialog: Option<(Receiver<Option<PathBuf>>, DialogFor)>, pub leaving: Option<Leave>, pub palette: crate::panels::palette::Palette, pub queued: Vec<Cmd>, pub mcp: crate::mcp::host::Host, pub viewport: egui::ViewportId }`; `WindowState::welcome(viewport: egui::ViewportId) -> Self` (MCP host with `socket_dir()` set, as `AckyDevelop::new` does today); `AckyDevelop.win: WindowState` replacing the six fields of the same names. `opened_urls`, `allow_close`, settings, recent, stats, icons, menu stay on `AckyDevelop`.

- [ ] **Step 1:** Move the six fields into `WindowState`; replace `self.screen` → `self.win.screen` (and the others) throughout `src/app.rs`; `h.app.screen` → `h.app.win.screen` etc. in the tests and headless driver. Root window's `viewport` is `ViewportId::ROOT`.
- [ ] **Step 2:** Run `cargo test` and `cargo clippy --all-targets -- -D warnings`.
  Expected: same count as before (714 unit tests), all pass, no warnings.
- [ ] **Step 3: Commit** `git commit -am "Gather one window's state into WindowState"`

### Task 2: Several windows; opening rules; New Window; menu routing

**Files:**
- Modify: `src/app.rs`, `src/app_window.rs`, `src/commands.rs`, `src/menu.rs`, `src/bottom.rs`
- Test: `src/float_tests.rs` (windowed harness: `titles()`, `with_window`, `window_click`)

**Interfaces:**
- Consumes: `WindowState` (Task 1).
- Produces: `AckyDevelop.others: Vec<WindowState>`; `AckyDevelop.focused: egui::ViewportId`; `Cmd::NewWindow` (`"file.new_window"`, `"New Window"`, `Some("Cmd+Shift+N")`, always available); `fn open_window(&mut self, ctx, path: Option<&Path>)` (None = Welcome); `fn window_with(&self, project: &Path) -> Option<egui::ViewportId>`; `fn viewport_title(win: &WindowState) -> String`; `bottom::viewport_id(window: egui::ViewportId, tab: Tab) -> ViewportId`.

Rules (from the spec's table): `Action::OpenProject(path)` from a Welcome window opens in that window; from a project window opens a new window; if `window_with(path)` is Some, focus that window instead (`ViewportCommand::Focus` to its viewport) and open nothing. New windows get `ViewportId::from_hash_of(("window", n))` with a counter; their builder carries the title, and — when the project's session has a `window` — position and size from `Window::placed` (no viewport commands needed for a new viewport). A new Welcome window is offset 30 points right and down from the focused window. Menu picks and the native menu's state go to/come from the focused window (the viewport whose `ViewportInfo.focused` is true; else the last focused). App-wide per-frame work (settings file watch, `menu.sync`, Settings window, toasts that are app-wide) runs once, in the root pass.

- [ ] **Step 1: Write the failing tests** in `src/float_tests.rs`:

```rust
#[test]
fn open_recent_from_a_project_opens_a_new_window() {
    let mut h = Harness::windowed("mw-open", &[]);
    let other = second_project("mw-open-b"); // a temp dir with main.go
    h.app.handle(&h.ctx.clone(), Action::OpenProject(other.clone()));
    h.settle();
    let name = other.file_name().unwrap().to_string_lossy().into_owned();
    assert!(titles().contains(&format!("{name} — ackyDevelop")));
    assert!(matches!(h.app.win.screen, Screen::Workspace(_)), "the first window keeps its project");
}

#[test]
fn a_project_already_open_is_focused_not_opened_twice() {
    // open B in a new window, then ask for B again from the first window
    // assert: the number of windows titled B stays 1, and a Focus command went to B's viewport
}

#[test]
fn new_window_opens_a_welcome_window() {
    // h.menu(Cmd::NewWindow); settle
    // assert: titles() contains "ackyDevelop" (the Welcome window), first window unchanged
}

#[test]
fn from_welcome_a_project_opens_in_the_same_window() {
    // New Window, then in that window open a project (Action through that window)
    // assert: still one extra window, now titled with the project
}

#[test]
fn commands_act_on_the_focused_window_only() {
    // two project windows, each with an edited tab; focus the second; run Cmd::Save
    // assert: only the second window's file changed on disk
}
```

Fill in the commented tests with the same harness calls as the first (`with_window(title, …)` to reach a window's state, `floating::focused()` / `window_click` for focus).
- [ ] **Step 2:** Run `cargo test --bin ackydevelop -- open_recent_from_a_project a_project_already_open new_window_opens from_welcome_a_project commands_act_on_the_focused`
  Expected: FAIL (no `Cmd::NewWindow`; the open replaces the first window).
- [ ] **Step 3:** Implement: `others`, the swap-and-draw loop in `frame` (root slot first, then each parked window via `ctx.show_viewport_immediate(win.viewport, builder, |ui, _| …)`, swapping it into `self.win` for the callback), the opening rules, `Cmd::NewWindow` in `commands.rs` and at the top of the File menu in `menu.rs` `LAYOUT`, focus tracking and menu routing, and per-window floated-tab viewport ids in `bottom.rs`.
- [ ] **Step 4:** Run the five tests, then `cargo test` and clippy.
  Expected: all pass, no warnings.
- [ ] **Step 5: Commit** `git commit -am "Open projects in new windows, one app (#28)"`

### Task 3: Close Window, closing the root window, and Quit across windows

**Files:**
- Modify: `src/app.rs`, `src/commands.rs`, `src/menu.rs`
- Test: `src/float_tests.rs`

**Interfaces:**
- Consumes: `others`, `focused`, `open_window` (Task 2).
- Produces: `Cmd::CloseWindow` (`"file.close_window"`, `"Close Window"`, `Some("Cmd+Shift+W")`, available when a window is open); `Leave::CloseWindow`; `AckyDevelop.root_open: bool` (false while the root slot is empty and the root window hidden); `fn quit(&mut self, ctx)` walking the windows.

Rules: a window's close request (red button or Close Window) runs the existing unsaved prompt (`Leave::CloseWindow`), saves its session, then: a parked window is dropped (its viewport stops being shown); the root window, when not quitting, gets `CancelClose` + `Visible(false)` and `root_open = false`. The next `open_window` with `root_open == false` fills the root slot (`self.win`) and sends `Visible(true)` instead of making a viewport. Quit: for each window with unsaved changes in turn, focus it and show its prompt; Save/Discard goes on to the next, Cancel ends the quit with nothing more closed; when none are left, `allow_close = true` and close the root. File menu gets Close Window after Close Tab, and a separator plus Quit ackyDevelop at the bottom (the same `Cmd::Quit` item as the app menu).

- [ ] **Step 1: Write the failing tests:**

```rust
#[test]
fn closing_a_second_window_leaves_the_first() {
    // open B in a new window; close it (ViewportEvent::Close on its viewport, as the red button does)
    // assert: B's title is gone from titles(); the first window still has its project
}

#[test]
fn closing_the_root_window_hides_it_and_the_app_keeps_running() {
    // with B open, close the root window
    // assert: h.commands contains CancelClose and Visible(false), not Close; B still drawn;
    // then Cmd::NewWindow: h.commands contains Visible(true) and no new viewport was made
}

#[test]
fn closing_the_last_window_leaves_the_app_running_with_no_windows() {
    // single window, close it: CancelClose + Visible(false); root_open == false
}

#[test]
fn quit_asks_each_window_and_cancel_stops_it() {
    // A and B both with unsaved tabs; Cmd::Quit
    // first prompt: Discard; second prompt: Cancel
    // assert: no Close command; both windows still listed; the app's allow_close is false
}

#[test]
fn a_closed_windows_file_dialog_never_lands_elsewhere() {
    // B shows an Open Folder dialog (a pending receiver in its WindowState); close B; send the dialog's answer
    // assert: the first window's project is unchanged
}
```
- [ ] **Step 2:** Run them. Expected: FAIL (no `Cmd::CloseWindow`; closing the root closes the app).
- [ ] **Step 3:** Implement the rules above.
- [ ] **Step 4:** Run the tests, `cargo test`, clippy. Expected: all pass.
- [ ] **Step 5: Commit** `git commit -am "Close Window, and Quit closes every window (#28)"`

### Task 4: No windows open: the menu wakes the app (macOS)

**Files:**
- Modify: `src/menu.rs`, `src/app.rs`, `Cargo.toml` (objc2-app-kit features if needed)
- Test: `src/menu.rs` unit test; manual check

**Interfaces:**
- Consumes: `root_open` (Task 3).
- Produces: `fn wake_root_window()` (macOS, main thread: find the root `NSWindow` and `orderFront` it at alpha 0); `pub fn wakes(root_open: bool, others: usize) -> bool` (true when nothing is visible).

The muda event handler already runs on the main thread: when `wakes(..)` (shared through an `Arc<AtomicBool>` "nothing visible" flag the app updates each frame), it calls `wake_root_window()` before `request_repaint()`. In the root pass that follows: if the pick filled the root slot, set alpha 1 and `Visible(true)`; if it didn't (e.g. Settings), hide the root again. While the root is hidden, set `excludedFromWindowsMenu` on it so the Window menu doesn't list an empty window.

- [ ] **Step 1: Write the failing test** `wakes_only_when_no_window_is_visible`: `assert!(wakes(false, 0)); assert!(!wakes(true, 0)); assert!(!wakes(false, 1));`
- [ ] **Step 2:** Run it. Expected: FAIL (`wakes` not defined).
- [ ] **Step 3:** Implement `wakes`, `wake_root_window`, the flag, and the alpha/visibility handling.
- [ ] **Step 4:** Run `cargo test`, clippy; then the manual check: `cargo run`, close the only window, use File › New Window and File › Open Recent from the menu bar: a window appears each time with no empty-window flash; the Dock shows one icon throughout.
  Expected: as described.
- [ ] **Step 5: Commit** `git commit -am "With no windows open, the menu still works (#28)"`

### Task 5: Docs

**Files:**
- Modify: `docs/README.md` (a short "Windows" section near Open Recent), `README.md` (one line in the feature list)

- [ ] **Step 1:** Write the section: New Window ⇧⌘N, Open Recent/Open from a project opens a new window, an open project is brought to the front, Window menu and ⌘\`, Close Window ⇧⌘W, closing the last window keeps the app running, Quit ⌘Q asks each window.
- [ ] **Step 2: Commit** `git commit -am "Docs: several windows (#28)"`
