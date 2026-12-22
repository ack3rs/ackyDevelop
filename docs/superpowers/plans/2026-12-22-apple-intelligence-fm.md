# Apple Intelligence via fm Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Apple Intelligence works as a provider, through `fm serve`.
**Architecture:** New `src/suggestions/apple.rs`: readiness (`status`), server lifecycle (`remote`, `shutdown`). `Provider::Apple` calls `chat::chat` with `apple::remote()`. Settings and the picker read `apple::status()`.
**Tech Stack:** Rust, std::process, existing reqwest chat code.
**Spec:** docs/superpowers/specs/2026-12-22-apple-intelligence-fm-design.md

## Global Constraints
- Model `system` only; server bound to 127.0.0.1; never run `fm license` to agree.

## Review Focus
- `fm` killed mid-session: next request restarts it.
- Two requests at once while the server starts: one server.
- App crash: the watcher stops `fm serve`.
- Not macOS / no `/usr/bin/fm`: greyed with a reason, no process spawned.
- Licence revoked or model gone after the cache: picked up within 10 s.

### Task 1: Readiness
**Files:** Create `src/suggestions/apple.rs`; modify `src/suggestions/mod.rs`, `src/settings.rs`.
**Produces:** `pub fn status() -> Option<String>`; `fn read_status(fm: bool, licence: &str, models: &str) -> Option<String>`; test override `#[cfg(test)] pub fn pretend(Option<Option<String>>)` (thread-local).
- [ ] Tests for `read_status`: no fm, licence not agreed, model `✗` with reason, ready. Settings `missing()` uses `status()`; its test uses `pretend`.
- [ ] Implement; `cargo test` the new tests pass. Commit.

### Task 2: Server and provider
**Files:** `apple.rs`, `src/suggestions/provider.rs`, `src/settings.rs` (`can_chat`), `src/main.rs`.
**Produces:** `pub fn remote() -> Result<Remote, String>`, `pub fn shutdown()`.
- [ ] Spawn `/bin/sh -c <watcher> fm-serve <port> <app pid>`; wait for the port; idle thread stops it after 5 min. `Provider::Apple` complete/chat go through `chat::chat`. `shutdown()` in main.
- [ ] Ignored test `apple_answers_through_fm` (real fm) passes on this Mac. Commit.

### Task 3: Settings page and docs
**Files:** `src/panels/settings_window/suggestions.rs`, `src/app_tests.rs`, `docs/suggestions.md`.
- [ ] Picker: Apple enabled when `status()` is None, its line is the reason otherwise; Status row "● Ready · on-device" or the reason. Tests: greyed when not ready, pickable when ready.
- [ ] Full `cargo test`, clippy, fmt. Run the app, pick Apple Intelligence, see a suggestion. Commit.
