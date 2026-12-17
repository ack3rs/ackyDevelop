# Project tree: colour files by Git status (#7): Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Project tree names take their Git status colour, folders with changes inside take the modified colour, and ignored files and folders are dimmed, kept current within about 2 seconds.

**Architecture:**
- One `git status` call also lists ignored paths (`--ignored=matching`). The Git worker keeps them beside the changes.
- A small pure `Tints` map, built from the changes and ignored paths, answers "what colour is this path?" for each tree row.
- The app loads status on every disk check, not only while Commit is open, and hands the tree the same change list the Commit panel shows.

**Tech Stack:** Rust, egui; git CLI through `src/git.rs`. Tests: `cargo test`, `src/app_tests.rs`.

**Spec:** GitHub issue #7, section "Design (agreed 2026-12-17)".

## Global Constraints

- **Colours are the Commit panel's** (`src/panels/commit.rs`, `status_colour`), shared rather than copied:
  - Modified: `c.cyan`
  - Added and Untracked: `c.green`
  - Renamed: `c.purple`
  - Conflicted: `c.red`
  - Deleted files aren't in the tree, but they still make their folder count as changed.
- **Folders:** a folder takes `c.cyan` when any change lies inside it. Exception: if every change inside is conflicted, the folder takes `c.red`.
- **Ignored** files and folders, and everything inside an ignored folder, are drawn in `c.text_dim.gamma_multiply(0.55)`. Plain `text_dim` won't do, because `project_text` already equals it.
- **Precedence:** a changed file shows its status colour even when it's under an ignored folder. Ignored dimming applies only to paths with no change.
- **Only the name's colour changes.** No badges. The selected row keeps its fill.
- **Outside a Git repository,** or with Git turned off, the tree looks as it does today.
- **Status refresh:** on every disk check (`DISK_CHECK_SECS`, 2s), on focus and after each Git action. It's one `git status --porcelain=v1 -z --untracked-files=all --ignored=matching`, which took about 30ms on this repo.

## Review Focus

- **Unsaved edits:** a file edited but not saved shows as modified at once, because the tree uses the app's `changes()`, which adds dirty buffers, just as the Commit panel does.
- **Paths with spaces or Unicode,** and ignored folders that `git status` reports with a trailing `/`: these must match tree paths exactly.
- **A project folder below the repository's top folder:** `git status` paths are relative to the top folder, and so are the tree's paths after joining. Folder colouring must not walk above the project root.
- **A large untracked tree** (thousands of files): the `Tints` map is rebuilt only when the Git state version or the dirty-buffer set changes, not on every frame.
- **Git turned off in Settings, or not a repository:** no colours, and no extra `git status` calls.

---

### Task 1: Ignored paths from one status call

**Files:**
- Modify: `src/git/work.rs` (status parsing), `src/git.rs` (`State`, `Job::Status`, `Job::Run`, accessor)

**Interfaces:**
- Produces:
  - `pub fn status_and_ignored(top: &Path) -> Result<(Vec<Change>, Vec<PathBuf>), String>` in `work.rs`. Ignored paths are absolute, with no trailing slash. `status()` stays as it is for its other callers, as a thin wrapper that drops the ignored list. It still never reports `!!` entries as changes.
  - `State.ignored: Option<Vec<PathBuf>>`, filled wherever `State.changes` is.
  - `pub fn ignored(&self) -> Option<Vec<PathBuf>>` on the git handle in `src/git.rs`.

- [ ] **Step 1: Write the failing test** in `work.rs` tests:

```rust
#[test]
fn ignored_paths_come_back_apart_from_the_changes() {
    let dir = repo("acky-ignored-");
    let top = dir.path().canonicalize().unwrap();
    fs::write(top.join(".gitignore"), "target/\n*.log\n").unwrap();
    git_isolated(&top, &["add", ".gitignore"]);
    git_isolated(&top, &["commit", "-qm", "ignore"]);
    fs::create_dir_all(top.join("target/debug")).unwrap();
    fs::write(top.join("target/debug/app"), "x").unwrap();
    fs::write(top.join("run log.log"), "x").unwrap();
    fs::write(top.join("new.go"), "x").unwrap();
    let (changes, mut ignored) = status_and_ignored(&top).unwrap();
    ignored.sort();
    assert_eq!(ignored, [top.join("run log.log"), top.join("target")]);
    let paths: Vec<_> = changes.iter().map(|c| c.path.clone()).collect();
    assert_eq!(paths, [top.join("new.go")], "ignored files aren't changes");
}
```

- [ ] **Step 2:** Run `cargo test --bin ackydevelop ignored_paths_come_back`. Expected: it fails to compile, because `status_and_ignored` doesn't exist yet.
- [ ] **Step 3: Implement.**
  - Add `--ignored=matching` to the status call.
  - Route `!!` entries to the ignored list, trimming a trailing `/`.
  - `status()` calls `status_and_ignored(top).map(|(c, _)| c)`.
  - In `src/git.rs`, `Job::Status` and `Job::Run` store `ignored` as well. `Job::Status` bumps `version` when either list changes.
- [ ] **Step 4:** Run `cargo test`. Expected: all tests pass, including `status_reads_staged_unstaged_untracked_and_renames`.
- [ ] **Step 5: Commit:** `git commit -m "Git status also lists ignored paths (#7)" -- src/git/work.rs src/git.rs`

### Task 2: Tints, the colour of a tree path

**Files:**
- Create: `src/panels/file_tree/tints.rs` (declared `mod tints;` in `src/panels/file_tree.rs`)
- Modify: `src/panels/commit.rs`: make `status_colour` `pub(crate)`.

