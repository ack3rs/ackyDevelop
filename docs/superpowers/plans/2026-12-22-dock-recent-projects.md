# Dock Recent Projects Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A "Recent Projects" submenu in the macOS Dock menu.

**Architecture:** `MenuBar` (src/menu.rs) builds a muda `Submenu` holding a "Recent Projects" submenu, rebuilt in `sync`. At install, `applicationDockMenu:` is added to winit's app delegate class with `class_addMethod`; it returns that menu's NSMenu (or nil when empty). Picks come back through muda's event handler as `dock.recent.N`.

**Tech Stack:** Rust, muda 0.22, objc2 0.6, objc2-app-kit 0.3.

**Spec:** docs/superpowers/specs/2026-12-22-dock-recent-projects-design.md

## Global Constraints

- Up to 10 projects, most recent first, titled by folder name; clashing names become `name — parent`.
- No Clear Recent in the Dock menu; no submenu when the list is empty.
- No new dependency; macOS only.

## Review Focus

- Delegate missing at install (no NSApp delegate yet): don't crash, no Dock menu.
- winit's class already answering `applicationDockMenu:`: `class_addMethod` fails, leave it alone.
- Pick with no window shown: wakes the root, like Open Recent (same handler).
- List changes while the Dock menu exists: next right-click shows the new list.
- Path with no file name (`/`): title falls back to the full path.

---

### Task 1: Dock titles

**Files:** Modify `src/menu.rs` (function + test in its `tests` module)

**Interfaces:** Produces `pub fn dock_titles(paths: &[&Path]) -> Vec<String>` (at most 10).

- [ ] Test `dock_titles_use_names_and_tell_clashes_apart`: `["/a/work/api", "/a/home/api", "/a/web", "/"]` → `["api — work", "api — home", "web", "/"]`; 12 paths → 10 titles.
- [ ] Run `cargo test dock_titles` — fails (missing fn).
- [ ] Implement; run — passes. Commit.

### Task 2: Dock menu

**Files:** Modify `src/menu.rs` (mac module), `Cargo.toml` (`NSMenu` feature on objc2-app-kit if needed)

**Interfaces:** Consumes `dock_titles`. `poll` maps `dock.recent.N` to `MenuAction::OpenRecent(recent_paths[N])`.

- [ ] In `install`, add `applicationDockMenu:` (types `@@:@`) to the delegate's class; the method returns the NSMenu kept in a main-thread `thread_local`, or nil.
- [ ] In `sync`, when the paths change, rebuild the dock submenu and update the `thread_local`.
- [ ] `cargo build && cargo test` pass; `cargo clippy` clean. Run the app, right-click the Dock icon, open a project from it, including with no windows open. Commit.
