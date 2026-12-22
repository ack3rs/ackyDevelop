# Dock menu: Recent Projects

**Intent.** Right-click the Dock icon and open a recent project, from anywhere,
even with no window open.

**Goals.** A "Recent Projects" submenu in the Dock menu, below macOS's own
window list. Up to 10 projects, most recent first, by project name; names
that clash get their parent folder: `api — work`. No submenu when the list is
empty. A pick does exactly what File ▸ Open Recent does.

**Non-goals.** No Clear Recent in the Dock menu (it stays in File). No paths in
titles. Nothing on other platforms.

**Constraints.** winit owns the app delegate, and AppKit only gets a Dock menu
by asking the delegate (`applicationDockMenu:`). No new dependency.

**Approaches.**
- *Add `applicationDockMenu:` to winit's delegate class at runtime* (picked):
  small, and the menu is a muda menu, so picks go through the existing event
  handler, including waking the hidden root window.
- Swap in our own delegate: we'd have to forward everything winit relies on.
  Fragile.
- A static Dock menu nib (`AppleDockMenu` in Info.plist): can't change at
  run time.

**Decided.** Lives in `src/menu.rs`'s `MenuBar`, rebuilt in `sync` alongside
Open Recent from the same paths; item ids `dock.recent.N` map to the same
path list. Title logic is a pure, tested function.