**Interfaces:**
- Produces:
  - `pub enum Tint { Status(Status), Ignored }`
  - `pub struct Tints`, with `Tints::new(root: &Path, changes: &[Change], ignored: &[PathBuf]) -> Tints`
  - `pub fn tint(&self, path: &Path, is_dir: bool) -> Option<Tint>`
  - `pub fn colour(t: Tint, c: &theme::Colours) -> Color32`, which uses `commit::status_colour` for `Tint::Status` and the ignored dim for `Tint::Ignored`.
- `Tints::new` keeps:
  - a map from file to status
  - the set of folders that have changes inside, walking each change's parents up to `root` and stopping there
  - folders whose changes are all conflicted
  - the ignored paths.

- [ ] **Step 1: Write the failing tests** in `tints.rs`. Use a `change(path, Status)` helper that builds a `Change` with `staged`/`unstaged` set to false.
  - `a_changed_file_takes_its_status`: `/p/a.go` Modified, so `tint(/p/a.go, false) == Some(Status(Modified))`. `/p/b.go` is `None`.
  - `a_folder_with_changes_inside_is_modified`:
    - `/p/src/x/y.go` Untracked. `/p/src` and `/p/src/x` are `Some(Status(Modified))`, and `/p/other` is `None`.
    - Nothing above the root is coloured: with `/p` as the root, `tint(/, true) == None`.
  - `a_folder_with_only_conflicts_inside_is_conflicted`: `/p/c/z.go` Conflicted, so `/p/c` is `Some(Status(Conflicted))`.
  - `ignored_paths_and_their_contents_are_dimmed`: `/p/target` ignored. `/p/target` and `/p/target/debug/app` are `Some(Ignored)`, and `/p/targets.go` is `None`. That last case checks that matching follows path components, not string prefixes.
  - `a_change_beats_ignored`: `/p/target/keep.go` Added, with `/p/target` ignored. `keep.go` is `Some(Status(Added))`.
  - `deleted_files_still_mark_their_folder`: `/p/d/gone.go` Deleted, so `/p/d` is `Some(Status(Modified))`.
- [ ] **Step 2:** Run `cargo test --bin ackydevelop file_tree::tints`. Expected: it fails to compile, because `Tints` doesn't exist yet.
- [ ] **Step 3: Implement** `Tints` and `colour` as above. Use `Path::starts_with` for the ignored check, which compares path components.
- [ ] **Step 4:** Run `cargo test --bin ackydevelop file_tree::tints`. Expected: PASS.
- [ ] **Step 5: Commit:** `git commit -m "Tints: the Git colour of a project tree path (#7)" -- src/panels/file_tree/tints.rs src/panels/file_tree.rs src/panels/commit.rs`

### Task 3: The tree draws them, kept current

**Files:**
- Modify: `src/panels/file_tree.rs` (`FileTree`, `node`, `row`), `src/app.rs` (`watch_disk`, the side panel where `file_tree.git_enabled` is set)
- Test: `src/app_tests.rs`

**Interfaces:**
- Consumes: `Tints`, `Tint` and `colour` from Task 2. `git.ignored()` and `git.version()` from Task 1. The app's `changes()` (git changes plus dirty buffers).
- Produces:
  - `FileTree.tints: Option<Tints>`. When it's `None`, the tree draws as today.
  - The private `tints_key: Option<(u64, Vec<PathBuf>)>`: the Git version and the sorted dirty buffer paths it was built from.
  - `#[cfg(test)] pub fn tint_for_test(&self, path: &Path, is_dir: bool) -> Option<Tint>`.
- Changes:
  - `row()` gains `tint: Option<Tint>` and draws the name in `colour(t, c)`, or `c.project_text` when there's no tint.
  - In `app.rs`, where `git_enabled` is set:
    - if Git is enabled and `ws.changes()` is `Some`, rebuild `ws.file_tree.tints` only when the key changes
    - otherwise set it to `None`.
  - `watch_disk` calls `self.git.load_status()` on every check when `self.git.is_repo() == Some(true)`, not only when Commit is showing. The `commit.stash.reload` line stays tied to Commit.

- [ ] **Step 1: Write the failing test** `the_tree_colours_files_by_git_status_without_the_commit_panel`:
  - Use `branch_project("tree-tints")`, which is a repository with `a.go` and `b.go` committed on `main`.
  - Close the side Commit panel if it's open, and show the Project tool: `h.ws().layout.side = Some(SideTool::Project)`.
  - Write `.gitignore` containing `build/`, create `build/out.bin`, change `b.go` on disk and add `new.go`.
  - `h.wait(2.5)`, then `h.until("the colours", ...)` until `tint_for_test(dir.join("b.go"), false) == Some(Tint::Status(Status::Modified))`.
  - Assert:
    - `new.go` is `Some(Tint::Status(Status::Untracked))`
    - `build` is `Some(Tint::Ignored)`
    - `a.go` is `None`.
  - Then type into the open `a.go` tab without saving, `h.settle()`, and assert `a.go` is `Some(Tint::Status(Status::Modified))`.
- [ ] **Step 2:** Run `cargo test --bin ackydevelop the_tree_colours_files`. Expected: it fails to compile, because there's no `tint_for_test` yet.
- [ ] **Step 3: Implement** the changes above.
- [ ] **Step 4:** Run `cargo test`. Expected: all tests pass.
- [ ] **Step 5:** Run `make lint` and `make gallery`, then look at `dist/gallery/project.png`. Expected: lint is clean, and `main.go`, which the gallery changes, is cyan, with its folder cyan too.
- [ ] **Step 6: Commit:** `git commit -m "Project tree: names in their Git status colour, folders too, ignored dimmed (#7)" -- src/panels/file_tree.rs src/app.rs src/app_tests.rs`
