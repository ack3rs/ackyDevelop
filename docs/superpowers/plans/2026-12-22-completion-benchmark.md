# Completion Benchmark Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `make bench-completion` measures each local candidate and writes `docs/suggestion-benchmark.md`.
**Architecture:** `src/suggestions/bench/` (cfg(test)): `corpus.rs` fetches and samples positions, `score.rs` scores answers, `run.rs` drives candidates and measures, `report.rs` writes the table. One ignored test `bench_completion` runs it.
**Tech Stack:** Rust, tree-sitter (+ rust, typescript as dev-dependencies), the app's local engine and Apple provider.
**Spec:** docs/superpowers/specs/2026-12-22-completion-benchmark-design.md

## Global Constraints
- Nothing ships in the app; corpus under `target/`; positions seeded.
- Requests via `editor::inline::context` with 80/20 lines.

## Review Focus
- A repo fetch that fails: a clear message, no partial corpus used.
- A model whose download fails or is missing: skipped with a reason in the table.
- Apple not ready: skipped with its fix.
- A file that isn't UTF-8 or a huge minified file: skipped.
- Cancellation measured on the engine, not on a dropped future.

### Task 1: Scoring
`score.rs`: `exact(answer, expected) -> bool`, `similarity(a, b) -> f64`. Tests: identical, trailing space, empty, one edit.

### Task 2: Positions
`corpus.rs`: `positions(lang, source, seed, n) -> Vec<Position{cut, expected}>`. Tests on small Go/Rust/TS sources: in a body, not in comment or string, ≥3 chars left, deterministic.

### Task 3: Corpus and requests
Fetch the three tarballs, list files, sample per language, build `Request` with `context()`. Test: request for a known position matches what the editor sends.

### Task 4: Running and measuring
Timing wrapper around the engine's `Generator`; Apple through `apple::complete`; RSS and idle CPU via `ps`; cancellation by superseding. Ignored test `bench_completion` (env `BENCH_QUICK=1`).

### Task 5: Report, Makefile, results
`report.rs` renders markdown (tested on fixed numbers). `make bench-completion` / `bench-completion-quick`. Run it, commit results, choose the default, update `docs/plan.md`, `docs/suggestions.md`, and the default if it changes. File the acceptance-rate issue.
